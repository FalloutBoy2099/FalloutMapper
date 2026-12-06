use super::{GameData, MapEntry, MapPlace, child_dir_ignore_case};
use crate::error::{Error, Result};
use crate::formats::MapDef;
use crate::msg::MsgFile;
use std::collections::HashMap;
use std::path::PathBuf;

impl GameData {
    /// Noms des cartes dans la langue du jeu : `city.txt` dit quelle entrée (zone n, entrée k) mène à quelle carte ; le nom de
    /// l'entrée est `worldmap.msg` n° `200 + 10 × n + k` et celui de la ville `map.msg` n° `1500 + n`. Donne « Ville — Lieu »
    /// (« Arroyo — Village »), ou le seul lieu quand il porte le nom de la ville. Clé : nom de fichier de la carte.
    pub fn map_titles(&self) -> HashMap<String, String> {
        if self.is_fallout1() {
            return self.map_titles_fallout1();
        }
        let defs = self.map_defs();
        let by_lookup: HashMap<String, &MapDef> = defs
            .iter()
            .filter_map(|d| d.display.as_ref().map(|n| (n.to_lowercase(), d)))
            .collect();
        let Some(city) = self.read_data_text("data/city.txt") else {
            return HashMap::new();
        };
        let worldmap = self.messages("game/worldmap.msg");
        let cities = self.messages("game/map.msg");
        let text = |m: &Option<std::sync::Arc<MsgFile>>, id: i32| {
            m.as_ref()
                .and_then(|m| m.get(id))
                .map(|e| e.text.trim().to_string())
                .filter(|t| !t.is_empty() && !t.starts_with("Error:"))
        };
        let mut out = HashMap::new();
        for area in crate::worldmap::parse_areas(&crate::ini_doc::IniDoc::parse(&city)) {
            let Some(n) = area
                .section
                .split_whitespace()
                .last()
                .and_then(|s| s.parse::<i32>().ok())
            else {
                continue;
            };
            let city_name = text(&cities, 1500 + n).unwrap_or_else(|| area.name.clone());
            for e in &area.entrances {
                let Some(k) = e.key.rsplit('_').next().and_then(|s| s.parse::<i32>().ok()) else {
                    continue;
                };
                let Some(def) = by_lookup.get(&e.map.to_lowercase()) else {
                    continue;
                };
                let place = text(&worldmap, 200 + 10 * n + k).unwrap_or_else(|| e.map.clone());
                let title = if place.eq_ignore_ascii_case(&city_name) || city_name.is_empty() {
                    place
                } else {
                    format!("{city_name} — {place}")
                };
                out.entry(def.file.clone()).or_insert(title);
            }
        }
        // Plusieurs cartes portent parfois le même nom (« Désert ») : le fichier les distingue.
        let mut count: HashMap<String, usize> = HashMap::new();
        for t in out.values() {
            *count.entry(t.clone()).or_default() += 1;
        }
        for (file, t) in out.iter_mut() {
            if count[t.as_str()] > 1 {
                *t = format!("{t} ({file})");
            }
        }
        out
    }

    /// Groupe et lieu de chaque carte rattachée à une zone (clé : nom de fichier). Fallout 2 : `city.txt` dit quelle entrée (zone n,
    /// entrée k) mène à quelle carte ; l'identifiant `200 + 10 × n + k` de `worldmap.msg` donne le lieu, et sa dizaine le groupe ;
    /// le nom du groupe est celui de la ville dans `map.msg` (1500 + n), sinon le nom de la zone dans `city.txt`.
    /// Fallout 1 : les cartes qui ont la même description dans `map.msg` forment un groupe.
    pub fn map_places(&self) -> HashMap<String, MapPlace> {
        if self.is_fallout1() {
            return self.map_places_fallout1();
        }
        let defs = self.map_defs();
        let by_lookup: HashMap<String, &MapDef> = defs
            .iter()
            .filter_map(|d| d.display.as_ref().map(|n| (n.to_lowercase(), d)))
            .collect();
        let Some(city) = self.read_data_text("data/city.txt") else {
            return HashMap::new();
        };
        let worldmap = self.messages("game/worldmap.msg");
        let cities = self.messages("game/map.msg");
        let text = |m: &Option<std::sync::Arc<MsgFile>>, id: i32| {
            m.as_ref()
                .and_then(|m| m.get(id))
                .map(|e| e.text.trim().to_string())
                .filter(|t| !t.is_empty() && !t.starts_with("Error:"))
        };
        let mut out = HashMap::new();
        for area in crate::worldmap::parse_areas(&crate::ini_doc::IniDoc::parse(&city)) {
            let Some(n) = area
                .section
                .split_whitespace()
                .last()
                .and_then(|s| s.parse::<i32>().ok())
            else {
                continue;
            };
            let group_name = text(&cities, 1500 + n).unwrap_or_else(|| area.name.clone());
            for e in &area.entrances {
                let Some(k) = e.key.rsplit('_').next().and_then(|s| s.parse::<i32>().ok()) else {
                    continue;
                };
                let Some(def) = by_lookup.get(&e.map.to_lowercase()) else {
                    continue;
                };
                let id = 200 + 10 * n + k;
                let place = text(&worldmap, id).unwrap_or_else(|| e.map.clone());
                out.entry(def.file.clone()).or_insert_with(|| MapPlace {
                    group: (id / 10) as u32,
                    group_name: group_name.clone(),
                    place,
                });
            }
        }
        out
    }

    fn map_places_fallout1(&self) -> HashMap<String, MapPlace> {
        let Some(msg) = self.messages("game/map.msg") else {
            return HashMap::new();
        };
        let mut by_desc: HashMap<String, Vec<(u32, String)>> = HashMap::new();
        for (file, n) in self.map_numbers_fallout1() {
            if let Some(desc) = msg
                .get(n as i32 + 100)
                .map(|e| e.text.trim().to_string())
                .filter(|d| !d.is_empty())
            {
                by_desc.entry(desc).or_default().push((n, file));
            }
        }
        let mut out = HashMap::new();
        for (desc, maps) in by_desc {
            // Une carte seule n'a pas besoin de groupe.
            if maps.len() < 2 {
                continue;
            }
            let key = maps.iter().map(|m| m.0).min().unwrap_or(0);
            for (_, file) in maps {
                out.insert(
                    file.clone(),
                    MapPlace {
                        group: key,
                        group_name: desc.clone(),
                        place: file,
                    },
                );
            }
        }
        out
    }

    /// Fallout 1 : pas de `maps.txt` ni de `city.txt`. `map.msg` donne le fichier de chaque numéro de carte ({0}…) et sa
    /// description lisible ({100 + numéro} : « Junktown »). Plusieurs cartes ont la même description : le fichier les distingue.
    fn map_titles_fallout1(&self) -> HashMap<String, String> {
        let Some(msg) = self.messages("game/map.msg") else {
            return HashMap::new();
        };
        let mut out: HashMap<String, String> = HashMap::new();
        for (file, n) in self.map_numbers_fallout1() {
            if let Some(desc) = msg
                .get(n as i32 + 100)
                .map(|e| e.text.trim().to_string())
                .filter(|d| !d.is_empty())
            {
                out.insert(file, desc);
            }
        }
        let mut count: HashMap<String, usize> = HashMap::new();
        for t in out.values() {
            *count.entry(t.clone()).or_default() += 1;
        }
        for (file, t) in out.iter_mut() {
            if count[t.as_str()] > 1 {
                *t = format!("{t} ({file})");
            }
        }
        out
    }

    /// Fallout 1 : numéro de chaque carte d'après `map.msg` ({n} = nom du fichier de la carte n).
    fn map_numbers_fallout1(&self) -> HashMap<String, u32> {
        let Some(msg) = self.messages("game/map.msg") else {
            return HashMap::new();
        };
        (0..100u32)
            .filter_map(|n| {
                let file = msg.get(n as i32)?.text.trim().to_ascii_lowercase();
                Some((file.strip_suffix(".map")?.to_string(), n))
            })
            .collect()
    }

    /// Toutes les cartes présentes (`maps/*.map`), triées par numéro de carte puis par nom.
    pub fn list_maps(&self) -> Vec<MapEntry> {
        let defs: HashMap<String, MapDef> = self
            .map_defs()
            .into_iter()
            .map(|d| (d.file.clone(), d))
            .collect();
        let titles = self.map_titles();
        let places = self.map_places();
        // Sans `maps.txt` (Fallout 1), l'ordre et les numéros viennent de `map.msg`.
        let f1_numbers = if self.is_fallout1() {
            self.map_numbers_fallout1()
        } else {
            HashMap::new()
        };
        let mut maps: Vec<MapEntry> = self
            .vfs
            .list("maps")
            .into_iter()
            .filter(|e| !e.is_dir)
            .filter_map(|e| e.name.strip_suffix(".map").map(str::to_string))
            .map(|file| {
                let def = defs.get(&file);
                let place = places.get(&file);
                MapEntry {
                    number: def
                        .map(|d| d.number)
                        .or_else(|| f1_numbers.get(&file).copied()),
                    display: titles
                        .get(&file)
                        .cloned()
                        .or_else(|| def.and_then(|d| d.display.clone())),
                    group: place.map(|p| p.group),
                    group_name: place.map(|p| p.group_name.clone()),
                    place: place.map(|p| p.place.clone()),
                    file,
                }
            })
            .collect();
        maps.sort_by(|a, b| {
            a.number
                .is_none()
                .cmp(&b.number.is_none())
                .then(a.number.cmp(&b.number))
                .then_with(|| a.file.cmp(&b.file))
        });
        maps
    }

    /// Enregistre une carte dans le dossier de correctifs du jeu (`data/maps/`), qui prime sur les archives :
    /// les `.dat` ne sont jamais modifiés. Une éventuelle version déjà présente est copiée une fois en `.bak`.
    pub fn save_map(&self, file: &str, bytes: &[u8]) -> Result<PathBuf> {
        self.save_in_maps(file, "map", bytes)
    }

    /// Enregistre les limites de défilement (`.edg`) à côté de la carte, avec la même prudence.
    pub fn save_edge(&self, file: &str, bytes: &[u8]) -> Result<PathBuf> {
        self.save_in_maps(file, "edg", bytes)
    }

    /// Supprime le `.edg` du dossier de correctifs (une carte sans zone n'a pas de fichier). Renvoie `true` s'il existait.
    pub fn remove_edge_override(&self, file: &str) -> Result<bool> {
        let base = Self::map_base_name(file)?;
        let patches = self.root.join(&self.config.master_patches);
        let Some(dir) = child_dir_ignore_case(&patches, "maps") else {
            return Ok(false);
        };
        let target = dir.join(format!("{base}.edg"));
        if !target.exists() {
            return Ok(false);
        }
        std::fs::remove_file(&target).map_err(|e| Error::io(&target, e))?;
        Ok(true)
    }

    /// Écrit un fichier de données (`data/maps.txt`, `data/city.txt`…) dans le dossier de correctifs, qui prime sur les
    /// archives ; l'original déjà présent est copié une fois en `.bak`.
    pub fn save_data_file(&self, relative: &str, bytes: &[u8]) -> Result<PathBuf> {
        let parts: Vec<&str> = relative
            .split(['/', '\\'])
            .filter(|p| !p.is_empty() && *p != "." && *p != "..")
            .collect();
        let Some((file, dirs)) = parts.split_last() else {
            return Err(Error::format("chemin vide"));
        };
        let mut dir = self.root.join(&self.config.master_patches);
        for d in dirs {
            dir = child_dir_ignore_case(&dir, d).unwrap_or_else(|| dir.join(d));
        }
        std::fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, e))?;
        let target = dir.join(file);
        if target.exists() {
            let backup = dir.join(format!("{file}.bak"));
            if !backup.exists() {
                std::fs::copy(&target, &backup).map_err(|e| Error::io(&backup, e))?;
            }
        }
        let tmp = dir.join(format!("{file}.tmp"));
        std::fs::write(&tmp, bytes).map_err(|e| Error::io(&tmp, e))?;
        std::fs::rename(&tmp, &target).map_err(|e| Error::io(&target, e))?;
        Ok(target)
    }

    /// Contenu texte d'un fichier de données (correctifs d'abord), décodé en Latin-1/Windows-1252 sans perte d'octets.
    pub fn read_data_text(&self, path: &str) -> Option<String> {
        let bytes = self.vfs.try_read(path).ok().flatten()?;
        Some(bytes.iter().map(|&b| b as char).collect())
    }

    /// Limites de défilement d'une carte, si un `.edg` existe (correctifs ou archives) et se lit.
    pub fn read_edge(&self, file: &str) -> Option<crate::edge::MapEdge> {
        let base = Self::map_base_name(file).ok()?;
        let bytes = self
            .vfs
            .try_read(&format!("maps/{base}.edg"))
            .ok()
            .flatten()?;
        crate::edge::MapEdge::parse(&bytes).ok()
    }

    pub(super) fn map_base_name(file: &str) -> Result<String> {
        let lower = file.to_ascii_lowercase();
        let base = lower.strip_suffix(".map").unwrap_or(&lower);
        if base.is_empty() || base == "." || base == ".." || base.contains(['/', '\\', ':']) {
            return Err(Error::format(format!("nom de carte invalide : {file}")));
        }
        Ok(base.to_string())
    }

    fn save_in_maps(&self, file: &str, ext: &str, bytes: &[u8]) -> Result<PathBuf> {
        let base = Self::map_base_name(file)?;
        let patches = self.root.join(&self.config.master_patches);
        let dir = child_dir_ignore_case(&patches, "maps").unwrap_or_else(|| patches.join("maps"));
        std::fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, e))?;
        let target = dir.join(format!("{base}.{ext}"));
        if target.exists() {
            let backup = dir.join(format!("{base}.{ext}.bak"));
            if !backup.exists() {
                std::fs::copy(&target, &backup).map_err(|e| Error::io(&backup, e))?;
            }
        }
        // Écriture dans un fichier temporaire puis renommage : un plantage ne laisse pas un fichier tronqué.
        let tmp = dir.join(format!("{base}.{ext}.tmp"));
        std::fs::write(&tmp, bytes).map_err(|e| Error::io(&tmp, e))?;
        std::fs::rename(&tmp, &target).map_err(|e| Error::io(&target, e))?;
        Ok(target)
    }

    /// `true` si la carte existe comme fichier propre au dossier de correctifs (`data/maps/`), et pas seulement dans les `.dat`.
    pub fn is_patch_map(&self, file: &str) -> bool {
        let Ok(base) = Self::map_base_name(file) else {
            return false;
        };
        let patches = self.root.join(&self.config.master_patches);
        let Some(dir) = child_dir_ignore_case(&patches, "maps") else {
            return false;
        };
        let want = format!("{base}.map");
        std::fs::read_dir(dir).ok().is_some_and(|rd| {
            rd.filter_map(|e| e.ok())
                .any(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(&want))
        })
    }

    pub fn read_map_bytes(&self, file: &str) -> Result<Vec<u8>> {
        self.vfs
            .read(&format!("maps/{}.map", file.trim_end_matches(".map")))
    }
}
