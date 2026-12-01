//! Lecture d'ambiance sonore `.acm` de la carte active (décodage natif `fo_core::acm` → WAV temporaire).

use crate::app::MapperApp;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

#[derive(Default)]
pub(crate) struct AmbientAudio {
    pub enabled: bool,
    pub track: Option<String>,
    child: Option<Child>,
    temp_wav: Option<PathBuf>,
}

impl Drop for AmbientAudio {
    fn drop(&mut self) {
        self.stop();
    }
}

impl AmbientAudio {
    pub(crate) fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Some(p) = self.temp_wav.take() {
            let _ = std::fs::remove_file(p);
        }
        self.track = None;
    }

    pub(crate) fn play_wav_loop(&mut self, track_name: String, wav_bytes: &[u8]) -> Result<(), String> {
        self.stop();
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let wav_path = std::env::temp_dir().join(format!(
            "fallout_mapper_bgm_{}_{id}.wav",
            std::process::id()
        ));
        std::fs::write(&wav_path, wav_bytes).map_err(|e| e.to_string())?;
        let child = spawn_wav_player(&wav_path)?;
        self.child = Some(child);
        self.temp_wav = Some(wav_path);
        self.track = Some(track_name);
        Ok(())
    }
}

#[cfg(windows)]
fn spawn_wav_player(wav_path: &std::path::Path) -> Result<Child, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let escaped = wav_path.display().to_string().replace('\'', "''");
    let script = format!(
        "$p = New-Object System.Media.SoundPlayer '{escaped}'; $p.PlayLooping(); Start-Sleep -Seconds 86400"
    );
    Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "macos")]
fn spawn_wav_player(wav_path: &std::path::Path) -> Result<Child, String> {
    Command::new("afplay")
        .arg(wav_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn spawn_wav_player(wav_path: &std::path::Path) -> Result<Child, String> {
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

impl MapperApp {
    /// Synchronise la lecture d'ambiance `.acm` avec la carte ouverte et l'option utilisateur.
    pub(crate) fn sync_ambient_audio(&mut self) {
        if !self.audio.enabled
            || std::env::var_os("FO_SHOT").is_some()
            || std::env::var_os("FO_SELFTEST").is_some()
            || std::env::var_os("FO_HIDDEN").is_some()
        {
            if self.audio.track.is_some() {
                self.audio.stop();
            }
            return;
        }
        let Some(cur) = &self.current else {
            self.audio.stop();
            return;
        };
        let Some(g) = &self.game else {
            return;
        };
        let Some(music) = map_music_name(&g.data, &cur.file) else {
            if self.audio.track.is_some() {
                self.audio.stop();
            }
            return;
        };
        if self.audio.track.as_deref() == Some(music.as_str()) {
            return;
        }
        let stem = music.trim_end_matches(".acm").trim_end_matches(".ACM");
        if stem.is_empty()
            || stem.contains('/')
            || stem.contains('\\')
            || stem.contains("..")
        {
            self.audio.stop();
            return;
        }
        let candidates = [
            format!("sound/music/{stem}.acm"),
            format!("data/sound/music/{stem}.acm"),
        ];
        let bytes = candidates
            .iter()
            .find_map(|p| g.data.read(p).ok())
            .or_else(|| {
                std::fs::read(g.data.root.join(format!("data/sound/music/{stem}.acm"))).ok()
            })
            .or_else(|| std::fs::read(g.data.root.join(format!("sound/music/{stem}.acm"))).ok());
        let Some(bytes) = bytes else {
            self.audio.stop();
            self.status = format!("Ambiance introuvable : {stem}.acm");
            return;
        };
        match fo_core::acm::AcmAudio::decode(&bytes) {
            Ok(decoded) => {
                let wav = decoded.to_wav_bytes();
                match self.audio.play_wav_loop(music.clone(), &wav) {
                    Ok(()) => {
                        self.status = format!(
                            "Ambiance : {stem}.acm ({} Hz, {:.0} s)",
                            decoded.info.sample_rate,
                            decoded.info.duration_secs()
                        );
                    }
                    Err(e) => {
                        self.audio.enabled = false;
                        self.status = format!("Erreur lecture audio : {e}");
                    }
                }
            }
            Err(e) => {
                self.audio.stop();
                self.status = format!("Erreur décodage {stem}.acm : {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
