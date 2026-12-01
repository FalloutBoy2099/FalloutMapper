//! Petites fonctions d'édition et d'aide : copier/coller, menu contextuel, légende des repères.

use crate::app::MapperApp;
use crate::i18n::t;
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2};
use fo_core::geom;
use fo_core::map::MapObject;
use fo_scene::ObjectRef;

/// Presse-papiers d'objets et de cases (sols/toits) avec leur point d'ancrage.
#[derive(Clone, Default)]
pub(crate) struct Clipboard {
    pub objects: Vec<MapObject>,
    pub anchor: u32,
    pub tiles: Vec<(fo_core::map::TileLayer, u32, u16)>,
    pub anchor_square: Option<u32>,
}

impl MapperApp {
    pub(crate) fn copy_selected(&mut self) {
        let e = self.elevation;
        let indices = self.selection.object_indices(e);
        let selected_tiles = self.selection.tiles().to_vec();
        let Some(cur) = &self.current else { return };
        let objects: Vec<MapObject> = indices
            .iter()
            .filter_map(|&i| cur.map.objects[e].get(i).cloned())
            .collect();
        let tiles: Vec<(fo_core::map::TileLayer, u32, u16)> = selected_tiles
            .iter()
            .filter_map(|t| {
                let tile = cur.map.tile(e, t.square as usize)?;
                let id = match t.layer {
                    fo_core::map::TileLayer::Floor => tile.floor,
                    fo_core::map::TileLayer::Roof => tile.roof,
                };
                (id != fo_core::map::EMPTY_TILE).then_some((t.layer, t.square, id))
            })
            .collect();
        if objects.is_empty() && tiles.is_empty() {
            return;
        }
        let anchor = self
            .selection
            .primary()
            .and_then(|r| self.object(r))
            .map(|o| o.tile())
            .filter(|t| *t >= 0)
            .map(|t| t as u32)
            .or_else(|| {
                tiles.first().map(|(_, sq, _)| {
                    let (c, r) = (sq % geom::SQUARE_GRID_WIDTH, sq / geom::SQUARE_GRID_WIDTH);
                    (r * 2) * geom::HEX_GRID_WIDTH + c * 2
                })
            })
            .unwrap_or(0);
        let anchor_square = tiles.first().map(|(_, sq, _)| *sq);
        self.status = if tiles.is_empty() {
            format!("{} {}", objects.len(), t("objet(s) copié(s)"))
        } else if objects.is_empty() {
            format!("{} {}", tiles.len(), t("cases"))
        } else {
            format!(
                "{} {} + {} {}",
                objects.len(),
                t("objet(s) copié(s)"),
                tiles.len(),
                t("cases")
            )
        };
        self.clip = Some(Clipboard {
            objects,
            anchor,
            tiles,
            anchor_square,
        });
    }

    pub(crate) fn cut_selected(&mut self) {
        self.copy_selected();
        self.delete_selected();
    }

    /// Active le mode collage interactif : un fantôme suit le curseur, chaque clic gauche pose une copie, Échap ou clic droit quitte.
    pub(crate) fn paste_clipboard(&mut self) {
        if self.clip.is_none() || !self.edit.enabled {
            return;
        }
        self.edit.pasting = true;
        self.status = t("Mode collage : clic gauche pour coller, Échap ou clic droit pour quitter.").into();
    }

    /// Colle des objets et/ou cases sur la carte active autour de `target`.
    pub(crate) fn paste_objects(&mut self, clip: &Clipboard, target: u32) {
        let e = self.elevation;
        let mut created = Vec::new();
        let mut pasted_tiles = Vec::new();
        let (tc, tr) = geom::hex_col_row(target);
        let target_sq = (tr / 2) * geom::SQUARE_GRID_WIDTH + (tc / 2);
        let w = geom::SQUARE_GRID_WIDTH as i32;
        self.mutate_as("Collage", |m, _| {
            for o in &clip.objects {
                let tile = (o.tile() >= 0)
                    .then(|| geom::hex_translate(o.tile() as u32, clip.anchor, target))
                    .flatten()
                    .unwrap_or(target);
                let copy = o.duplicate_at(tile, m.max_object_id() + 1);
                created.push(m.add_object(e, copy));
            }
            if let Some(base_sq) = clip.anchor_square {
                let (bc, br) = ((base_sq % geom::SQUARE_GRID_WIDTH) as i32, (base_sq / geom::SQUARE_GRID_WIDTH) as i32);
                let (dc, dr) = (
                    (target_sq % geom::SQUARE_GRID_WIDTH) as i32 - bc,
                    (target_sq / geom::SQUARE_GRID_WIDTH) as i32 - br,
                );
                for &(layer, sq, id) in &clip.tiles {
                    let nc = (sq % geom::SQUARE_GRID_WIDTH) as i32 + dc;
                    let nr = (sq / geom::SQUARE_GRID_WIDTH) as i32 + dr;
                    if (0..w).contains(&nc) && (0..w).contains(&nr) {
                        let dst = (nr * w + nc) as u32;
                        m.set_tile(e, dst as usize, layer, id);
                        pasted_tiles.push(crate::selection::TileRef { layer, square: dst });
                    }
                }
            }
            !created.is_empty() || !pasted_tiles.is_empty()
        });
        if !created.is_empty() || !pasted_tiles.is_empty() {
            let picks = created
                .into_iter()
                .map(|i| {
                    crate::selection::Pick::Object(ObjectRef {
                        elevation: e as u8,
                        index: i as u32,
                    })
                })
                .chain(pasted_tiles.into_iter().map(crate::selection::Pick::Tile));
            self.selection
                .apply(crate::selection::Combine::Replace, picks);
        }
    }

    /// Menu contextuel (clic droit) sur la carte : cloner, supprimer, ouvrir le script de l'élément sélectionné.
    pub(crate) fn canvas_context_menu(&mut self, response: &egui::Response) {
        if !self.edit.enabled || self.edit.pasting {
            return;
        }
        let primary = self.selection.primary();
        let script = primary
            .and_then(|r| self.object(r))
            .and_then(|o| self.current.as_ref()?.map.find_script(o.script_id()))
            .and_then(|entry| {
                self.game
                    .as_ref()?
                    .data
                    .script_file(entry.list_index().max(0) as usize)
            });
        let has_selection = !self.selection.is_empty();
        let has_clip = self.clip.is_some();
        let mut action = None;
        response.context_menu(|ui| {
            ui.set_min_width(190.0);
            if ui
                .add_enabled(has_selection, egui::Button::new(t("Cloner")))
                .clicked()
            {
                action = Some(0);
            }
            if ui
                .add_enabled(has_selection, egui::Button::new(t("Copier (Ctrl+C)")))
                .clicked()
            {
                action = Some(1);
            }
            if ui
                .add_enabled(has_clip, egui::Button::new(t("Coller (Ctrl+V)")))
                .clicked()
            {
                action = Some(2);
            }
            if ui
                .add_enabled(has_selection, egui::Button::new(t("Supprimer")))
                .clicked()
            {
                action = Some(3);
            }
            if primary.is_some() {
                ui.separator();
                if ui.button(t("Mettre au-dessus")).clicked() {
                    action = Some(5);
                }
                ui.menu_button(t("Ordre de dessin"), |ui| {
                    if ui.button(t("Premier plan")).clicked() {
                        action = Some(6);
                    }
                    if ui.button(t("Avancer")).clicked() {
                        action = Some(7);
                    }
                    if ui.button(t("Reculer")).clicked() {
                        action = Some(8);
                    }
                    if ui.button(t("Arrière-plan")).clicked() {
                        action = Some(9);
                    }
                });
                if ui.button(t("Prototypes (.pro)…")).clicked() {
                    action = Some(10);
                }
            }
            ui.separator();
            if ui
                .add_enabled(script.is_some(), egui::Button::new(t("Voir le script")))
                .clicked()
            {
                action = Some(4);
            }
            if action.is_some() {
                ui.close();
            }
        });
        match action {
            Some(0) => self.duplicate_selected(),
            Some(1) => self.copy_selected(),
            Some(2) => self.paste_clipboard(),
            Some(3) => self.delete_selected(),
            Some(4) => self.open_script_request = script,
            Some(5) => self.put_selected_on_top(),
            Some(6) => self.reorder_selected(fo_core::map::DrawOrder::Front),
            Some(7) => self.reorder_selected(fo_core::map::DrawOrder::Forward),
            Some(8) => self.reorder_selected(fo_core::map::DrawOrder::Backward),
            Some(9) => self.reorder_selected(fo_core::map::DrawOrder::Back),
            Some(10) => {
                if let Some(pid) = primary.and_then(|r| self.object(r)).map(MapObject::pid) {
                    self.open_proto_editor(pid);
                }
            }
            _ => {}
        }
    }

    fn reorder_selected(&mut self, order: fo_core::map::DrawOrder) {
        let Some(r) = self.selection.primary() else {
            return;
        };
        let (e, idx) = (r.elevation as usize, r.index as usize);
        let mut moved = None;
        self.mutate_as("Ordre de dessin", |m, _| {
            moved = m.reorder_object(e, idx, order);
            moved.is_some()
        });
        if let Some(new_idx) = moved {
            self.selection.set_object(Some(ObjectRef {
                elevation: r.elevation,
                index: new_idx as u32,
            }));
        }
    }

    fn put_selected_on_top(&mut self) {
        let Some(r) = self.selection.primary() else {
            return;
        };
        let (e, idx) = (r.elevation as usize, r.index as usize);
        let mut moved = None;
        self.mutate_as("Mettre au-dessus", |m, _| {
            moved = m.put_on_top(e, idx);
            moved.is_some()
        });
        if let Some(new_idx) = moved {
            self.selection.set_object(Some(ObjectRef {
                elevation: r.elevation,
                index: new_idx as u32,
            }));
        }
    }

    /// Étire la sélection (objets, sols et toits) : la bande du milieu est répétée sur chaque axe.
    pub(crate) fn stretch_section(&mut self, ui: &mut egui::Ui) {
        let obj_n = self.selection.objects().len();
        let tile_n = self.selection.tiles().len();
        if obj_n < 2 && tile_n < 2 {
            return;
        }
        ui.collapsing(t("Étirer la sélection (pièce)"), |ui| {
            ui.label(t("Répète la bande centrale du groupe sur chaque axe de l'écran ; les bords gardent leur forme."));
            ui.horizontal(|ui| {
                ui.label("↘");
                ui.add(crate::stepper::Stepper::new(&mut self.edit.stretch.0).range(0..=60));
                ui.label("↙");
                ui.add(crate::stepper::Stepper::new(&mut self.edit.stretch.1).range(0..=60));
            });
            let (du, dv) = (self.edit.stretch.0.max(0) as u32, self.edit.stretch.1.max(0) as u32);
            if ui.add_enabled(du + dv > 0, egui::Button::new(t("Étirer"))).clicked() {
                self.stretch_selection(du, dv);
            }
        });
    }

    #[cfg(feature = "dev-tools")]
    pub(crate) fn stretch_for_test(&mut self, du: u32, dv: u32) {
        self.stretch_selection(du, dv);
    }

    fn stretch_selection(&mut self, du: u32, dv: u32) {
        let e = self.elevation;
        let indices = self.selection.object_indices(e);
        let selected_tiles = self.selection.tiles().to_vec();
        let Some(cur) = &self.current else { return };
        let originals: Vec<MapObject> = indices
            .iter()
            .filter_map(|&i| cur.map.objects[e].get(i).cloned())
            .collect();
        let hexes: Vec<u32> = originals
            .iter()
            .filter(|o| o.tile() >= 0)
            .map(|o| o.tile() as u32)
            .collect();
        if hexes.len() != originals.len() {
            self.status =
                t("Étirement impossible : un objet de la sélection n'est pas sur la carte.")
                    .to_string();
            return;
        }
        let placed = if hexes.len() >= 2 {
            fo_core::stretch::stretch(&hexes, du, dv)
        } else {
            Vec::new()
        };
        let mut tile_ops = Vec::new();
        for layer in [fo_core::map::TileLayer::Floor, fo_core::map::TileLayer::Roof] {
            let src: Vec<(u32, u16)> = selected_tiles
                .iter()
                .filter(|t| t.layer == layer)
                .filter_map(|t| {
                    let tile = cur.map.tile(e, t.square as usize)?;
                    let id = match layer {
                        fo_core::map::TileLayer::Floor => tile.floor,
                        fo_core::map::TileLayer::Roof => tile.roof,
                    };
                    Some((t.square, id))
                })
                .collect();
            if src.len() >= 2 {
                let squares: Vec<u32> = src.iter().map(|(sq, _)| *sq).collect();
                let stretched = fo_core::stretch::stretch_squares(&squares, du, dv);
                if !stretched.is_empty() {
                    tile_ops.push((layer, src, stretched));
                }
            }
        }
        if placed.is_empty() && tile_ops.is_empty() {
            return;
        }
        let before = placed.len();
        let mut created = Vec::new();
        let mut new_tiles = Vec::new();
        let mut removed = indices.clone();
        removed.sort_unstable();
        self.mutate_as("Étirement", |m, _| {
            let mut changed = false;
            if !placed.is_empty() {
                for &i in removed.iter().rev() {
                    m.remove_object(e, i);
                }
                for p in &placed {
                    let copy = originals[p.source].duplicate_at(p.hex, m.max_object_id() + 1);
                    created.push(m.add_object(e, copy));
                }
                changed = true;
            }
            for (layer, src, stretched) in &tile_ops {
                for &(sq, _) in src {
                    m.set_tile(e, sq as usize, *layer, fo_core::map::EMPTY_TILE);
                }
                for p in stretched {
                    let id = src[p.source].1;
                    m.set_tile(e, p.square as usize, *layer, id);
                    new_tiles.push(crate::selection::TileRef {
                        layer: *layer,
                        square: p.square,
                    });
                }
                changed = true;
            }
            changed
        });
        if !created.is_empty() || !new_tiles.is_empty() {
            self.selection.clear();
            let picks = created
                .into_iter()
                .map(|i| {
                    crate::selection::Pick::Object(ObjectRef {
                        elevation: e as u8,
                        index: i as u32,
                    })
                })
                .chain(new_tiles.iter().copied().map(crate::selection::Pick::Tile));
            self.selection.apply(crate::selection::Combine::Replace, picks);
            if before > 0 {
                self.status = format!(
                    "{} → {before} {}",
                    originals.len(),
                    t("objets après étirement")
                );
            } else {
                self.status = format!(
                    "{} → {} {}",
                    selected_tiles.len(),
                    new_tiles.len(),
                    t("cases")
                );
            }
        }
    }

    /// Entoure les objets qui portent un script.
    pub(crate) fn draw_scripted(
        &self,
        painter: &egui::Painter,
        view: Rect,
        scene: &fo_scene::Scene,
    ) {
        let stroke = Stroke::new(1.5, Color32::from_rgb(255, 80, 220));
        for item in scene.items.iter() {
            let Some(r) = item.object else { continue };
            if self.object(r).is_none_or(|o| o.script_id() < 0) {
                continue;
            }
            let rect = Rect::from_min_size(
                Pos2::new(item.x as f32, item.y as f32),
                Vec2::new(item.sprite.width as f32, item.sprite.height as f32),
            );
            let sr = Rect::from_min_max(
                self.camera.world_to_screen(view, rect.min),
                self.camera.world_to_screen(view, rect.max),
            );
            if view.intersects(sr) {
                painter.rect_stroke(sr, 2.0, stroke, egui::StrokeKind::Outside);
            }
        }
    }

    pub(crate) fn legend_window(&mut self, ctx: &egui::Context) {
        if !self.legend_open {
            return;
        }
        let mut open = true;
        egui::Window::new(t("Légende des repères"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                let row = |ui: &mut egui::Ui, draw: &dyn Fn(&egui::Painter, Rect), text: &str| {
                    ui.horizontal(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(30.0, 22.0), egui::Sense::hover());
                        draw(ui.painter(), rect);
                        ui.label(text);
                    });
                };
                let circle = |color: Color32, r: f32| {
                    move |p: &egui::Painter, rect: Rect| {
                        p.circle_stroke(rect.center(), r, Stroke::new(1.5, color));
                    }
                };
                row(
                    ui,
                    &circle(Color32::from_rgb(80, 255, 120), 9.0),
                    t("Point de départ du joueur"),
                );
                row(
                    ui,
                    &circle(Color32::from_rgb(255, 210, 60), 6.0),
                    t("Grille de sortie (vers une autre carte)"),
                );
                row(
                    ui,
                    &circle(Color32::from_rgb(190, 115, 60), 6.0),
                    t("Grille de sortie (vers la carte du monde)"),
                );
                row(
                    ui,
                    &circle(Color32::from_rgb(90, 170, 255), 6.0),
                    t("Script spatial (déclenché au passage)"),
                );
                row(
                    ui,
                    &circle(Color32::from_rgba_unmultiplied(200, 200, 200, 90), 3.0),
                    t("Objet masqué"),
                );
                row(
                    ui,
                    &|p, rect| {
                        p.rect_stroke(
                            rect.shrink(4.0),
                            2.0,
                            Stroke::new(1.5, Color32::from_rgb(255, 80, 220)),
                            egui::StrokeKind::Outside,
                        );
                    },
                    t("Objet ou créature avec un script (Affichage › Surligner)"),
                );
                row(
                    ui,
                    &|p, rect| {
                        p.rect_stroke(
                            rect.shrink(4.0),
                            0.0,
                            Stroke::new(1.5, Color32::from_rgb(255, 80, 80)),
                            egui::StrokeKind::Outside,
                        );
                    },
                    t("Élément sélectionné"),
                );
                row(
                    ui,
                    &|p, rect| {
                        p.line_segment(
                            [rect.left_center(), rect.right_center()],
                            Stroke::new(2.0, Color32::from_rgb(180, 100, 255)),
                        );
                    },
                    t("Limite de défilement (.edg)"),
                );
                row(
                    ui,
                    &|p, rect| {
                        p.rect_filled(
                            rect.shrink(4.0),
                            0.0,
                            Color32::from_rgba_unmultiplied(255, 190, 40, 90),
                        );
                    },
                    t("Zone de bloqueurs de défilement"),
                );
                row(
                    ui,
                    &|p, rect| {
                        let c = rect.center();
                        let pts: Vec<Pos2> = crate::edit_ui::HEX_OUTLINE
                            .iter()
                            .map(|&(dx, dy)| Pos2::new(c.x + dx * 0.7, c.y + dy * 0.7 - 1.0))
                            .collect();
                        p.add(egui::Shape::closed_line(
                            pts,
                            Stroke::new(1.0, Color32::from_gray(150)),
                        ));
                    },
                    t("Grille hexagonale"),
                );
            });
        self.legend_open = open;
    }
}
