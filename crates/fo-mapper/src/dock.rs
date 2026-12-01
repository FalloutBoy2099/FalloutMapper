//! Panneaux ancrables et détachables (gauche, droite, bas ou fenêtre flottante) pour la vue carte.

use crate::app::MapperApp;
use crate::i18n::t;
use eframe::egui;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum DockZone {
    Left,
    Right,
    Bottom,
    Floating,
}

impl DockZone {
    pub(crate) const ALL: [(Self, &'static str); 4] = [
        (Self::Left, "Gauche"),
        (Self::Right, "Droite"),
        (Self::Bottom, "Bas"),
        (Self::Floating, "Flottant"),
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DockPanel {
    Maps,
    Tools,
    Inspector,
}

impl DockPanel {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Maps => "Cartes",
            Self::Tools => "Outils d'édition",
            Self::Inspector => "Inspecteur",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DockLayout {
    pub maps: DockZone,
    pub tools: DockZone,
    pub inspector: DockZone,
}

impl Default for DockLayout {
    fn default() -> Self {
        Self {
            maps: DockZone::Left,
            tools: DockZone::Right,
            inspector: DockZone::Right,
        }
    }
}

impl DockLayout {
    pub(crate) fn zone(&self, panel: DockPanel) -> DockZone {
        match panel {
            DockPanel::Maps => self.maps,
            DockPanel::Tools => self.tools,
            DockPanel::Inspector => self.inspector,
        }
    }

    pub(crate) fn set_zone(&mut self, panel: DockPanel, zone: DockZone) {
        match panel {
            DockPanel::Maps => self.maps = zone,
            DockPanel::Tools => self.tools = zone,
            DockPanel::Inspector => self.inspector = zone,
        }
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub(crate) fn from_json(s: &str) -> Self {
        serde_json::from_str(s).unwrap_or_default()
    }
}

/// Barre d'en-tête compacte d'un panneau ancrable avec boutons d'ancrage rapide (◀ ▶ ▼ ❐).
fn dock_header(ui: &mut egui::Ui, panel: DockPanel, current: DockZone) -> Option<DockZone> {
    let mut next = None;
    ui.horizontal(|ui| {
        ui.strong(t(panel.title()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (zone, glyph, tip) in [
                (DockZone::Floating, "❐", "Détacher en fenêtre flottante"),
                (DockZone::Bottom, "▼", "Ancrer en bas"),
                (DockZone::Right, "▶", "Ancrer à droite"),
                (DockZone::Left, "◀", "Ancrer à gauche"),
            ] {
                let active = current == zone;
                let btn = egui::Button::new(egui::RichText::new(glyph).small())
                    .selected(active)
                    .frame(active);
                if ui.add(btn).on_hover_text(tip).clicked() && !active {
                    next = Some(zone);
                }
            }
        });
    });
    ui.separator();
    next
}

impl MapperApp {
    fn panel_visible(&self, panel: DockPanel) -> bool {
        match panel {
            DockPanel::Maps => self.show_left,
            DockPanel::Tools => self.show_right && self.edit.enabled,
            DockPanel::Inspector => self.show_right,
        }
    }

    fn panels_in_zone(&self, zone: DockZone) -> Vec<DockPanel> {
        [DockPanel::Maps, DockPanel::Tools, DockPanel::Inspector]
            .into_iter()
            .filter(|&p| self.panel_visible(p) && self.dock.zone(p) == zone)
            .collect()
    }

    fn draw_panel_body(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        panel: DockPanel,
        script_req: &mut Option<String>,
    ) {
        if let Some(new_zone) = dock_header(ui, panel, self.dock.zone(panel)) {
            self.dock.set_zone(panel, new_zone);
        }
        match panel {
            DockPanel::Maps => self.map_list(ui, ctx),
            DockPanel::Tools => self.edit_panel(ui),
            DockPanel::Inspector => {
                if let Some(req) = self.inspector(ui, ctx) {
                    *script_req = Some(req);
                }
            }
        }
    }

    /// Affiche tous les panneaux ancrés (gauche, droite, bas) et flottants de la vue carte.
    /// Renvoie éventuellement le script à ouvrir demandé depuis l'inspecteur.
    pub(crate) fn render_dock_panels(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
    ) -> Option<String> {
        let mut script_req = None;

        // Zone gauche
        let left_panels = self.panels_in_zone(DockZone::Left);
        if !left_panels.is_empty() {
            let default_w = if left_panels == [DockPanel::Maps] {
                260.0
            } else {
                300.0
            };
            egui::Panel::left("dock_left")
                .resizable(true)
                .default_size(default_w)
                .min_size(200.0)
                .show(ui, |ui| {
                    if left_panels == [DockPanel::Maps] {
                        self.draw_panel_body(ui, ctx, DockPanel::Maps, &mut script_req);
                    } else {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for (i, &p) in left_panels.iter().enumerate() {
                                    if i > 0 {
                                        ui.separator();
                                    }
                                    self.draw_panel_body(ui, ctx, p, &mut script_req);
                                }
                                ui.add_space(16.0);
                            });
                    }
                });
        }

        // Zone droite
        let right_panels = self.panels_in_zone(DockZone::Right);
        if !right_panels.is_empty() {
            egui::Panel::right("dock_right")
                .resizable(true)
                .default_size(340.0)
                .min_size(240.0)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for (i, &p) in right_panels.iter().enumerate() {
                                if i > 0 {
                                    ui.separator();
                                }
                                self.draw_panel_body(ui, ctx, p, &mut script_req);
                            }
                            ui.add_space(24.0);
                        });
                });
        }

        // Zone basse
        let bottom_panels = self.panels_in_zone(DockZone::Bottom);
        if !bottom_panels.is_empty() {
            egui::Panel::bottom("dock_bottom")
                .resizable(true)
                .default_size(220.0)
                .min_size(120.0)
                .show(ui, |ui| {
                    ui.columns(bottom_panels.len(), |cols| {
                        for (col, &p) in cols.iter_mut().zip(&bottom_panels) {
                            egui::ScrollArea::vertical()
                                .id_salt(("dock_bottom_scroll", p.title()))
                                .auto_shrink([false, false])
                                .show(col, |ui| {
                                    self.draw_panel_body(ui, ctx, p, &mut script_req);
                                });
                        }
                    });
                });
        }

        // Panneaux flottants détachés
        let floating_panels = self.panels_in_zone(DockZone::Floating);
        for p in floating_panels {
            let mut open = true;
            egui::Window::new(t(p.title()))
                .open(&mut open)
                .resizable(true)
                .collapsible(true)
                .default_width(300.0)
                .default_height(420.0)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            self.draw_panel_body(ui, ctx, p, &mut script_req);
                        });
                });
            if !open {
                let home = match p {
                    DockPanel::Maps => DockZone::Left,
                    DockPanel::Tools | DockPanel::Inspector => DockZone::Right,
                };
                self.dock.set_zone(p, home);
            }
        }

        script_req
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_layout_round_trips_and_resets() {
        let mut d = DockLayout::default();
        assert_eq!(d.zone(DockPanel::Maps), DockZone::Left);
        assert_eq!(d.zone(DockPanel::Tools), DockZone::Right);
        assert_eq!(d.zone(DockPanel::Inspector), DockZone::Right);

        d.set_zone(DockPanel::Tools, DockZone::Floating);
        d.set_zone(DockPanel::Maps, DockZone::Bottom);
        let parsed = DockLayout::from_json(&d.to_json());
        assert_eq!(parsed, d);

        d.reset();
        assert_eq!(d, DockLayout::default());
        assert_eq!(DockLayout::from_json("invalid"), DockLayout::default());
    }
}
