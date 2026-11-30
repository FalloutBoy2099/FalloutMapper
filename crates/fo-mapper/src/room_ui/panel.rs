use super::*;

impl MapperApp {
    pub(crate) fn room_panel(&mut self, ui: &mut egui::Ui) {
        if self.edit.room.edit_shell.is_some() {
            ui.label(t(
                "Modification du bâtiment : le mobilier et ses propriétés seront conservés.",
            ));
            ui.weak(t(
                "Le contour et les cloisons sont reconstruits selon les réglages ci-dessous.",
            ));
            if ui.button(t("Appliquer au bâtiment")).clicked() {
                self.rebuild_selected_building();
            }
            if ui
                .button(t("Choisir la position de la porte sur la carte"))
                .clicked()
            {
                self.edit.room.picking_door = true;
            }
            if self.edit.room.picking_door {
                ui.label(t("Cliquez sur le nouvel emplacement de la porte."));
            }
            if ui
                .button(t("Terminer la modification du bâtiment"))
                .clicked()
            {
                self.edit.room.edit_shell = None;
                self.edit.room.door_target = None;
            }
            ui.separator();
        }
        ui.label(t("Cliquez sur la carte : le coin du haut de la pièce se pose sur l'hexagone, les murs du fond partent vers la gauche et vers la droite."));
        if self.analysis.running() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(&self.status);
            });
            return;
        }
        if self.analysis.result.is_none() {
            ui.label(t(
                "Les styles de murs viennent de l'analyse de toutes les cartes.",
            ));
            if ui.button(t("Analyser toutes les cartes")).clicked() {
                let ctx = ui.ctx().clone();
                self.start_tile_analysis(&ctx);
            }
            return;
        }
        self.refresh_room_models();
        self.construction_style_ui(ui);
        if self.room_model().is_none() {
            ui.colored_label(Color32::LIGHT_RED, t("Aucun style de mur utilisable."));
            return;
        }
        ui.horizontal(|ui| {
            ui.label(t("Mur de gauche"));
            ui.add(crate::stepper::Stepper::new(&mut self.edit.room.cols).range(2..=60));
        });
        ui.horizontal(|ui| {
            ui.label(t("Mur de droite"));
            ui.add(crate::stepper::Stepper::new(&mut self.edit.room.rows).range(2..=60));
        });
        let hint = t(
            "Plusieurs pièces qui se partagent leurs cloisons, reliées par des portes ; l'entrée est sur la façade.",
        );
        ui.horizontal(|ui| {
            ui.label(t("Pièces en largeur"));
            ui.add(crate::stepper::Stepper::new(&mut self.edit.room.nx).range(1..=8));
        })
        .response
        .on_hover_text(hint);
        ui.horizontal(|ui| {
            ui.label(t("Pièces en profondeur"));
            ui.add(crate::stepper::Stepper::new(&mut self.edit.room.ny).range(1..=8));
        })
        .response
        .on_hover_text(hint);
        ui.add_enabled(
            self.edit.room.nx > 1 || self.edit.room.ny > 1,
            egui::Checkbox::new(&mut self.edit.room.vary, t("Tailles de pièce variées")),
        );
        let can_stack =
            self.elevation < 2 && self.room_model().is_some_and(|m| m.stairs().is_some());
        ui.add_enabled(can_stack, egui::Checkbox::new(&mut self.edit.room.second_floor, t("Ajouter un étage (escaliers)")))
            .on_hover_text(t("Construit le même bâtiment à l'élévation suivante, relié par des escaliers appris des cartes."));
        ui.horizontal(|ui| {
            if ui.button(t("Autre variante")).on_hover_text(t("Tire une nouvelle disposition (bouton « suivant » de la souris) ; « précédent » revient à la précédente.")).clicked() {
                self.edit.room.next_seed();
            }
            if ui.add_enabled(self.edit.room.seed_at > 0, egui::Button::new(t("Précédente"))).clicked() {
                self.edit.room.previous_seed();
            }
        });
        ui.checkbox(&mut self.edit.room.front, t("Murs de devant"));
        let has_light = self.room_model().is_some_and(|m| m.light().is_some());
        ui.add_enabled(
            has_light,
            egui::Checkbox::new(
                &mut self.edit.room.lights,
                t("Éclairage (sources lumineuses)"),
            ),
        );
        let (doors, furniture) = self.room_model().map_or((0, 0), |m| m.decor_counts());
        let windows = self.room_model().map_or(0, |m| m.window_count());
        ui.horizontal(|ui| {
            ui.label(t("Fenêtres"));
            ui.add_enabled(
                windows > 0,
                crate::stepper::Stepper::new(&mut self.edit.room.windows).range(0..=20),
            );
        });
        if windows == 0 {
            ui.weak(t("Aucune fenêtre observée dans ce style."));
        }
        ui.add_enabled(
            doors > 0,
            egui::Checkbox::new(&mut self.edit.room.door, t("Poser une porte")),
        );
        if let Some(model) = self.room_model()
            && !model.kinds().is_empty()
        {
            let names: Vec<String> = model
                .kinds()
                .iter()
                .map(|k| self.kind_label(&model, k))
                .collect();
            let current = self.edit.room.kind.filter(|k| *k < names.len());
            self.edit.room.kind = current;
            ui.horizontal(|ui| {
                ui.label(t("Type de pièce"));
                egui::ComboBox::from_id_salt("room_kind")
                    .width((ui.available_width() - 4.0).max(120.0))
                    .selected_text(
                        current.map_or_else(
                            || t("Mobilier assorti").to_string(),
                            |k| names[k].clone(),
                        ),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.edit.room.kind, None, t("Mobilier assorti"));
                        for (i, n) in names.iter().enumerate() {
                            ui.selectable_value(&mut self.edit.room.kind, Some(i), n);
                        }
                    });
            });
        }
        ui.horizontal(|ui| {
            ui.label(t("Mobilier"));
            ui.add_enabled(
                furniture > 0,
                crate::stepper::Stepper::new(&mut self.edit.room.furniture).range(0..=40),
            );
        });
        if furniture == 0 {
            ui.weak(t("Aucun mobilier observé près des murs de ce style."));
        }
        ui.checkbox(&mut self.edit.room.floor, t("Poser un sol"));
        if self.edit.room.floor {
            ui.checkbox(&mut self.edit.room.auto_floor, t("Sol assorti aux murs"));
            self.room_floor_ids();
            if self.edit.room.auto_floor && self.edit.room.family.is_empty() {
                ui.weak(t(
                    "Aucun sol associé à ces murs : choisissez une famille de sol.",
                ));
            }
            let names = self.floor_names();
            let fams = families(&names);
            if !self.edit.room.auto_floor && !fams.contains_key(&self.edit.room.family) {
                let from_brush = names
                    .get(self.edit.brush_tile as usize)
                    .map(|n| family_of(n))
                    .filter(|f| fams.contains_key(f));
                self.edit.room.family = from_brush
                    .or_else(|| fams.keys().next().cloned())
                    .unwrap_or_default();
            }
            ui.horizontal(|ui| {
                ui.label(t("Famille de sol"));
                egui::ComboBox::from_id_salt("room_family")
                    .selected_text(self.edit.room.family.clone())
                    .show_ui(ui, |ui| {
                        for f in fams.keys() {
                            if ui
                                .selectable_value(&mut self.edit.room.family, f.clone(), f)
                                .clicked()
                            {
                                self.edit.room.auto_floor = false;
                            }
                        }
                    });
                if ui.small_button(t("Celle du pinceau")).clicked()
                    && let Some(f) = names
                        .get(self.edit.brush_tile as usize)
                        .map(|n| family_of(n))
                    && fams.contains_key(&f)
                {
                    self.edit.room.family = f;
                    self.edit.room.auto_floor = false;
                }
            });
        }
        ui.checkbox(&mut self.edit.room.roof, t("Poser un toit"));
        if self.edit.room.roof {
            self.roof_family_ui(ui);
        }
        if self.edit.room.last.is_some() {
            ui.separator();
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.edit.room.pattern_name)
                        .hint_text(t("nom du motif"))
                        .desired_width(f32::INFINITY),
                );
            });
            if ui
                .button(t("Garder la dernière construction comme motif"))
                .clicked()
            {
                self.keep_last_build_as_pattern();
            }
        }
    }

    /// Range la dernière construction dans la bibliothèque de motifs (outil « Tampon »), au même format que celui de Gecko.
    pub(super) fn keep_last_build_as_pattern(&mut self) {
        let Some(last) = self.edit.room.last.clone() else {
            return;
        };
        let variant = PatternVariant::capture(
            "défaut",
            last.anchor,
            &last.objects,
            &last.floor,
            &last.roof,
        );
        let name = match self.edit.room.pattern_name.trim() {
            "" => format!("{} {}", t("bâtiment"), self.edit.stamp.patterns.len() + 1),
            n => n.to_string(),
        };
        let mut pattern = Pattern::new(name.clone(), variant);
        pattern.tags = vec![t("bâtiment").to_string()];
        match self.add_pattern(pattern) {
            Ok(path) => self.status = format!("{} : {}", t("Motif enregistré"), path),
            Err(e) => self.status = format!("{} : {e}", t("Échec de l'enregistrement du motif")),
        }
    }

    /// Choix de la famille de tuiles d'un toit (liste déroulante, défaut : la famille du toit le plus courant).
    fn roof_family_ui(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(&mut self.edit.room.auto_roof, t("Toit assorti aux murs"));
        self.room_roof_ids();
        let names = self.floor_names();
        let fams = families(&names);
        if !self.edit.room.auto_roof && !fams.contains_key(&self.edit.room.roof_family) {
            let common = self
                .analysis
                .stats(TileLayer::Roof)
                .and_then(|s| s.pick(None, None, 0))
                .and_then(|id| names.get(id as usize))
                .map(|n| family_of(n))
                .filter(|f| fams.contains_key(f));
            self.edit.room.roof_family = common
                .or_else(|| fams.keys().next().cloned())
                .unwrap_or_default();
        }
        ui.horizontal(|ui| {
            ui.label(t("Famille de toit"));
            egui::ComboBox::from_id_salt("room_roof_family")
                .selected_text(self.edit.room.roof_family.clone())
                .show_ui(ui, |ui| {
                    for f in fams.keys() {
                        if ui
                            .selectable_value(&mut self.edit.room.roof_family, f.clone(), f)
                            .clicked()
                        {
                            self.edit.room.auto_roof = false;
                        }
                    }
                });
        });
    }
}
