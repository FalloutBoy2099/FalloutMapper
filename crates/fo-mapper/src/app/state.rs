use super::{Game, MapperApp, Mode};
use crate::loader::spawn_load;
use eframe::egui;
use fo_core::geom;
use fo_core::map::MapObject;
use fo_core::{ArtLibrary, GameData, PaletteAnim};
use fo_scene::{ObjectRef, Scene};
use std::path::PathBuf;
use std::sync::Arc;

impl MapperApp {
    pub(crate) fn open_game(&mut self, dir: &std::path::Path, ctx: &egui::Context) {
        match GameData::open(dir) {
            Ok(data) => {
                let data = Arc::new(data);
                crate::file_dialog::push_recent(&mut self.recent_games, dir);
                if let Some(profile) = self.profiles.items.get_mut(self.profiles.active) {
                    profile.map_dir = dir.to_path_buf();
                } else {
                    self.profiles.items.push(crate::profiles::GameProfile {
                        name: dir
                            .file_name()
                            .map_or_else(|| "Fallout".into(), |n| n.to_string_lossy().into_owned()),
                        map_dir: dir.to_path_buf(),
                        test_dir: PathBuf::new(),
                    });
                    self.profiles.active = self.profiles.items.len() - 1;
                }
                let maps = data.list_maps();
                self.status = format!(
                    "{} : {} {}",
                    dir.display(),
                    maps.len(),
                    crate::i18n::t("cartes")
                );
                let art = Arc::new(ArtLibrary::new(data.clone()));
                self.scripts.set_game(data.clone());
                self.audio.invalidate_lists();
                self.audio.manual_track = None;
                self.audio.stop_music();
                self.audio.stop_sfx();
                self.game = Some(Game { data, art, maps });
                self.anim = PaletteAnim {
                    speed_factor: self
                        .game
                        .as_ref()
                        .map_or(1.0, |g| g.data.config.cycle_speed_factor),
                };
                self.anim_on = self
                    .game
                    .as_ref()
                    .is_none_or(|g| g.data.config.color_cycling);
                self.anim_keys.clear();
                self.current = None;
                self.docs.clear();
                self.active_tab = 0;
                self.split = None;
                self.textures.clear();
                self.frame_info.clear();
                self.pid_examples = None;
                self.procgen.cave.source_map = None;
                self.procgen.cave_report = None;
                self.effects = crate::effects::EffectsCache::default();
                if let Some(name) = self.pending_map.take()
                    && self
                        .game
                        .as_ref()
                        .is_some_and(|g| g.maps.iter().any(|m| m.file == name))
                {
                    self.load_map(&name, ctx);
                }
            }
            Err(e) => {
                self.status = format!(
                    "{} {} : {e}",
                    crate::i18n::t("Impossible d'ouvrir"),
                    dir.display()
                )
            }
        }
    }

    pub(crate) fn load_map(&mut self, file: &str, ctx: &egui::Context) {
        if self.game.is_none() {
            return;
        }
        // Déjà ouverte : on affiche son onglet ; sinon elle s'ouvre dans un nouvel onglet (sauf s'il n'y a pas de carte).
        if let Some(i) = (0..self.docs.len()).find(|&i| self.tab_file(i) == Some(file)) {
            self.switch_tab(i);
            return;
        }
        if self.current.is_some() {
            self.open_new_tab();
        }
        let Some(g) = &self.game else { return };
        self.loading = Some(file.to_string());
        self.status = format!("{} {file}…", crate::i18n::t("Chargement de"));
        spawn_load(
            g.data.clone(),
            g.art.clone(),
            file.to_string(),
            self.tx.clone(),
            ctx.clone(),
        );
    }

    pub(super) fn poll_loader(&mut self) {
        while let Ok(result) = self.rx.try_recv() {
            match result {
                Ok(loaded) => {
                    self.status = format!(
                        "{} {} {} ms",
                        loaded.file,
                        crate::i18n::t("chargée en"),
                        loaded.millis
                    );
                    self.elevation = (0..3).find(|&e| loaded.scenes[e].is_some()).unwrap_or(0);
                    self.selection.clear();
                    self.start_view = true;
                    self.loading = None;
                    self.ensure_tab();
                    self.reset_edit_for_new_map();
                    if let Some(g) = &self.game {
                        self.scripts.set_map(&g.data, &loaded.map);
                    }
                    let restored = self
                        .recovery
                        .restoring
                        .take_if(|f| *f == loaded.file)
                        .is_some();
                    self.current = Some(loaded);
                    if restored {
                        // Copie de récupération : la carte diffère du fichier du jeu tant qu'elle n'est pas enregistrée.
                        self.edit.dirty = true;
                        self.status = crate::i18n::t("Carte restaurée depuis la copie de récupération : enregistrez-la pour la garder.").into();
                    }
                }
                Err((file, e)) => {
                    self.loading = None;
                    self.status = format!("{} {file} : {e}", crate::i18n::t("Erreur sur"));
                    if self.current.is_none() && self.docs.len() > 1 {
                        self.drop_active_tab();
                    }
                }
            }
        }
    }

    pub(crate) fn scene(&self) -> Option<&Arc<Scene>> {
        self.current.as_ref()?.scenes[self.elevation].as_ref()
    }

    pub(crate) fn object(&self, r: ObjectRef) -> Option<&MapObject> {
        self.current
            .as_ref()?
            .map
            .objects
            .get(r.elevation as usize)?
            .get(r.index as usize)
    }

    /// Retient la taille et la position de la fenêtre (hors réduite ou agrandie) pour la prochaine ouverture.
    pub(super) fn track_window(&mut self, ctx: &egui::Context) {
        let (inner, outer, minimized, maximized) = ctx.input(|i| {
            let v = i.viewport();
            (
                v.inner_rect,
                v.outer_rect,
                v.minimized.unwrap_or(false),
                v.maximized.unwrap_or(false),
            )
        });
        if minimized || maximized {
            return;
        }
        if let Some(r) = inner {
            self.window.size = Some([r.width().round(), r.height().round()]);
        }
        if let Some(r) = outer {
            self.window.pos = Some([r.min.x.round(), r.min.y.round()]);
        }
    }

    /// Échap ferme la fenêtre ouverte la plus récente (et ne désélectionne pas).
    pub(super) fn escape_closes_window(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            return;
        }
        let closed = if self.confirm.is_some() {
            self.confirm = None;
            true
        } else if self.file.new_map.is_some() {
            self.file.new_map = None;
            true
        } else if self.file.play_dialog {
            self.file.play_dialog = false;
            true
        } else if self.log.open {
            self.log.open = false;
            true
        } else if self.prefs_open {
            self.prefs_open = false;
            true
        } else if self.file.thumbs.open {
            self.toggle_thumbnails(ctx);
            true
        } else if self.world.maps_txt.is_some() {
            self.world.maps_txt = None;
            true
        } else {
            false
        };
        if closed {
            ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        }
    }

    /// Texte de la zone d'information du bas : aide de l'élément survolé, sinon objet sous le curseur ou aide de l'outil.
    pub(super) fn info_text(&self) -> String {
        if !self.hint.is_empty() {
            return self.hint.clone();
        }
        if self.mode == Mode::Map && self.edit.enabled && self.hover_hex.is_none() {
            return crate::i18n::t(self.edit.tool.help()).to_string();
        }
        if let Some(h) = self.hover_hex {
            let (c, r) = geom::hex_col_row(h);
            let mut text = format!("{} {h} ({c}, {r})", crate::i18n::t("Hexagone"));
            if let Some(cur) = &self.current {
                let n = cur
                    .map
                    .objects
                    .get(self.elevation)
                    .map_or(0, |v| v.iter().filter(|o| o.tile() == h as i32).count());
                if n > 0 {
                    text += &format!(" — {n} {}", crate::i18n::t("objet(s)"));
                }
            }
            if self.edit.enabled {
                text += &format!(" — {}", crate::i18n::t(self.edit.tool.help()));
            }
            return text;
        }
        crate::i18n::t("Survolez un bouton pour afficher son aide.").to_string()
    }
}
