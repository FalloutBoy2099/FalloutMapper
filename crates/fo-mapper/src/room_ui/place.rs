use super::*;

impl MapperApp {
    pub(crate) fn room_input(&mut self, _ui: &egui::Ui, response: &egui::Response) {
        self.refresh_room_models();
        if self.edit.room.edit_shell.is_some() {
            if self.edit.room.picking_door && response.clicked_by(egui::PointerButton::Primary) {
                self.edit.room.door_target = self.hover_hex;
                self.edit.room.picking_door = false;
            }
            return;
        }
        if response.hovered() {
            let (back, forward) = response.ctx.input(|i| {
                (
                    i.pointer.button_pressed(egui::PointerButton::Extra1),
                    i.pointer.button_pressed(egui::PointerButton::Extra2),
                )
            });
            if back {
                self.edit.room.previous_seed();
            }
            if forward {
                self.edit.room.next_seed();
            }
        }
        if response.clicked_by(egui::PointerButton::Primary)
            && let Some(h) = self.hover_hex
        {
            self.place_room(snap_corner(h));
        }
    }

    fn decor_options(&self, seed: u64) -> DecorOptions {
        let r = &self.edit.room;
        DecorOptions {
            kind: r.kind,
            lights: r.lights,
            front: r.front,
            door: r.door,
            windows: r.windows.max(0) as u32,
            furniture: r.furniture.max(0) as u32,
            vary_sizes: r.vary,
            seed,
            ..DecorOptions::default()
        }
    }

    pub(super) fn place_room(&mut self, corner: u32) {
        let Some(model) = self.room_model() else {
            self.status = t("Analysez d'abord toutes les cartes (panneau d'édition).").into();
            return;
        };
        let seed = self.edit.room.seed;
        let opts = self.decor_options(seed);
        let (nx, ny) = (
            self.edit.room.nx.max(1) as u32,
            self.edit.room.ny.max(1) as u32,
        );
        let (rows, cols) = (self.edit.room.rows as u32, self.edit.room.cols as u32);
        let plan = plan_building(&model, corner, nx, ny, rows, cols, &opts);
        if plan.walls.is_empty() {
            return;
        }
        let e = self.elevation;
        // Deuxième étage : même empreinte (mêmes tailles), autre mobilier, escaliers entre les deux.
        let upper: Option<(RoomPlan, fo_core::room::StairPlan)> = (self.edit.room.second_floor
            && e < 2)
            .then(|| {
                let upper = plan_building(
                    &model,
                    corner,
                    nx,
                    ny,
                    rows,
                    cols,
                    &DecorOptions {
                        seed: seed ^ 0x5DEE_CE66,
                        size_seed: Some(seed),
                        door: false,
                        ..opts.clone()
                    },
                );
                plan_stairs(&model, &plan, &upper, seed).map(|st| (upper, st))
            })
            .flatten();
        let two_floors = upper.is_some();
        let floor_ids: Vec<u16> = if self.edit.room.floor {
            self.room_floor_ids()
        } else {
            Vec::new()
        };
        let roof_ids = if self.edit.room.roof {
            self.room_roof_ids()
        } else {
            Vec::new()
        };
        let squares = floor_squares(&plan.hexes);
        let floor_sq = interior_squares(&plan.hexes);
        let floor_stats = self.analysis.stats(TileLayer::Floor).cloned();
        let roof_stats = self.analysis.stats(TileLayer::Roof).cloned();
        let mut counts = Counts::default();
        let objects_before = self.current.as_ref().map_or(0, |c| c.map.objects[e].len());
        let label = if two_floors {
            "Génération d'un bâtiment à étage"
        } else if nx * ny > 1 {
            "Génération d'un bâtiment"
        } else {
            "Génération d'une pièce"
        };
        self.mutate_as(label, |m, game| {
            place_plan(m, game, &model, e, &plan, &mut counts);
            // Sol (et toit sur le dernier étage seulement).
            fill_tiles(
                m,
                e,
                TileLayer::Floor,
                &floor_sq,
                &floor_ids,
                floor_stats.as_deref(),
                seed,
            );
            if upper.is_none() {
                fill_tiles(
                    m,
                    e,
                    TileLayer::Roof,
                    &squares,
                    &roof_ids,
                    roof_stats.as_deref(),
                    seed ^ 0x9E37_79B9,
                );
            }
            if let Some((upper_plan, st)) = &upper
                && m.ensure_elevation(e + 1)
            {
                let before = counts.placed;
                place_plan(m, game, &model, e + 1, upper_plan, &mut counts);
                counts.upper = counts.placed - before;
                fill_tiles(
                    m,
                    e + 1,
                    TileLayer::Floor,
                    &floor_sq,
                    &floor_ids,
                    floor_stats.as_deref(),
                    seed ^ 0x1234_5678,
                );
                fill_tiles(
                    m,
                    e + 1,
                    TileLayer::Roof,
                    &squares,
                    &roof_ids,
                    roof_stats.as_deref(),
                    seed ^ 0x9E37_79B9,
                );
                // Escaliers : celui du bas monte à l'étage, celui du haut redescend ; on arrive à côté de l'escalier d'en face.
                for (level, go_up) in [(e, true), (e + 1, false)] {
                    let (fid, pid) = if go_up {
                        (st.kinds.up_fid, st.kinds.up_pid)
                    } else {
                        (st.kinds.down_fid, st.kinds.down_pid)
                    };
                    let target = if go_up { e + 1 } else { e };
                    let arrive = if go_up { st.arrive_up } else { st.arrive_down };
                    let id = m.max_object_id() + 1;
                    if let Some(mut obj) = game
                        .proto_info(pid)
                        .and_then(|info| MapObject::from_proto(&info, st.hex, id))
                    {
                        obj.words[word::FID] = fid as i32;
                        if obj.extra.len() >= 2 {
                            obj.extra[0] = stair_destination(target as u32, arrive);
                            obj.extra[1] = -1;
                        }
                        m.add_object(level, obj);
                        counts.stairs += 1;
                    }
                }
            }
            counts.placed > 0
        });
        // De quoi enregistrer cette construction (étage du bas) comme motif : les objets posés et les cases couvertes.
        if let Some(cur) = self.current.as_ref() {
            let objects: Vec<CapturedObject> = cur.map.objects[e]
                .iter()
                .skip(objects_before)
                .filter(|o| o.tile() >= 0 && o.subtype != fo_core::formats::scenery_kind::STAIRS)
                .map(|o| CapturedObject {
                    hex: o.tile() as u32,
                    pro_pid: o.pid(),
                    frm_pid: o.fid(),
                    direction: o.orientation().max(0) as u32,
                    flags: o.flags(),
                })
                .collect();
            let tiles = |roof: bool, ids: &[u16]| -> Vec<CapturedTile> {
                if ids.is_empty() {
                    return Vec::new();
                }
                (if roof { &squares } else { &floor_sq })
                    .iter()
                    .filter_map(|&sq| {
                        cur.map.tile(e, sq).map(|t| CapturedTile {
                            square: sq as u32,
                            tile_id: if roof { t.roof } else { t.floor },
                        })
                    })
                    .collect()
            };
            self.edit.room.last = Some(LastBuild {
                anchor: corner,
                floor: tiles(false, &floor_ids),
                roof: tiles(true, &roof_ids),
                objects,
            });
        }
        let what = if nx * ny > 1 {
            t("Bâtiment généré :")
        } else {
            t("Pièce générée :")
        };
        self.status = format!(
            "{} {} {}, {} {}, {} {}, {} {}",
            what,
            counts.placed,
            t("pièce(s) de mur"),
            plan.windows,
            t("fenêtre(s)"),
            counts.doors,
            t("porte(s)"),
            counts.furniture,
            t("objet(s) de mobilier")
        );
        if counts.lights > 0 {
            self.status = format!(
                "{}, {} {}",
                self.status,
                counts.lights,
                t("source(s) lumineuse(s)")
            );
        }
        if counts.stairs > 0 {
            self.status = format!(
                "{} — {} {} ({} {})",
                self.status,
                counts.stairs,
                t("escalier(s)"),
                counts.upper,
                t("pièce(s) de mur à l'étage")
            );
        } else if self.edit.room.second_floor && !two_floors {
            self.status = format!(
                "{} — {}",
                self.status,
                t("pas de place pour des escaliers : étage non créé")
            );
        }
        if plan.short {
            self.status = format!(
                "{} — {}",
                self.status,
                t("un mur est plus court que demandé : pas assez de données pour ce style")
            );
        }
        if counts.missing > 0 {
            self.status = format!(
                "{} ({} {})",
                self.status,
                counts.missing,
                t("sans prototype")
            );
        }
    }

    /// Aperçu sous le curseur : un losange sur chaque pièce de mur, et le contour du rectangle.
    pub(crate) fn draw_room_overlay(
        &mut self,
        ctx: &egui::Context,
        painter: &egui::Painter,
        view: Rect,
        hex: u32,
    ) {
        let Some(model) = self.room_model() else {
            return;
        };
        // Le coin se pose sur le quadrillage des cases de sol (colonne et ligne paires) : l'aperçu garde la même disposition partout.
        let hex = if self.edit.room.edit_shell.is_some() { hex } else { snap_corner(hex) };
        let (rows, cols) = (self.edit.room.rows as u32, self.edit.room.cols as u32);
        let (nx, ny) = (
            self.edit.room.nx.max(1) as u32,
            self.edit.room.ny.max(1) as u32,
        );
        let plan = if self.edit.room.edit_shell.is_some() {
            self.edited_building_plan(&model)
        } else {
            plan_building(
                &model,
                hex,
                nx,
                ny,
                rows,
                cols,
                &self.decor_options(self.edit.room.seed),
            )
        };
        let cam = self.camera;
        let to_screen = |h: u32| {
            let (x, y) = geom::hex_to_screen(h);
            cam.world_to_screen(view, Pos2::new(x as f32, y as f32))
        };
        for &h in &plan.hexes {
            painter.circle_filled(
                to_screen(h),
                2.0 * cam.zoom.clamp(0.6, 1.5),
                Color32::from_white_alpha(60),
            );
        }
        // Aperçu en transparence : les murs, portes et meubles tels qu'ils seront posés.
        let pieces: Vec<_> = plan
            .walls
            .iter()
            .map(|&(h, fid)| (h, fid, 0u8, (0, 0)))
            .chain(
                plan.doors
                    .iter()
                    .chain(plan.furniture.iter())
                    .map(|p| (p.hex, p.fid, p.orient, p.offset)),
            )
            .collect();
        let mut sorted = pieces;
        sorted.sort_by_key(|&(h, _, _, _)| (h / 200, h % 200));
        for (h, fid, orient, offset) in sorted {
            let sprite = self
                .game
                .as_ref()
                .and_then(|g| g.art.object_sprite(Fid(fid), orient as u32, 0))
                .map(|(_, s)| s);
            let Some(sprite) = sprite else {
                let c = to_screen(h);
                let r = 8.0 * cam.zoom.clamp(0.6, 1.5);
                painter.add(egui::Shape::closed_line(
                    vec![
                        c + egui::vec2(0.0, -r),
                        c + egui::vec2(r, 0.0),
                        c + egui::vec2(0.0, r),
                        c + egui::vec2(-r, 0.0),
                    ],
                    Stroke::new(1.5, Color32::from_rgb(255, 200, 80)),
                ));
                continue;
            };
            let (hx, hy) = geom::hex_to_screen(h);
            let (hx, hy) = (hx + offset.0, hy + offset.1);
            let min = cam.world_to_screen(
                view,
                Pos2::new(
                    hx as f32 + sprite.origin_x as f32,
                    hy as f32 + sprite.origin_y as f32,
                ),
            );
            let max = cam.world_to_screen(
                view,
                Pos2::new(
                    hx as f32 + sprite.origin_x as f32 + sprite.width as f32,
                    hy as f32 + sprite.origin_y as f32 + sprite.height as f32,
                ),
            );
            let tex = self.texture_for(ctx, &sprite);
            painter.image(
                tex,
                Rect::from_min_max(min, max),
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::from_white_alpha(150),
            );
        }
    }
}
