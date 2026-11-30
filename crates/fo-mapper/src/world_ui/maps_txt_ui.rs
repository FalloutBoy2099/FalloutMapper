use super::*;

impl MapperApp {
    // ---------------------------------------------------------------- maps.txt

    pub(crate) fn open_maps_txt(&mut self) {
        let Some(g) = &self.game else { return };
        match g.data.read_data_text(MAPS_TXT) {
            Some(text) => {
                self.world.maps_txt = Some(MapsTxtDialog {
                    doc: IniDoc::parse(&text),
                    selected: None,
                    dirty: false,
                })
            }
            None => self.status = crate::i18n::t("data/maps.txt introuvable.").into(),
        }
    }

    pub(crate) fn maps_txt_window(&mut self, ctx: &egui::Context) {
        let Some(dlg) = &mut self.world.maps_txt else {
            return;
        };
        let current_file = self.current.as_ref().map(|c| c.file.clone());
        let current_name = self.current.as_ref().map(|c| c.map.header.name());
        let mut open = true;
        let mut save = false;
        egui::Window::new(crate::i18n::t("Cartes du jeu (maps.txt)")).open(&mut open).order(egui::Order::Middle).default_size([820.0, 560.0]).show(ctx, |ui| {
            let problems = maps_txt::validate(&dlg.doc);
            ui.horizontal(|ui| {
                if ui.button(crate::i18n::t("Ajouter une entrée")).clicked() {
                    let (file, name) = current_file.clone().map_or(("newmap".to_string(), "Nouvelle carte".to_string()), |f| (f, current_name.clone().unwrap_or_default().trim_end_matches(".MAP").to_string()));
                    let n = maps_txt::add_entry(&mut dlg.doc, &file, &name);
                    dlg.selected = dlg.doc.sections.iter().position(|s| maps_txt::section_number(s) == Some(n));
                    dlg.dirty = true;
                }
                if ui.button(crate::i18n::t("Supprimer la dernière")).clicked() && maps_txt::remove_last(&mut dlg.doc).is_some() {
                    dlg.selected = None;
                    dlg.dirty = true;
                }
                if ui.add_enabled(dlg.dirty && problems.is_empty(), egui::Button::new(crate::i18n::t("Enregistrer"))).clicked() {
                    save = true;
                }
                if dlg.dirty {
                    ui.colored_label(Color32::from_rgb(255, 190, 80), crate::i18n::t("● modifié"));
                }
            });
            for p in &problems {
                ui.colored_label(Color32::LIGHT_RED, problem_text(p));
            }
            ui.separator();
            ui.horizontal_top(|ui| {
                egui::ScrollArea::vertical().id_salt("maps_txt_list").max_width(300.0).auto_shrink([false, false]).show(ui, |ui| {
                    // Une colonne : le conteneur est horizontal, les entrées doivent donc s'empiler dans un sous-conteneur vertical.
                    ui.vertical(|ui| {
                        ui.set_width(280.0);
                        for (i, s) in dlg.doc.sections.iter().enumerate() {
                            let Some(n) = maps_txt::section_number(s) else { continue };
                            let label = format!("{n:03}  {}  —  {}", s.get("map_name").unwrap_or_default(), s.get("lookup_name").unwrap_or_default());
                            if ui.add(egui::Button::selectable(dlg.selected == Some(i), label).truncate()).clicked() {
                                dlg.selected = Some(i);
                            }
                        }
                    });
                });
                ui.separator();
                ui.vertical(|ui| {
                    let Some(i) = dlg.selected.filter(|&i| i < dlg.doc.sections.len()) else {
                        ui.label(crate::i18n::t("Sélectionnez une carte."));
                        return;
                    };
                    let section = &mut dlg.doc.sections[i];
                    ui.heading(section.name.clone());
                    egui::Grid::new("maps_txt_fields").num_columns(2).show(ui, |ui| {
                        for key in MAP_KEYS {
                            let mut value = section.get(key).unwrap_or_default();
                            ui.label(key);
                            if ui.add(egui::TextEdit::singleline(&mut value).desired_width(360.0)).changed() {
                                section.set(key, &value);
                                dlg.dirty = true;
                            }
                            ui.end_row();
                        }
                    });
                    ui.label(crate::i18n::t("Les autres lignes (points de départ aléatoires, commentaires…) sont conservées telles quelles."));
                });
            });
        });
        if save {
            self.save_maps_txt();
        }
        if !open {
            self.world.maps_txt = None;
        }
    }

    /// Pour les essais : ajoute une entrée dans la fenêtre maps.txt ouverte.
    #[cfg(feature = "dev-tools")]
    pub(crate) fn maps_txt_add_for_test(&mut self, file: &str, name: &str) {
        if let Some(d) = &mut self.world.maps_txt {
            maps_txt::add_entry(&mut d.doc, file, name);
            d.dirty = true;
        }
    }

    /// Nombre de zones et présence du fond de la carte du monde ouverte.
    #[cfg(feature = "dev-tools")]
    pub(crate) fn world_summary(&self) -> (usize, bool) {
        self.world
            .world
            .as_ref()
            .map_or((0, false), |w| (w.areas.len(), w.background.is_some()))
    }

    pub(crate) fn save_maps_txt(&mut self) {
        let (Some(g), Some(dlg)) = (&mut self.game, &mut self.world.maps_txt) else {
            return;
        };
        match g
            .data
            .save_data_file(MAPS_TXT, &to_latin1(&dlg.doc.to_text()))
        {
            Ok(path) => {
                dlg.dirty = false;
                g.maps = g.data.list_maps();
                self.status = format!(
                    "{} : {}",
                    crate::i18n::t("maps.txt enregistré"),
                    path.display()
                );
            }
            Err(e) => {
                self.status = format!(
                    "{} : {e}",
                    crate::i18n::t("Échec de l'enregistrement de maps.txt")
                )
            }
        }
    }
}
