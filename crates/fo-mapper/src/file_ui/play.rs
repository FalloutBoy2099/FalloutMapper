use crate::app::MapperApp;
use eframe::egui::{self, Vec2};
use fo_core::{GameData, launch};

impl MapperApp {
    // ---------------------------------------------------------------- jouer

    /// F5 : enregistre la carte puis lance le moteur, avec cette carte comme départ d'une nouvelle partie.
    pub(crate) fn request_play(&mut self) {
        if self.current.is_none() || self.game.is_none() {
            self.status = crate::i18n::t("Ouvrez d'abord une carte.").into();
            return;
        }
        if self.game.as_ref().is_some_and(|g| g.data.is_fallout1()) {
            self.status =
                crate::i18n::t("Lancer le jeu n'est pas disponible pour Fallout 1.").into();
            return;
        }
        if self.file.play_confirmed {
            self.play_now();
        } else {
            self.file.play_dialog = true;
        }
    }

    fn save_and_sync_test_map(&mut self) -> Result<(std::path::PathBuf, String), String> {
        if !self.save_current() {
            return Err(crate::i18n::t("Échec de l'enregistrement").into());
        }
        let (source_root, file, map) = match (&self.game, &self.current) {
            (Some(g), Some(cur)) => (g.data.root.clone(), cur.file.clone(), cur.map.clone()),
            _ => return Err(crate::i18n::t("Ouvrez d'abord une carte.").into()),
        };
        let test_root = self
            .profiles
            .active()
            .map(|p| p.test_root().to_path_buf())
            .unwrap_or_else(|| source_root.clone());
        let same_root = test_root
            .canonicalize()
            .ok()
            .zip(source_root.canonicalize().ok())
            .is_some_and(|(test, source)| test == source);
        if !same_root {
            let result = (|| -> fo_core::Result<()> {
                let test = GameData::open(&test_root)?;
                let bytes = fo_core::write_map(&map)?;
                test.save_map(&file, &bytes)?;
                crate::exit_ui::save_edge_beside(&test, &file, map.edge.as_ref())
                    .map_or(Ok(()), |e| Err(fo_core::Error::format(e)))?;
                Ok(())
            })();
            result.map_err(|e| {
                format!(
                    "{} : {e}",
                    crate::i18n::t("Échec de copie vers le dossier de test")
                )
            })?;
        }
        Ok((test_root, file))
    }

    fn play_now(&mut self) {
        let (test_root, file) = match self.save_and_sync_test_map() {
            Ok(target) => target,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        self.status = match launch::launch_on_map(&test_root, &file) {
            Ok(msg) => msg,
            Err(e) => format!("{} : {e}", crate::i18n::t("Lancement impossible")),
        };
    }

    pub(crate) fn request_fusion_reload(&mut self) {
        let (root, file) = match self.save_and_sync_test_map() {
            Ok(target) => target,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        let Some((port, token)) = fo_core::game_link::link_settings(&root) else {
            self.status = crate::i18n::t("Canal Fusion désactivé : configurez [debug] control_port dans fallout2.cfg du dossier de test.").into();
            return;
        };
        let tx = self.fusion_tx.clone();
        let ctx = self.ctx_handle.clone();
        self.fusion_pending = true;
        self.status = crate::i18n::t("Connexion à Fallout Fusion…").into();
        std::thread::spawn(move || {
            let result = (|| -> fo_core::Result<String> {
                let mut link = fo_core::game_link::GameLink::connect(port, token.as_deref())?;
                link.ping()?;
                link.load_map(&file, None, true)
            })()
            .map_err(|e| e.to_string());
            let _ = tx.send(result);
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    pub(crate) fn poll_fusion_link(&mut self) {
        if let Ok(result) = self.fusion_rx.try_recv() {
            self.fusion_pending = false;
            self.status = match result {
                Ok(state) => format!(
                    "{} : {state}",
                    crate::i18n::t("Carte rechargée dans Fallout Fusion")
                ),
                Err(e) => format!(
                    "{} : {e}",
                    crate::i18n::t("Connexion à Fallout Fusion impossible")
                ),
            };
        }
    }

    pub(crate) fn play_dialog_window(&mut self, ctx: &egui::Context) {
        if !self.file.play_dialog {
            return;
        }
        let mut go = false;
        let mut cancel = false;
        let executable = self
            .profiles
            .active()
            .map(|p| p.test_root())
            .or_else(|| self.game.as_ref().map(|g| g.data.root.as_path()))
            .and_then(launch::find_game_executable);
        egui::Window::new(crate::i18n::t("Jouer cette carte")).order(egui::Order::Middle).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
            if let Some(exe) = &executable {
                ui.label(exe.display().to_string());
            }
            ui.label(crate::i18n::t("La carte sera enregistrée, puis le jeu sera lancé."));
            if self.profiles.active().is_some_and(|p| p.test_dir != p.map_dir && !p.test_dir.as_os_str().is_empty()) {
                ui.label("La carte enregistrée sera copiée dans le dossier de test avant le lancement.");
            }
            ui.label(crate::i18n::t("La configuration de départ du jeu sera sauvegardée avant modification et pourra être restaurée depuis le menu Fichier."));
            ui.label(crate::i18n::t("Choisissez Nouvelle partie dans le jeu pour charger cette carte."));
            use crate::ui_kit::FooterButton as B;
            match crate::ui_kit::footer(ui, &[B::normal(crate::i18n::t("Annuler")), B::primary(crate::i18n::t("Enregistrer et lancer"))]) {
                Some(0) => cancel = true,
                Some(1) => go = true,
                _ => {}
            }
        });
        if go {
            self.file.play_dialog = false;
            self.file.play_confirmed = true;
            self.play_now();
        } else if cancel {
            self.file.play_dialog = false;
        }
    }

    pub(crate) fn restore_ddraw(&mut self) {
        let Some(g) = &self.game else { return };
        self.status = match launch::restore_launch_config(&g.data.root) {
            Ok(true) => crate::i18n::t("Configuration de lancement restaurée.").into(),
            Ok(false) => {
                crate::i18n::t("Aucune copie de secours de la configuration de lancement.").into()
            }
            Err(e) => format!("{} : {e}", crate::i18n::t("Échec")),
        };
    }

}
