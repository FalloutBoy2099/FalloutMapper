//! Accès aux données d'une installation de Fallout 2 (dossier du jeu, archives ou fichiers décompressés).

mod maps;

use crate::error::{Error, Result};
use crate::formats::{MapDef, ObjectType, Palette, ProtoHeader, parse_lst, parse_maps_txt};
use crate::msg::MsgFile;
use crate::vfs::{DatSource, DirSource, Vfs};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// Clés utiles de `fallout2.cfg` (section `[system]`).
#[derive(Debug, Clone)]
pub struct GameConfig {
    pub master_dat: String,
    pub critter_dat: String,
    pub master_patches: String,
    pub critter_patches: String,
    /// Langue des textes (`text/<langue>/`).
    pub language: String,
    /// `color_cycling` : animation de la palette activée.
    pub color_cycling: bool,
    /// `cycle_speed_factor` : plus grand = plus lent.
    pub cycle_speed_factor: f32,
}

impl Default for GameConfig {
    fn default() -> Self {
        Self {
            master_dat: "master.dat".into(),
            critter_dat: "critter.dat".into(),
            master_patches: "data".into(),
            critter_patches: "data".into(),
            language: "english".into(),
            color_cycling: true,
            cycle_speed_factor: 1.0,
        }
    }
}

impl GameConfig {
    pub fn parse(text: &str) -> Self {
        let mut cfg = Self::default();
        let mut in_system = false;
        for line in text.lines() {
            let line = line.trim();
            if let Some(sec) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                in_system = sec.eq_ignore_ascii_case("system");
            } else if in_system && let Some((k, v)) = line.split_once('=') {
                let v = v.trim().to_string();
                if v.is_empty() {
                    continue;
                }
                match k.trim().to_ascii_lowercase().as_str() {
                    "master_dat" => cfg.master_dat = v,
                    "critter_dat" => cfg.critter_dat = v,
                    "master_patches" => cfg.master_patches = v,
                    "critter_patches" => cfg.critter_patches = v,
                    "language" => cfg.language = v.to_ascii_lowercase(),
                    "color_cycling" => cfg.color_cycling = v != "0",
                    "cycle_speed_factor" => cfg.cycle_speed_factor = v.parse().unwrap_or(1.0),
                    _ => {}
                }
            }
        }
        cfg
    }
}

/// Un prototype du catalogue.
#[derive(Debug, Clone)]
pub struct ProtoEntry {
    pub pid: u32,
    /// Nom du fichier `.pro`.
    pub file: String,
    /// Nom affiché dans le jeu (peut être vide).
    pub name: String,
    pub info: ProtoHeader,
}

/// Une carte disponible dans l'installation.
#[derive(Debug, Clone)]
pub struct MapEntry {
    /// Nom du fichier sans extension, en minuscules.
    pub file: String,
    pub number: Option<u32>,
    pub display: Option<String>,
    /// Groupe de cartes (une ville, un lieu) : Fallout 2 regroupe par dizaine d'identifiant de `worldmap.msg` (200 + 10 × zone + entrée) ;
    /// Fallout 1 par description de `map.msg`. Les commentaires des fichiers ne sont pas lus : certains mods les laissent faux.
    pub group: Option<u32>,
    pub group_name: Option<String>,
    /// Nom du lieu dans son groupe (« Village » pour Arroyo).
    pub place: Option<String>,
}

/// Groupe et lieu d'une carte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapPlace {
    pub group: u32,
    pub group_name: String,
    pub place: String,
}

#[derive(Debug)]
pub struct GameData {
    pub root: PathBuf,
    pub config: GameConfig,
    vfs: Vfs,
    layers: Vec<String>,
    protos: Mutex<HashMap<u32, Option<ProtoHeader>>>,
    lists: Mutex<HashMap<String, std::sync::Arc<Vec<String>>>>,
    messages: Mutex<HashMap<String, Option<std::sync::Arc<MsgFile>>>>,
    palette: OnceLock<std::sync::Arc<Palette>>,
}

impl GameData {
    /// Ouvre une installation : dossier contenant `fallout2.cfg` ou `master.dat` (fichier ou dossier).
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref().to_path_buf();
        if !root.is_dir() {
            return Err(Error::NotFound(root.display().to_string()));
        }
        // Fallout 2 : `fallout2.cfg` ; Fallout 1 : `fallout.cfg`.
        let config = ["fallout2.cfg", "fallout.cfg"]
            .iter()
            .find_map(|name| std::fs::read(root.join(name)).ok())
            .map(|b| GameConfig::parse(&String::from_utf8_lossy(&b)))
            .unwrap_or_default();

        // Priorité décroissante : correctifs, puis critter, puis master.
        let mut candidates = vec![
            config.master_patches.clone(),
            config.critter_patches.clone(),
            config.critter_dat.clone(),
            config.master_dat.clone(),
        ];
        let mut seen = Vec::new();
        candidates.retain(|c| {
            let k = c.to_ascii_lowercase();
            let fresh = !seen.contains(&k);
            seen.push(k);
            fresh
        });

        let mut vfs = Vfs::new();
        let mut layers = Vec::new();
        for c in candidates {
            let path = root.join(c.replace('\\', "/"));
            if path.is_dir() {
                vfs.push(DirSource::new(&path));
            } else if path.is_file() {
                vfs.push(DatSource::open(&path)?);
            } else {
                continue;
            }
            layers.push(path.display().to_string());
        }
        if layers.is_empty() {
            return Err(Error::format(format!(
                "{} : aucune donnée de jeu trouvée (master.dat, critter.dat, data)",
                root.display()
            )));
        }
        Ok(Self {
            root,
            config,
            vfs,
            layers,
            protos: Mutex::default(),
            lists: Mutex::default(),
            messages: Mutex::default(),
            palette: OnceLock::new(),
        })
    }

    pub fn vfs(&self) -> &Vfs {
        &self.vfs
    }

    /// Sources utilisées, de la plus prioritaire à la moins prioritaire.
    pub fn layers(&self) -> &[String] {
        &self.layers
    }

    pub fn read(&self, path: &str) -> Result<Vec<u8>> {
        self.vfs.read(path)
    }

    pub fn palette(&self) -> std::sync::Arc<Palette> {
        self.palette
            .get_or_init(|| {
                let pal = self
                    .vfs
                    .read("color.pal")
                    .and_then(|d| Palette::parse(&d))
                    .unwrap_or_else(|_| Palette::grayscale());
                std::sync::Arc::new(pal)
            })
            .clone()
    }

    /// Liste `.lst` mise en cache (vide si le fichier n'existe pas).
    pub fn list(&self, path: &str) -> std::sync::Arc<Vec<String>> {
        let key = crate::vfs::normalize(path);
        let mut cache = self.lists.lock().unwrap_or_else(|e| e.into_inner());
        cache
            .entry(key.clone())
            .or_insert_with(|| {
                std::sync::Arc::new(
                    self.vfs
                        .read(&key)
                        .map(|d| parse_lst(&d))
                        .unwrap_or_default(),
                )
            })
            .clone()
    }

    /// En-tête du prototype `pid` (items, créatures, décors, murs, tuiles, divers), ou `None` s'il est introuvable.
    pub fn proto_info(&self, pid: u32) -> Option<ProtoHeader> {
        if let Some(v) = self
            .protos
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&pid)
        {
            return v.clone();
        }
        let v = self.load_proto(pid);
        self.protos
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(pid, v.clone());
        v
    }

    /// Sous-type (item ou décor) du prototype `pid`, ou `None` si le prototype est introuvable.
    pub fn proto_subtype(&self, pid: u32) -> Option<i32> {
        self.proto_info(pid).map(|h| h.subtype)
    }

    fn load_proto(&self, pid: u32) -> Option<ProtoHeader> {
        let ty = ObjectType::from_index(pid >> 24)?;
        let index = (pid & 0x00FF_FFFF) as usize;
        let dir = ty.dir_name();
        let list = self.list(&format!("proto/{dir}/{dir}.lst"));
        let name = list.get(index.checked_sub(1)?)?;
        let data = self.vfs.try_read(&format!("proto/{dir}/{name}")).ok()??;
        ProtoHeader::parse(&data).ok()
    }

    /// Fichier de messages qui donne leur nom aux prototypes d'une famille.
    fn proto_msg_file(ty: ObjectType) -> &'static str {
        match ty {
            ObjectType::Item => "game/pro_item.msg",
            ObjectType::Critter => "game/pro_crit.msg",
            ObjectType::Scenery => "game/pro_scen.msg",
            ObjectType::Wall => "game/pro_wall.msg",
            ObjectType::Tile => "game/pro_tile.msg",
            ObjectType::Misc => "game/pro_misc.msg",
        }
    }

    /// Un prototype avec son nom affiché (sans charger tout le catalogue de sa famille).
    pub fn proto_entry(&self, pid: u32) -> Option<ProtoEntry> {
        let ty = ObjectType::from_index(pid >> 24)?;
        let info = self.proto_info(pid)?;
        let dir = ty.dir_name();
        let list = self.list(&format!("proto/{dir}/{dir}.lst"));
        let file = list
            .get(((pid & 0x00FF_FFFF) as usize).checked_sub(1)?)?
            .clone();
        let name = self
            .messages(Self::proto_msg_file(ty))
            .and_then(|m| m.get(info.msg_id).map(|e| e.text.clone()))
            .unwrap_or_default();
        Some(ProtoEntry {
            pid,
            file,
            name,
            info,
        })
    }

    /// Tous les prototypes d'une famille avec leur nom affiché (peut prendre un moment : lit chaque fichier).
    pub fn proto_catalog(&self, ty: ObjectType) -> Vec<ProtoEntry> {
        let dir = ty.dir_name();
        let list = self.list(&format!("proto/{dir}/{dir}.lst"));
        let names = self.messages(Self::proto_msg_file(ty));
        (1..=list.len())
            .filter_map(|n| {
                let pid = ((ty as u32) << 24) | n as u32;
                let info = self.proto_info(pid)?;
                let name = names
                    .as_ref()
                    .and_then(|m| m.get(info.msg_id))
                    .map(|e| e.text.clone())
                    .unwrap_or_default();
                Some(ProtoEntry {
                    pid,
                    file: list[n - 1].clone(),
                    name,
                    info,
                })
            })
            .collect()
    }

    /// Nom du fichier `.int` d'un script (ligne `index` de `scripts/scripts.lst`).
    pub fn script_file(&self, index: usize) -> Option<String> {
        self.list("scripts/scripts.lst").get(index).cloned()
    }

    /// Fichier de messages `text/<langue>/<chemin>` (ex. `dialog/arvillag.msg`), avec repli sur l'anglais.
    pub fn messages(&self, path: &str) -> Option<std::sync::Arc<MsgFile>> {
        let key = crate::vfs::normalize(path);
        if let Some(v) = self
            .messages
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
        {
            return v.clone();
        }
        let data = [self.config.language.as_str(), "english"]
            .iter()
            .find_map(|lang| {
                self.vfs
                    .try_read(&format!("text/{lang}/{key}"))
                    .ok()
                    .flatten()
            });
        let loaded = data.map(|d| std::sync::Arc::new(MsgFile::parse(&d)));
        self.messages
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, loaded.clone());
        loaded
    }

    /// Messages de dialogue d'un script (`dialog/<nom du script>.msg`).
    pub fn script_messages(&self, script_file: &str) -> Option<std::sync::Arc<MsgFile>> {
        let base = script_file
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(script_file);
        let base = base
            .strip_suffix(".int")
            .or_else(|| base.strip_suffix(".INT"))
            .unwrap_or(base);
        self.messages(&format!("dialog/{base}.msg"))
    }

    /// Installation de Fallout 1 : pas de `data/maps.txt` (propre à Fallout 2), cartes en version 19.
    pub fn is_fallout1(&self) -> bool {
        !self.vfs.exists("data/maps.txt")
    }

    /// Cartes déclarées dans `data/maps.txt`.
    pub fn map_defs(&self) -> Vec<MapDef> {
        self.vfs
            .try_read("data/maps.txt")
            .ok()
            .flatten()
            .map(|d| parse_maps_txt(&d))
            .unwrap_or_default()
    }

    /// Oublie les fichiers de messages déjà lus (après la modification d'un `.msg`).
    pub fn forget_messages(&self) {
        self.messages
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    pub fn forget_lists(&self) {
        self.lists.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// Vide le cache des prototypes après modification d'un `.pro`.
    pub fn forget_protos(&self) {
        self.protos
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    /// Chemin virtuel (`proto/<famille>/<fichier>`) d'un prototype d'après son PID.
    pub fn proto_path(&self, pid: u32) -> Option<String> {
        let ty = ObjectType::from_index(pid >> 24)?;
        let index = (pid & 0x00FF_FFFF) as usize;
        let dir = ty.dir_name();
        let list = self.list(&format!("proto/{dir}/{dir}.lst"));
        let name = list.get(index.checked_sub(1)?)?;
        Some(format!("proto/{dir}/{name}"))
    }

    /// Modifie chirurgicalement un `.pro` et l'enregistre dans `data/proto/...` (avec `.bak`, sans toucher aux `.dat`).
    pub fn save_proto_patch(
        &self,
        pid: u32,
        patch: &crate::formats::ProtoPatch,
    ) -> Result<PathBuf> {
        let rel = self
            .proto_path(pid)
            .ok_or_else(|| Error::format(format!("prototype introuvable : {pid:08X}")))?;
        let raw = self.read(&rel)?;
        let patched = crate::formats::patch_proto_bytes(&raw, patch)?;
        let target = self.save_data_file(&rel, &patched)?;
        self.forget_protos();
        Ok(target)
    }
}

fn child_dir_ignore_case(parent: &Path, name: &str) -> Option<PathBuf> {
    std::fs::read_dir(parent)
        .ok()?
        .filter_map(|e| e.ok())
        .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name) && e.path().is_dir())
        .map(|e| e.path())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_reads_system_section() {
        let c = GameConfig::parse(
            "[sound]\nmaster_dat=x\n[system]\nmaster_dat = my.dat\ncritter_patches=\n",
        );
        assert_eq!(c.master_dat, "my.dat");
        assert_eq!(c.critter_patches, "data");
    }

    #[test]
    fn map_base_name_handles_case_and_rejects_traversal() {
        assert_eq!(GameData::map_base_name("ARVILLAG.MAP").unwrap(), "arvillag");
        assert_eq!(GameData::map_base_name("arvillag.map").unwrap(), "arvillag");
        assert_eq!(GameData::map_base_name("test").unwrap(), "test");
        assert!(GameData::map_base_name("").is_err());
        assert!(GameData::map_base_name(".").is_err());
        assert!(GameData::map_base_name("..").is_err());
        assert!(GameData::map_base_name("../evil").is_err());
        assert!(GameData::map_base_name("a/b").is_err());
    }
}
