use super::*;
use eframe::egui::{self, Color32};
use fo_core::geom;

impl eframe::App for MapperApp {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        #[cfg(feature = "dev-tools")]
        {
            crate::selftest::drive(self, ctx, raw_input);
            crate::shot::drive(self, ctx, raw_input);
        }
        #[cfg(not(feature = "dev-tools"))]
        let _ = (ctx, raw_input);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.ctx_handle.get_or_insert_with(|| ctx.clone());
        if (ctx.zoom_factor() - self.prefs.ui_scale).abs() > 0.001 {
            ctx.set_zoom_factor(self.prefs.ui_scale);
        }
        crate::i18n::set_lang(self.prefs.lang);
        if ctx.options(|o| o.theme_preference) != self.prefs.theme.preference() {
            ctx.set_theme(self.prefs.theme.preference());
        }
        self.hint = std::mem::take(&mut self.hint_next);
        self.prefs_window(&ctx);
        self.profiles_window(&ctx);
        self.toolbar_window(&ctx);
        self.palette_window(&ctx);
        self.poll_loader();
        self.sync_ambient_audio(&ctx);
        self.poll_fusion_link();
        self.poll_tile_analysis(&ctx);
        self.escape_closes_window(&ctx);
        self.handle_shortcuts(&ctx);
        if ctx.input(|i| i.viewport().close_requested())
            && self.first_dirty_tab().is_some()
            && self.confirm.is_none()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.quit_requested();
        }
        self.confirm_dialog(&ctx);
        self.history_window(&ctx);
        self.legend_window(&ctx);
        self.log_window(&ctx);
        self.dialog_window(&ctx);
        self.recovery_tick(&ctx);
        self.recovery_window(&ctx);
        self.export_window(&ctx);
        self.frm_import_window(&ctx);
        self.proto_editor_window(&ctx);
        self.library_window(&ctx);
        self.generator_window(&ctx);
        self.find_window(&ctx);
        self.check_window(&ctx);
        self.diff_window(&ctx);
        self.msg_window(&ctx);
        self.track_window(&ctx);
        self.file_windows(&ctx);
        self.world_windows(&ctx);
        self.links_window(&ctx);
        self.audio_window(&ctx);
        let title = match &self.current {
            Some(c) => format!(
                "FalloutMapper — {}{}",
                c.file,
                if self.edit.dirty { " *" } else { "" }
            ),
            None => "FalloutMapper".to_string(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }

        egui::Panel::top("menu").show(ui, |ui| self.menu_bar(ui, &ctx));
        egui::Panel::bottom("status").show(ui, |ui| {
            let info = self.info_text();
            ui.add_space(2.0);
            // Une seule ligne, hauteur fixe : la zone de la carte ne doit pas bouger quand le texte change.
            ui.add_sized(
                [ui.available_width(), 22.0],
                egui::Label::new(egui::RichText::new(info).color(ui.visuals().text_color()))
                    .truncate(),
            );
            ui.separator();
            ui.horizontal(|ui| {
                if self.edit.dirty {
                    ui.colored_label(
                        Color32::from_rgb(255, 190, 80),
                        crate::i18n::t("● modifiée"),
                    );
                }
                ui.label(&self.status);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(h) = self.hover_hex {
                        let (c, r) = geom::hex_col_row(h);
                        ui.label(format!("{} {h} ({c}, {r})", crate::i18n::t("hex")));
                    }
                    ui.label(format!(
                        "{} {:.0} %",
                        crate::i18n::t("zoom"),
                        self.camera.zoom * 100.0
                    ));
                });
            });
        });
        if let (Some(file), Some(g)) = (self.open_script_request.take(), &self.game) {
            self.scripts.open_file(&g.data, &file);
            self.mode = Mode::Scripts;
        }
        self.tab_bar(ui);
        match self.mode {
            Mode::Map => {
                let request = self.render_dock_panels(ui, &ctx);
                egui::CentralPanel::default().show(ui, |ui| self.map_area(ui));
                if let (Some(file), Some(g)) = (request, &self.game) {
                    self.scripts.open_file(&g.data, &file);
                    self.mode = Mode::Scripts;
                }
            }
            Mode::World => self.world_tab(ui),
            Mode::Scripts => {
                if !self.scripts.editing_source() {
                    egui::Panel::right("procedures")
                        .default_size(300.0)
                        .resizable(true)
                        .min_size(140.0)
                        .max_size((ui.available_width() * 0.30).max(140.0))
                        .show(ui, |ui| self.scripts.procedures_ui(ui));
                }
                if let Some(g) = &self.game {
                    egui::Panel::left("script_list")
                        .default_size(320.0)
                        .resizable(true)
                        .min_size(140.0)
                        .max_size((ui.available_width() * 0.40).max(140.0))
                        .show(ui, |ui| self.scripts.list_ui(ui, &g.data));
                }
                egui::CentralPanel::default().show(ui, |ui| self.scripts.code_ui(ui));
            }
        }
    }

    /// La mémoire d'egui (ouverture des sections…) n'est pas conservée : les réglages sont dans la base de registre.
    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn save(&mut self, _storage: &mut dyn eframe::Storage) {
        // Captures et essais automatiques : on n'enregistre ni la position de la fenêtre ni les préférences de l'utilisateur.
        if std::env::var_os("FO_SHOT").is_some()
            || std::env::var_os("FO_SELFTEST").is_some()
            || std::env::var_os("FO_HIDDEN").is_some()
        {
            return;
        }
        self.window.save();
        if let Some(g) = &self.game {
            crate::settings::set_string(KEY_GAME_DIR, g.data.root.display().to_string());
        }
        if let Some(c) = &self.current {
            crate::settings::set_string(KEY_LAST_MAP, c.file.clone());
        }
        self.profiles.save(&mut |k, v| crate::settings::set_string(k, v));
        crate::settings::set_string(
            KEY_RECENT_GAMES,
            crate::file_dialog::recent_to_string(&self.recent_games),
        );
        crate::settings::set_string(
            KEY_RECENT_SAVE,
            crate::file_dialog::recent_to_string(&self.recent_save_dirs),
        );
        crate::settings::set_string(KEY_LAYERS, self.layers.bits().to_string());
        crate::settings::set_string(
            KEY_TOOLBAR,
            crate::toolbar::tools_to_string(&self.toolbar_tools),
        );
        crate::settings::set_string(KEY_DOCK, self.dock.to_json());
        crate::settings::set_string(KEY_AUDIO, self.audio.prefs.to_json());
        crate::settings::set_string(KEY_MAPLIST, self.map_list.to_bits().to_string());
        let bits = [
            self.show_scripted,
            self.show_left,
            self.show_right,
            self.show_markers,
            self.show_grid,
            self.show_edges,
            self.show_lights,
            self.minimap.on,
            self.walk.on,
        ];
        crate::settings::set_string(
            KEY_VIEW,
            bits.iter()
                .enumerate()
                .fold(0u16, |acc, (i, &b)| acc | (u16::from(b) << i))
                .to_string(),
        );
        self.prefs.save(&mut |k, v| crate::settings::set_string(k, v));
    }
}
