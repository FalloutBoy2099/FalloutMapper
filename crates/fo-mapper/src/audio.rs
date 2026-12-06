//! Musiques d'ambiance et bruitages `.acm` avec réglage de volume indépendant par catégorie.

use crate::app::MapperApp;
use crate::i18n::t;
use eframe::egui;
use fo_core::acm::AcmAudio;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};

/// Préférences audio persistées (activation et volume 0.0..=1.0 par catégorie).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct AudioPrefs {
    pub music_enabled: bool,
    pub music_volume: f32,
    pub sfx_enabled: bool,
    pub sfx_volume: f32,
}

impl Default for AudioPrefs {
    fn default() -> Self {
        Self {
            music_enabled: false,
            music_volume: 0.70,
            sfx_enabled: true,
            sfx_volume: 0.80,
        }
    }
}

impl AudioPrefs {
    pub(crate) fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub(crate) fn from_json(s: &str) -> Self {
        let mut p: Self = serde_json::from_str(s).unwrap_or_default();
        p.music_volume = p.music_volume.clamp(0.0, 1.0);
        p.sfx_volume = p.sfx_volume.clamp(0.0, 1.0);
        p
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum AudioTab {
    #[default]
    Music,
    Sfx,
}

pub(crate) struct AmbientAudio {
    pub open: bool,
    pub prefs: AudioPrefs,
    pub track: Option<String>,
    /// Piste musicale choisie manuellement dans la fenêtre Audio (prioritaire sur la carte tant qu'elle est active).
    pub manual_track: Option<String>,
    music_pcm: Option<AcmAudio>,
    applied_music_vol: f32,
    loading_track: Option<String>,
    decode_rx: Option<Receiver<(String, Result<AcmAudio, String>)>>,
    music_child: Option<Child>,
    music_wav: Option<PathBuf>,
    sfx_loading: Option<String>,
    sfx_decode_rx: Option<Receiver<(String, Result<AcmAudio, String>)>>,
    sfx_child: Option<Child>,
    sfx_wav: Option<PathBuf>,
    last_sfx: Option<String>,
    tab: AudioTab,
    filter: String,
    music_list: Option<Vec<String>>,
    sfx_list: Option<Vec<String>>,
}

impl Default for AmbientAudio {
    fn default() -> Self {
        Self {
            open: false,
            prefs: AudioPrefs::default(),
            track: None,
            manual_track: None,
            music_pcm: None,
            applied_music_vol: -1.0,
            loading_track: None,
            decode_rx: None,
            music_child: None,
            music_wav: None,
            sfx_loading: None,
            sfx_decode_rx: None,
            sfx_child: None,
            sfx_wav: None,
            last_sfx: None,
            tab: AudioTab::Music,
            filter: String::new(),
            music_list: None,
            sfx_list: None,
        }
    }
}

impl Drop for AmbientAudio {
    fn drop(&mut self) {
        self.stop_music();
        self.stop_sfx();
    }
}

impl AmbientAudio {
    pub(crate) fn invalidate_lists(&mut self) {
        self.music_list = None;
        self.sfx_list = None;
    }

    pub(crate) fn stop_music(&mut self) {
        if let Some(mut c) = self.music_child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Some(p) = self.music_wav.take() {
            let _ = std::fs::remove_file(p);
        }
        self.track = None;
        self.music_pcm = None;
        self.loading_track = None;
        self.decode_rx = None;
        self.applied_music_vol = -1.0;
    }

    pub(crate) fn stop_sfx(&mut self) {
        if let Some(mut c) = self.sfx_child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Some(p) = self.sfx_wav.take() {
            let _ = std::fs::remove_file(p);
        }
        self.sfx_loading = None;
        self.sfx_decode_rx = None;
    }

    /// Supprime le fichier WAV temporaire dès que la lecture du bruitage est terminée.
    pub(crate) fn reap_finished_sfx(&mut self) {
        if let Some(child) = &mut self.sfx_child
            && matches!(child.try_wait(), Ok(Some(_)) | Err(_))
        {
            self.sfx_child = None;
            if let Some(p) = self.sfx_wav.take() {
                let _ = std::fs::remove_file(p);
            }
        }
    }

    fn restart_music_with_volume(&mut self) -> Result<(), String> {
        let Some(pcm) = self.music_pcm.as_ref() else {
            return Ok(());
        };
        if let Some(mut c) = self.music_child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Some(p) = self.music_wav.take() {
            let _ = std::fs::remove_file(p);
        }
        let vol = self.prefs.music_volume.clamp(0.0, 1.0);
        if vol <= 0.001 {
            self.applied_music_vol = vol;
            return Ok(());
        }
        let wav = pcm.to_wav_bytes_scaled(vol);
        let path = temp_wav_path("bgm");
        std::fs::write(&path, &wav).map_err(|e| e.to_string())?;
        let child = spawn_wav_player(&path, true)?;
        self.music_child = Some(child);
        self.music_wav = Some(path);
        self.applied_music_vol = vol;
        Ok(())
    }

    pub(crate) fn play_music_pcm(&mut self, track_name: String, pcm: AcmAudio) -> Result<(), String> {
        self.stop_music();
        self.track = Some(track_name);
        self.music_pcm = Some(pcm);
        self.restart_music_with_volume()
    }

    pub(crate) fn play_sfx_pcm(&mut self, name: String, pcm: &AcmAudio) -> Result<(), String> {
        self.stop_sfx();
        let vol = self.prefs.sfx_volume.clamp(0.0, 1.0);
        if vol <= 0.001 {
            self.last_sfx = Some(name);
            return Ok(());
        }
        let wav = pcm.to_wav_bytes_scaled(vol);
        let path = temp_wav_path("sfx");
        std::fs::write(&path, &wav).map_err(|e| e.to_string())?;
        let child = spawn_wav_player(&path, false)?;
        self.sfx_child = Some(child);
        self.sfx_wav = Some(path);
        self.last_sfx = Some(name);
        Ok(())
    }
}

fn temp_wav_path(tag: &str) -> PathBuf {
    let id = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "fallout_mapper_{tag}_{}_{id}.wav",
        std::process::id()
    ))
}

fn is_headless_test() -> bool {
    std::env::var_os("FO_SHOT").is_some()
        || std::env::var_os("FO_SELFTEST").is_some()
        || std::env::var_os("FO_HIDDEN").is_some()
}

fn safe_stem(raw: &str) -> Option<&str> {
    let stem = raw.trim().trim_end_matches(".acm").trim_end_matches(".ACM");
    if stem.is_empty() || stem.contains('/') || stem.contains('\\') || stem.contains("..") {
        None
    } else {
        Some(stem)
    }
}

#[cfg(windows)]
fn spawn_wav_player(wav_path: &Path, looping: bool) -> Result<Child, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let escaped = wav_path.display().to_string().replace('\'', "''");
    let script = if looping {
        format!(
            "$p = New-Object System.Media.SoundPlayer '{escaped}'; $p.PlayLooping(); Start-Sleep -Seconds 86400"
        )
    } else {
        format!("$p = New-Object System.Media.SoundPlayer '{escaped}'; $p.PlaySync()")
    };
    Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            &script,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "macos")]
fn spawn_wav_player(wav_path: &Path, _looping: bool) -> Result<Child, String> {
    Command::new("afplay")
        .arg(wav_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn spawn_wav_player(wav_path: &Path, _looping: bool) -> Result<Child, String> {
    Command::new("aplay")
        .args(["-q"])
        .arg(wav_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .or_else(|_| {
            Command::new("paplay")
                .arg(wav_path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
        })
        .map_err(|e| e.to_string())
}

/// Résout le nom de piste musicale (`music=`) d'une carte dans `data/maps.txt`.
fn map_music_name(game: &fo_core::GameData, map_file: &str) -> Option<String> {
    let text = game.read_data_text("data/maps.txt")?;
    let doc = fo_core::ini_doc::IniDoc::parse(&text);
    let wanted = map_file.trim_end_matches(".map");
    for sec in &doc.sections {
        if let Some(name) = sec.get("map_name")
            && name.trim().eq_ignore_ascii_case(wanted)
        {
            return sec
                .get("music")
                .map(|m| m.trim().to_string())
                .filter(|m| !m.is_empty());
        }
    }
    None
}

fn read_acm_bytes(game: &fo_core::GameData, subdir: &str, stem: &str) -> Option<Vec<u8>> {
    let candidates = [
        format!("sound/{subdir}/{stem}.acm"),
        format!("data/sound/{subdir}/{stem}.acm"),
    ];
    candidates
        .iter()
        .find_map(|p| game.read(p).ok())
        .or_else(|| {
            std::fs::read(game.root.join(format!("data/sound/{subdir}/{stem}.acm"))).ok()
        })
        .or_else(|| std::fs::read(game.root.join(format!("sound/{subdir}/{stem}.acm"))).ok())
}

fn list_acm_files(game: &fo_core::GameData, subdir: &str) -> Vec<String> {
    let mut names: Vec<String> = game
        .vfs()
        .list(&format!("sound/{subdir}"))
        .into_iter()
        .filter(|e| !e.is_dir && e.name.to_ascii_lowercase().ends_with(".acm"))
        .map(|e| e.name)
        .collect();
    for root_rel in [
        format!("data/sound/{subdir}"),
        format!("sound/{subdir}"),
    ] {
        if let Ok(rd) = std::fs::read_dir(game.root.join(root_rel)) {
            for ent in rd.flatten() {
                if let Some(name) = ent.file_name().to_str()
                    && name.to_ascii_lowercase().ends_with(".acm")
                {
                    names.push(name.to_ascii_lowercase());
                }
            }
        }
    }
    names.sort_unstable();
    names.dedup();
    names
}

impl MapperApp {
    /// Synchronise la lecture d'ambiance `.acm` avec la carte ouverte, le choix manuel et le volume.
    /// Le décodage `.acm` s'exécute en arrière-plan (sans bloquer l'interface) et le volume s'applique au relâchement.
    pub(crate) fn sync_ambient_audio(&mut self, ctx: &egui::Context) {
        self.audio.reap_finished_sfx();
        if let Some(rx) = &self.audio.sfx_decode_rx
            && let Ok((stem, result)) = rx.try_recv()
        {
            let still_wanted = self.audio.sfx_loading.as_deref() == Some(stem.as_str())
                && self.audio.prefs.sfx_enabled;
            self.audio.sfx_loading = None;
            self.audio.sfx_decode_rx = None;
            if still_wanted {
                match result {
                    Ok(decoded) => {
                        if let Err(e) = self.audio.play_sfx_pcm(stem.clone(), &decoded) {
                            self.status = format!("Erreur lecture bruitage : {e}");
                        } else {
                            self.status = format!(
                                "Bruitage : {stem}.acm ({:.1} s, vol. {:.0} %)",
                                decoded.info.duration_secs(),
                                self.audio.prefs.sfx_volume * 100.0
                            );
                        }
                    }
                    Err(e) => self.status = e,
                }
            }
        }

        if let Some(rx) = &self.audio.decode_rx
            && let Ok((track, result)) = rx.try_recv()
        {
            let still_wanted = self.audio.loading_track.as_deref() == Some(track.as_str())
                && self.audio.prefs.music_enabled;
            self.audio.loading_track = None;
            self.audio.decode_rx = None;
            if still_wanted {
                match result {
                    Ok(decoded) => {
                        let info = decoded.info;
                        match self.audio.play_music_pcm(track.clone(), decoded) {
                            Ok(()) => {
                                self.status = format!(
                                    "Musique : {track} ({} Hz, {:.0} s, vol. {:.0} %)",
                                    info.sample_rate,
                                    info.duration_secs(),
                                    self.audio.prefs.music_volume * 100.0
                                );
                            }
                            Err(e) => {
                                self.audio.prefs.music_enabled = false;
                                self.status = format!("Erreur lecture musique : {e}");
                            }
                        }
                    }
                    Err(e) => {
                        self.audio.stop_music();
                        self.status = e;
                    }
                }
            }
        }

        if !self.audio.prefs.music_enabled || is_headless_test() {
            if self.audio.track.is_some() || self.audio.loading_track.is_some() {
                self.audio.stop_music();
            }
            return;
        }
        let Some(g) = &self.game else {
            return;
        };
        let wanted = self.audio.manual_track.clone().or_else(|| {
            let cur = self.current.as_ref()?;
            map_music_name(&g.data, &cur.file)
        });
        let Some(music) = wanted else {
            if self.audio.track.is_some() || self.audio.loading_track.is_some() {
                self.audio.stop_music();
            }
            return;
        };
        if self.audio.track.as_deref() == Some(music.as_str()) {
            let dragging = ctx.input(|i| i.pointer.primary_down());
            if !dragging
                && (self.audio.applied_music_vol - self.audio.prefs.music_volume).abs() > 0.01
                && let Err(e) = self.audio.restart_music_with_volume()
            {
                self.status = format!("Erreur volume musique : {e}");
            }
            return;
        }
        if self.audio.loading_track.as_deref() == Some(music.as_str()) {
            return;
        }
        let Some(stem) = safe_stem(&music).map(str::to_string) else {
            self.audio.stop_music();
            return;
        };
        let data = g.data.clone();
        let (tx, rx) = mpsc::channel();
        let track_key = music.clone();
        let repaint_ctx = ctx.clone();
        self.audio.loading_track = Some(music);
        self.audio.decode_rx = Some(rx);
        std::thread::spawn(move || {
            let res = match read_acm_bytes(&data, "music", &stem) {
                Some(bytes) => AcmAudio::decode(&bytes)
                    .map_err(|e| format!("Erreur décodage {stem}.acm : {e}")),
                None => Err(format!("Musique introuvable : {stem}.acm")),
            };
            let _ = tx.send((track_key, res));
            repaint_ctx.request_repaint();
        });
    }

    /// Joue un bruitage `.acm` (depuis `sound/sfx/`) en arrière-plan au volume configuré.
    pub(crate) fn play_sfx(&mut self, ctx: &egui::Context, name: &str) {
        if !self.audio.prefs.sfx_enabled || is_headless_test() {
            return;
        }
        let Some(g) = &self.game else { return };
        let Some(stem) = safe_stem(name).map(str::to_string) else {
            return;
        };
        let data = g.data.clone();
        let (tx, rx) = mpsc::channel();
        let key = stem.clone();
        let repaint_ctx = ctx.clone();
        self.audio.sfx_loading = Some(stem.clone());
        self.audio.sfx_decode_rx = Some(rx);
        std::thread::spawn(move || {
            let res = match read_acm_bytes(&data, "sfx", &stem) {
                Some(bytes) => AcmAudio::decode(&bytes)
                    .map_err(|e| format!("Erreur décodage {stem}.acm : {e}")),
                None => Err(format!("Bruitage introuvable : {stem}.acm")),
            };
            let _ = tx.send((key, res));
            repaint_ctx.request_repaint();
        });
    }

    /// Fenêtre « Audio (musiques & bruitages) » : volumes par catégorie et navigateur des pistes `.acm`.
    pub(crate) fn audio_window(&mut self, ctx: &egui::Context) {
        if !self.audio.open {
            return;
        }
        if let Some(g) = &self.game {
            if self.audio.music_list.is_none() {
                self.audio.music_list = Some(list_acm_files(&g.data, "music"));
            }
            if self.audio.sfx_list.is_none() {
                self.audio.sfx_list = Some(list_acm_files(&g.data, "sfx"));
            }
        }
        let mut open = self.audio.open;
        let mut play_music: Option<String> = None;
        let mut play_sfx: Option<String> = None;
        let mut stop_all = false;
        let mut follow_map = false;

        egui::Window::new(t("Audio (musiques & bruitages)"))
            .open(&mut open)
            .resizable(true)
            .default_width(420.0)
            .default_height(460.0)
            .show(ctx, |ui| {
                egui::Grid::new("audio_mix_grid")
                    .num_columns(2)
                    .spacing([10.0, 6.0])
                    .show(ui, |ui| {
                        ui.checkbox(&mut self.audio.prefs.music_enabled, t("Musique d'ambiance"));
                        ui.add(
                            egui::Slider::new(&mut self.audio.prefs.music_volume, 0.0..=1.0)
                                .custom_formatter(|v, _| format!("{:.0} %", v * 100.0)),
                        );
                        ui.end_row();
                        ui.checkbox(&mut self.audio.prefs.sfx_enabled, t("Bruitages (SFX)"));
                        ui.add(
                            egui::Slider::new(&mut self.audio.prefs.sfx_volume, 0.0..=1.0)
                                .custom_formatter(|v, _| format!("{:.0} %", v * 100.0)),
                        );
                        ui.end_row();
                    });

                ui.horizontal(|ui| {
                    let cur_label = self
                        .audio
                        .track
                        .as_deref()
                        .unwrap_or_else(|| t("aucune piste active"));
                    ui.weak(format!("{} : {cur_label}", t("En cours")));
                    if self.audio.manual_track.is_some()
                        && ui.small_button(t("Suivre la carte")).clicked()
                    {
                        follow_map = true;
                    }
                    if (self.audio.track.is_some() || self.audio.last_sfx.is_some())
                        && ui.small_button(t("Arrêter")).clicked()
                    {
                        stop_all = true;
                    }
                });

                ui.separator();
                ui.horizontal(|ui| {
                    let m_n = self.audio.music_list.as_ref().map_or(0, Vec::len);
                    let s_n = self.audio.sfx_list.as_ref().map_or(0, Vec::len);
                    ui.selectable_value(
                        &mut self.audio.tab,
                        AudioTab::Music,
                        format!("{} ({m_n})", t("Musiques")),
                    );
                    ui.selectable_value(
                        &mut self.audio.tab,
                        AudioTab::Sfx,
                        format!("{} ({s_n})", t("Bruitages")),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.audio.filter)
                            .hint_text(t("Filtrer…"))
                            .desired_width(140.0),
                    );
                });

                let needle = self.audio.filter.trim().to_ascii_lowercase();
                let list = match self.audio.tab {
                    AudioTab::Music => self.audio.music_list.as_deref().unwrap_or(&[]),
                    AudioTab::Sfx => self.audio.sfx_list.as_deref().unwrap_or(&[]),
                };
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let mut shown = 0usize;
                        for file in list {
                            if !needle.is_empty() && !file.to_ascii_lowercase().contains(&needle) {
                                continue;
                            }
                            shown += 1;
                            let is_playing = self.audio.tab == AudioTab::Music
                                && self.audio.track.as_deref().is_some_and(|t| {
                                    t.trim_end_matches(".acm")
                                        .eq_ignore_ascii_case(file.trim_end_matches(".acm"))
                                });
                            if ui
                                .selectable_label(is_playing, format!("▶  {file}"))
                                .clicked()
                            {
                                match self.audio.tab {
                                    AudioTab::Music => play_music = Some(file.clone()),
                                    AudioTab::Sfx => play_sfx = Some(file.clone()),
                                }
                            }
                        }
                        if shown == 0 {
                            ui.weak(t("Aucun fichier .acm trouvé dans cette catégorie."));
                        }
                    });
            });

        self.audio.open = open;
        if follow_map {
            self.audio.manual_track = None;
            self.audio.stop_music();
        }
        if stop_all {
            self.audio.manual_track = None;
            self.audio.prefs.music_enabled = false;
            self.audio.stop_music();
            self.audio.stop_sfx();
        }
        if let Some(track) = play_music {
            self.audio.prefs.music_enabled = true;
            self.audio.manual_track = Some(track);
            self.sync_ambient_audio(ctx);
        }
        if let Some(sfx) = play_sfx {
            self.audio.prefs.sfx_enabled = true;
            self.play_sfx(ctx, &sfx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_prefs_round_trip_and_clamp() {
        let p = AudioPrefs {
            music_enabled: true,
            music_volume: 0.45,
            sfx_enabled: false,
            sfx_volume: 0.9,
        };
        assert_eq!(AudioPrefs::from_json(&p.to_json()), p);
        let bad = AudioPrefs::from_json(
            r#"{"music_enabled":true,"music_volume":2.5,"sfx_enabled":true,"sfx_volume":-0.5}"#,
        );
        assert_eq!(bad.music_volume, 1.0);
        assert_eq!(bad.sfx_volume, 0.0);
    }

    #[test]
    fn map_music_name_reads_matching_section() {
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("fo_audio_test_{}_{id}", std::process::id()));
        std::fs::create_dir_all(dir.join("data/data")).unwrap();
        std::fs::write(
            dir.join("data/data/maps.txt"),
            "[Map 001]\r\nmap_name=arvillag\r\nmusic=07desert\r\n",
        )
        .unwrap();
        let game = fo_core::GameData::open(&dir).unwrap();
        assert_eq!(
            map_music_name(&game, "arvillag").as_deref(),
            Some("07desert")
        );
        assert_eq!(map_music_name(&game, "unknown"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
