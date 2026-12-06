//! Fichier : nouvelle carte, fermer, miniatures de toutes les cartes, lancer le jeu sur la carte courante.

mod play;
mod thumbs;

pub(crate) use thumbs::ThumbsState;

use crate::app::{Confirm, MapperApp};
use crate::loader::LoadedMap;
use eframe::egui::{self, Color32, Vec2};
use fo_core::map::ELEVATION_COUNT;
use fo_core::Map;
use fo_scene::{Scene, build_scene};

use std::sync::Arc;




#[derive(Debug)]
pub(crate) struct NewMapDialog {
    pub name: String,
    pub elevations: usize,
    pub template: Template,
    pub error: Option<String>,
}

/// Gabarit d'une nouvelle carte : remplissage initial des sols.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Template {
    #[default]
    Empty,
    Desert,
    Coast,
    Town,
    Interior,
}

impl Template {
    pub(crate) const ALL: [Template; 5] = [
        Template::Empty,
        Template::Desert,
        Template::Coast,
        Template::Town,
        Template::Interior,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Template::Empty => "Vide",
            Template::Desert => "Désert",
            Template::Coast => "Côte",
            Template::Town => "Ville",
            Template::Interior => "Intérieur",
        }
    }

    pub(crate) fn help(self) -> &'static str {
        match self {
            Template::Empty => "Aucune tuile : tout est à peindre.",
            Template::Desert => "Sol de terre et de sable sur toute la carte.",
            Template::Coast => "Mer à gauche, rivage, puis terre.",
            Template::Town => "Sol de terre traversé par une route.",
            Template::Interior => "Sol de bâtiment partout, sans toit.",
        }
    }

    /// Préfixes de noms de tuiles (dans `tiles.lst`) utilisés par le gabarit : (terre, accent).
    fn prefixes(self) -> (&'static str, &'static str) {
        match self {
            Template::Empty => ("", ""),
            Template::Desert => ("tp", "tp"),
            Template::Coast => ("seas", "shore"),
            Template::Town => ("tp", "road"),
            Template::Interior => ("hola", "hola"),
        }
    }

    /// Remplit les sols de `map` selon le gabarit, avec les tuiles de `names` (contenu de `tiles.lst`).
    pub(crate) fn apply(self, map: &mut Map, names: &[String]) {
        let (base, accent) = self.prefixes();
        if base.is_empty() {
            return;
        }
        let ids = |prefix: &str| -> Vec<u16> {
            names
                .iter()
                .enumerate()
                .filter(|(i, n)| *i >= 2 && n.to_ascii_lowercase().starts_with(prefix))
                .map(|(i, _)| i as u16)
                .take(6)
                .collect()
        };
        let (base_ids, accent_ids, ground_ids) = (ids(base), ids(accent), ids("tp"));
        if base_ids.is_empty() {
            return;
        }
        for e in 0..ELEVATION_COUNT {
            if !map.header.has_elevation(e) {
                continue;
            }
            for square in 0..10_000usize {
                let (row, col) = (square / 100, square % 100);
                let pick = |ids: &[u16]| ids[(row * 7 + col * 3) % ids.len()];
                let id = match self {
                    Template::Coast if col < 40 => pick(&base_ids),
                    Template::Coast if col < 44 && !accent_ids.is_empty() => pick(&accent_ids),
                    Template::Coast if !ground_ids.is_empty() => pick(&ground_ids),
                    Template::Town if (48..52).contains(&row) && !accent_ids.is_empty() => {
                        pick(&accent_ids)
                    }
                    _ => pick(&base_ids),
                };
                map.set_tile(e, square, fo_core::map::TileLayer::Floor, id);
            }
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct FileUi {
    pub new_map: Option<NewMapDialog>,
    pub thumbs: ThumbsState,
    /// La modification de la configuration de départ a été acceptée pendant cette session.
    pub play_confirmed: bool,
    pub play_dialog: bool,
    /// Gabarit choisi dans la fenêtre « Nouvelle carte », appliqué à la création.
    pub new_map_template: Template,
}

/// Nom de fichier de carte valide : 1 à 8 caractères `a-z`, `0-9`, `_`.
pub(crate) fn valid_map_name(name: &str) -> bool {
    (1..=8).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

impl MapperApp {
    // ---------------------------------------------------------------- nouvelle carte et fermeture

    pub(crate) fn open_new_map_dialog(&mut self) {
        if self.game.is_some() {
            self.file.new_map = Some(NewMapDialog {
                name: String::new(),
                elevations: 1,
                template: Template::Empty,
                error: None,
            });
        }
    }

    /// Demande de création : confirmation si la carte actuelle a des modifications non enregistrées.
    pub(crate) fn request_new_map(&mut self, name: &str, elevations: usize) {
        self.create_new_map(name, elevations);
    }

    pub(crate) fn create_new_map(&mut self, name: &str, elevations: usize) {
        if self.game.is_none() {
            return;
        }
        if self.current.is_some() {
            self.open_new_tab();
        }
        self.ensure_tab();
        let Some(g) = &self.game else { return };
        let mut map = Map::new_empty(name, elevations);
        let names = g.data.list("art/tiles/tiles.lst");
        std::mem::take(&mut self.file.new_map_template).apply(&mut map, &names);
        self.install_new_map(name, map);
    }

    /// Met une carte construite en mémoire dans l'onglet courant (non enregistrée).
    pub(crate) fn install_new_map(&mut self, name: &str, map: Map) {
        let Some(g) = &self.game else { return };
        let mut scenes: [Option<Arc<Scene>>; ELEVATION_COUNT] = Default::default();
        for (e, slot) in scenes.iter_mut().enumerate() {
            if map.header.has_elevation(e) {
                *slot = Some(Arc::new(build_scene(&map, e, &g.art)));
            }
        }
        self.scripts.set_map(&g.data, &map);
        self.current = Some(LoadedMap {
            file: name.to_string(),
            map: Arc::new(map),
            scenes,
            millis: 0,
        });
        self.elevation = 0;
        self.selection.clear();
        self.needs_fit = true;
        self.reset_edit_for_new_map();
        // Une carte neuve n'existe pas encore sur le disque : elle est « modifiée » tant qu'elle n'est pas enregistrée.
        self.edit.dirty = true;
        self.edit.enabled = true;
        self.status = format!(
            "{} {} ({})",
            crate::i18n::t("Nouvelle carte"),
            crate::i18n::quote(name),
            crate::i18n::t("non enregistrée")
        );
    }

    pub(crate) fn request_close(&mut self) {
        if self.edit.dirty {
            self.confirm = Some(Confirm::Close);
        } else {
            self.close_map();
        }
    }

    pub(crate) fn close_map(&mut self) {
        self.current = None;
        self.selection.clear();
        self.reset_edit_for_new_map();
        self.drop_active_tab();
        self.status = crate::i18n::t("Carte fermée").into();
    }

    pub(crate) fn new_map_window(&mut self, ctx: &egui::Context) {
        let Some(dlg) = &mut self.file.new_map else {
            return;
        };
        let mut create = false;
        let mut cancel = false;
        egui::Window::new(crate::i18n::t("Nouvelle carte"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_min_width(460.0);
                ui.label(egui::RichText::new(crate::i18n::t("Nouvelle carte")).heading());
                ui.add_space(4.0);
                egui::Grid::new("new_map_fields")
                    .num_columns(2)
                    .spacing([14.0, 10.0])
                    .show(ui, |ui| {
                        ui.label(crate::i18n::t("Nom du fichier"));
                        ui.add(
                            egui::TextEdit::singleline(&mut dlg.name)
                                .hint_text(crate::i18n::t("8 caractères max"))
                                .desired_width(180.0),
                        );
                        ui.end_row();
                        ui.label(crate::i18n::t("Élévations"));
                        ui.horizontal(|ui| {
                            for n in 1..=3 {
                                ui.selectable_value(&mut dlg.elevations, n, n.to_string());
                            }
                        });
                        ui.end_row();
                    });
                ui.add_space(6.0);
                ui.label(crate::i18n::t("Gabarit"));
                ui.horizontal_wrapped(|ui| {
                    for t in Template::ALL {
                        if ui
                            .add(
                                egui::Button::new(crate::i18n::t(t.label()))
                                    .selected(dlg.template == t)
                                    .min_size(Vec2::new(84.0, 32.0)),
                            )
                            .on_hover_text(crate::i18n::t(t.help()))
                            .clicked()
                        {
                            dlg.template = t;
                        }
                    }
                });
                ui.label(egui::RichText::new(crate::i18n::t(dlg.template.help())).weak());
                if let Some(e) = &dlg.error {
                    ui.colored_label(Color32::LIGHT_RED, e);
                }
                use crate::ui_kit::FooterButton as B;
                match crate::ui_kit::footer(
                    ui,
                    &[
                        B::normal(crate::i18n::t("Annuler")),
                        B::primary(crate::i18n::t("Créer")),
                    ],
                ) {
                    Some(0) => cancel = true,
                    Some(1) => create = true,
                    _ => {}
                }
            });
        if cancel {
            self.file.new_map = None;
        } else if create {
            let (name, elevations, template) = (
                dlg.name.trim().to_ascii_lowercase(),
                dlg.elevations,
                dlg.template,
            );
            let exists = self
                .game
                .as_ref()
                .is_some_and(|g| g.maps.iter().any(|m| m.file == name));
            if !valid_map_name(&name) {
                dlg.error =
                    Some(crate::i18n::t("Le nom doit faire 1 à 8 caractères : a–z, 0–9, _").into());
            } else if exists {
                dlg.error = Some(crate::i18n::t("Une carte porte déjà ce nom.").into());
            } else {
                self.file.new_map = None;
                self.file.new_map_template = template;
                self.request_new_map(&name, elevations);
            }
        }
    }

    pub(crate) fn file_windows(&mut self, ctx: &egui::Context) {
        self.new_map_window(ctx);
        self.thumbnails_window(ctx);
        self.play_dialog_window(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_names_follow_the_dos_convention() {
        assert!(valid_map_name("arvillag") && valid_map_name("a1_b"));
        assert!(
            !valid_map_name("")
                && !valid_map_name("toolongname")
                && !valid_map_name("Maj")
                && !valid_map_name("a b")
                && !valid_map_name("a.b")
        );
    }
}
