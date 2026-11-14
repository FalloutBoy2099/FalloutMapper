//! Outil « Mesure » : deux clics donnent la distance entre deux hexagones (en pas de marche), avec la ligne droite qui les relie. Un troisième
//! clic recommence ; avant le deuxième, la distance jusqu'au curseur s'affiche en direct. Utile pour régler le rayon d'un script spatial.

use crate::app::MapperApp;
use crate::i18n::t;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Stroke};
use fo_core::geom;

impl MapperApp {
    pub(crate) fn measure_input(&mut self, response: &egui::Response) {
        if !response.clicked_by(egui::PointerButton::Primary) {
            return;
        }
        let Some(hex) = self.hover_hex else { return };
        self.edit.measure = match self.edit.measure {
            Some((from, None)) => Some((from, Some(hex))),
            _ => Some((hex, None)),
        };
    }

    pub(crate) fn draw_measure_overlay(&self, painter: &egui::Painter, view: egui::Rect, hover: u32) {
        let Some((from, to)) = self.edit.measure else { return };
        let end = to.unwrap_or(hover);
        let cam = self.camera;
        let at = |h: u32| {
            let (x, y) = geom::hex_to_screen(h);
            cam.world_to_screen(view, Pos2::new(x as f32, y as f32))
        };
        let (a, b) = (at(from), at(end));
        let color = if to.is_some() { Color32::from_rgb(255, 210, 60) } else { Color32::from_rgb(120, 220, 255) };
        for h in geom::hex_line(from, end) {
            painter.circle_filled(at(h), 2.5, color);
        }
        painter.line_segment([a, b], Stroke::new(1.5, color));
        painter.circle_stroke(a, 7.0, Stroke::new(2.0, color));
        painter.circle_stroke(b, 7.0, Stroke::new(2.0, color));
        let text = format!("{} {}", geom::hex_distance(from, end), t("hex"));
        let mid = Pos2::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0 - 12.0);
        let galley = painter.layout_no_wrap(text, FontId::proportional(14.0), Color32::WHITE);
        let rect = Align2::CENTER_CENTER.anchor_size(mid, galley.size()).expand(3.0);
        painter.rect_filled(rect, 4.0, Color32::from_black_alpha(190));
        painter.galley(rect.shrink(3.0).min, galley, Color32::WHITE);
    }

    pub(crate) fn measure_panel(&mut self, ui: &mut egui::Ui) {
        ui.label(t("Cliquez deux hexagones : la distance s'affiche en pas de marche. Un troisième clic recommence."));
        ui.add_space(6.0);
        match self.edit.measure {
            Some((from, Some(to))) => {
                let (fc, fr) = geom::hex_col_row(from);
                let (tc, tr) = geom::hex_col_row(to);
                egui::Grid::new("measure_grid").num_columns(2).show(ui, |ui| {
                    ui.label(t("Départ"));
                    ui.label(format!("{from}  ({fc}, {fr})"));
                    ui.end_row();
                    ui.label(t("Arrivée"));
                    ui.label(format!("{to}  ({tc}, {tr})"));
                    ui.end_row();
                    ui.label(t("Distance"));
                    ui.label(egui::RichText::new(format!("{} {}", geom::hex_distance(from, to), t("hexagones"))).strong());
                    ui.end_row();
                });
                ui.label(egui::RichText::new(t("Le rayon d'un script spatial se compte dans la même unité.")).weak());
                if ui.button(t("Effacer la mesure")).clicked() {
                    self.edit.measure = None;
                }
            }
            Some((from, None)) => {
                ui.label(format!("{} {from}", t("Départ")));
                ui.label(t("Cliquez le deuxième hexagone."));
            }
            None => {
                ui.label(t("Cliquez le premier hexagone."));
            }
        }
    }
}
