use super::DestKind;
use crate::app::MapperApp;
use crate::edit_ui::Tool;
use eframe::egui::{self, Color32, Pos2, Rect, Stroke};
use fo_core::edge::EdgeRect;
use fo_core::map::exit::SCROLL_BLOCKER_PID;
use fo_core::{MapObject, geom};
use fo_scene::{Layer, Scene};
use std::sync::Arc;

impl MapperApp {
    // ---------------------------------------------------------------- bloqueurs de défilement

    pub(crate) fn blocker_input(&mut self, ui: &egui::Ui, response: &egui::Response) -> bool {
        use crate::edit_ui::BlockerMode;
        let primary = egui::PointerButton::Primary;
        match self.edit.blocker_mode {
            BlockerMode::Rect => {
                if response.drag_started_by(primary) {
                    self.edit.blocker_start = ui.input(|i| i.pointer.press_origin());
                }
                if response.drag_stopped_by(primary)
                    && let Some(start) = self.edit.blocker_start.take()
                    && let Some(end) = ui.input(|i| i.pointer.latest_pos())
                {
                    let (a, b) = (
                        self.camera.screen_to_world(self.canvas_rect, start),
                        self.camera.screen_to_world(self.canvas_rect, end),
                    );
                    self.place_blockers(Rect::from_two_pos(a, b));
                }
                self.edit.blocker_start.is_some()
            }
            BlockerMode::Brush | BlockerMode::Erase => {
                let erase = self.edit.blocker_mode == BlockerMode::Erase;
                let down =
                    response.clicked_by(primary) || response.dragged_by(primary);
                if down && let Some(hex) = self.hover_hex {
                    if erase {
                        self.erase_blocker_at(hex);
                    } else {
                        self.paint_blocker_at(hex);
                    }
                }
                response.dragged_by(primary)
            }
        }
    }

    fn active_blocker_pid(&self) -> u32 {
        match self.edit.blocker_kind {
            crate::edit_ui::BlockerKind::Scroll => SCROLL_BLOCKER_PID,
            crate::edit_ui::BlockerKind::Wall => fo_core::map::exit::WALL_BLOCKER_PID,
        }
    }

    fn paint_blocker_at(&mut self, hex: u32) {
        let e = self.elevation;
        let pid = self.active_blocker_pid();
        let Some(info) = self.game.as_ref().and_then(|g| g.data.proto_info(pid)) else {
            self.status = crate::i18n::t("Prototype de bloqueur introuvable.").into();
            return;
        };
        self.mutate(Some("blocker_brush"), |m, _| {
            if m.objects[e]
                .iter()
                .any(|o| o.pid() == pid && o.tile() == hex as i32)
            {
                return false;
            }
            let id = m.max_object_id() + 1;
            let Some(o) = MapObject::from_proto(&info, hex, id) else {
                return false;
            };
            m.add_object(e, o);
            true
        });
    }

    fn erase_blocker_at(&mut self, hex: u32) {
        let e = self.elevation;
        let pid = self.active_blocker_pid();
        self.mutate(Some("blocker_erase"), |m, _| {
            let before = m.objects[e].len();
            m.objects[e].retain(|o| !(o.pid() == pid && o.tile() == hex as i32));
            m.objects[e].len() != before
        });
    }

    /// Pose des bloqueurs sur le contour du rectangle (en coordonnées du monde).
    fn place_blockers(&mut self, rect: Rect) {
        let e = self.elevation;
        let pid = self.active_blocker_pid();
        let Some(info) = self.game.as_ref().and_then(|g| g.data.proto_info(pid)) else {
            self.status = crate::i18n::t("Prototype de bloqueur introuvable.").into();
            return;
        };
        let border = geom::hexes_on_rect_border(rect.min.x, rect.min.y, rect.max.x, rect.max.y);
        let mut added = 0;
        self.mutate_as("Bloqueurs de défilement", |m, _| {
            for h in border {
                if m.objects[e]
                    .iter()
                    .any(|o| o.pid() == pid && o.tile() == h as i32)
                {
                    continue;
                }
                let id = m.max_object_id() + 1;
                if let Some(o) = MapObject::from_proto(&info, h, id) {
                    m.add_object(e, o);
                    added += 1;
                }
            }
            added > 0
        });
        self.status = format!(
            "{added} {}",
            crate::i18n::t("bloqueur(s) de défilement posé(s)")
        );
    }

    // ---------------------------------------------------------------- limites de défilement (.edg)

    pub(crate) fn edge_editor(&mut self, ui: &mut egui::Ui) {
        let Some(cur) = &self.current else { return };
        let mut edge = cur.map.edge.clone().unwrap_or_default();
        let original = cur.map.edge.clone();
        let player = cur.map.header.player_tile.max(0);
        let mut changed = false;
        ui.collapsing(crate::i18n::t("Limites de défilement (.edg)"), |ui| {
            ui.label(crate::i18n::t("Zones en numéros d'hexagones (gauche, haut, droite, bas). Sans zone, pas de fichier."));
            for el in 0..3 {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(format!("{} {el} — {} {}", crate::i18n::t("Élévation"), edge.elevations[el].zones.len(), crate::i18n::t("zone(s)")));
                    if ui.small_button(crate::i18n::t("+ zone")).clicked() {
                        edge.elevations[el].zones.push(EdgeRect { left: player, top: player, right: player, bottom: player });
                        changed = true;
                    }
                });
                let mut remove = None;
                for (z, zone) in edge.elevations[el].zones.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        for v in [&mut zone.left, &mut zone.top, &mut zone.right, &mut zone.bottom] {
                            changed |= ui.add(crate::stepper::Stepper::new(v).range(0..=(geom::HEX_COUNT as i32 - 1)).speed(20.0)).changed();
                        }
                        if ui.small_button("✕").clicked() {
                            remove = Some(z);
                        }
                    });
                }
                if let Some(z) = remove {
                    edge.elevations[el].zones.remove(z);
                    changed = true;
                }
            }
            if edge.elevations[0].zones.is_empty() && edge.total_zones() > 0 {
                ui.colored_label(Color32::from_rgb(255, 190, 80), crate::i18n::t("L'élévation 0 doit avoir une zone pour que le fichier soit valide."));
            }
        });
        if changed {
            let value = (!edge.is_empty() || original.is_some()).then_some(edge);
            self.mutate(Some("edge"), |m, _| {
                m.edge = value;
                true
            });
        }
    }

    // ---------------------------------------------------------------- repères

    /// Tracé de sortie en cours, rectangle de bloqueurs et zones de défilement.
    pub(crate) fn draw_exit_overlay(
        &self,
        painter: &egui::Painter,
        view: Rect,
        _scene: &Arc<Scene>,
    ) {
        let cam = self.camera;
        let to_screen = |h: u32| {
            let (x, y) = geom::hex_to_screen(h);
            cam.world_to_screen(view, Pos2::new(x as f32, y as f32))
        };
        if self.edit.tool == Tool::Exit && !self.edit.exit.points.is_empty() {
            let mut pts: Vec<Pos2> = self
                .edit
                .exit
                .points
                .iter()
                .map(|&h| to_screen(h))
                .collect();
            if let Some(h) = self.hover_hex {
                pts.push(to_screen(h));
            }
            let color = match self.edit.exit.kind {
                DestKind::World | DestKind::Town => Color32::from_rgb(190, 115, 60),
                DestKind::Map => Color32::from_rgb(255, 210, 60),
            };
            painter.add(egui::Shape::line(pts.clone(), Stroke::new(2.0, color)));
            for p in pts {
                painter.circle_filled(p, 3.0, color);
            }
        }
        if let Some(start) = self.edit.blocker_start
            && let Some(end) = painter.ctx().input(|i| i.pointer.latest_pos())
        {
            let r = Rect::from_two_pos(start, end);
            painter.rect_filled(r, 0.0, Color32::from_rgba_unmultiplied(255, 120, 60, 30));
            painter.rect_stroke(
                r,
                0.0,
                Stroke::new(1.0, Color32::from_rgb(255, 120, 60)),
                egui::StrokeKind::Inside,
            );
        }
        // Zones de défilement de l'élévation courante : polygone passant par les hexagones des quatre coins.
        if self.show_edges
            && let Some(edge) = self.current.as_ref().and_then(|c| c.map.edge.as_ref())
        {
            for z in &edge.elevations[self.elevation].zones {
                let corners = [z.left, z.top, z.right, z.bottom];
                if corners
                    .iter()
                    .all(|&c| (0..geom::HEX_COUNT as i32).contains(&c))
                {
                    let pts: Vec<Pos2> = corners.iter().map(|&c| to_screen(c as u32)).collect();
                    painter.add(egui::Shape::closed_line(
                        pts,
                        Stroke::new(2.0, Color32::from_rgb(180, 120, 255)),
                    ));
                }
            }
        }
    }

    /// La couche donnée est-elle une couche d'éléments de la famille « sorties et bloqueurs » ?
    #[allow(dead_code)]
    pub(crate) fn is_special_layer(layer: Layer) -> bool {
        matches!(layer, Layer::Exit | Layer::Blocker)
    }
}
