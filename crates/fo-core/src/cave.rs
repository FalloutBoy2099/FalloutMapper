//! Générateur de cavernes (intérieurs de grottes) à partir des cartes de cavernes du jeu.
//!
//! Copie la géométrie authentique d'une caverne du jeu (sols, toits, parois rocheuses, sorties, bloqueurs,
//! limites `.edg`), retire au choix les créatures, scripts et objets au sol pour repartir sur un intérieur
//! propre, règle l'obscurité et peut semer des décors supplémentaires (rochers, stalagmites…) sur les
//! hexagones praticables sans bloquer l'accès aux sorties.

use crate::error::{Error, Result};
use crate::formats::ObjectType;
use crate::game::GameData;
use crate::geom;
use crate::map::{EMPTY_TILE, Map, MapObject, read_map, word};
use crate::procgen::Rng;
use crate::reach;
use crate::village::{learn_palette, pick_weighted};
use std::collections::HashSet;

/// Paramètres de génération d'une caverne.
#[derive(Debug, Clone)]
pub struct CaveOptions {
    pub seed: u64,
    /// Nom de fichier (sans `.map`) de la caverne modèle ; `None` choisit automatiquement selon `seed`.
    pub source_map: Option<String>,
    /// Élévation à copier sur la carte modèle ; `None` prend la première élévation présente.
    pub source_elevation: Option<usize>,
    /// Retire les créatures et détache tous les scripts de la carte modèle.
    pub strip_critters_and_scripts: bool,
    /// Retire les objets (items) au sol de la carte modèle.
    pub strip_items: bool,
    /// Obscurité de la carte (0 = nuit noire, 65536 = plein jour ; 26000 ≈ grotte éclairée).
    pub darkness: i32,
    /// Densité (0.0..=1.0) de décors supplémentaires semés sur les hexagones intérieurs praticables.
    pub extra_props: f32,
}

impl Default for CaveOptions {
    fn default() -> Self {
        Self {
            seed: 42,
            source_map: None,
            source_elevation: None,
            strip_critters_and_scripts: true,
            strip_items: true,
            darkness: 26_000,
            extra_props: 0.15,
        }
    }
}

/// Compte-rendu d'une génération de caverne.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CaveReport {
    pub source_map: String,
    pub tiles_copied: usize,
    pub walls: usize,
    pub scenery: usize,
    pub exits: usize,
    pub extra_props: usize,
    pub unreachable: usize,
}

/// Liste les cartes de cavernes détectées dans l'installation du jeu, triées par pertinence
/// (`rndcav*` / `cave*` en premier, puis toute carte dont le nom ou titre évoque une grotte/caverne).
pub fn find_cave_maps(game: &GameData) -> Vec<String> {
    let mut ranked: Vec<(u8, String)> = Vec::new();
    for entry in game.list_maps() {
        let f = entry.file.to_ascii_lowercase();
        let d = entry
            .display
            .as_deref()
            .unwrap_or("")
            .to_ascii_lowercase();
        let priority = if f.starts_with("rndcav") || f.starts_with("cave") {
            0
        } else if f.contains("cav")
            || f == "arcaves"
            || f == "klatoxcv"
            || f == "modshid"
            || d.contains("cave")
            || d.contains("cavern")
            || d.contains("grotte")
            || d.contains("caverne")
        {
            1
        } else {
            continue;
        };
        ranked.push((priority, entry.file));
    }
    ranked.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    ranked.dedup_by(|a, b| a.1.eq_ignore_ascii_case(&b.1));
    ranked.into_iter().map(|(_, f)| f).collect()
}

/// Génère une nouvelle carte de caverne nommée `name` à partir des cavernes du jeu.
pub fn generate_cave(name: &str, game: &GameData, opts: &CaveOptions) -> Result<(Map, CaveReport)> {
    let mut rng = Rng::new(opts.seed);
    let source_name = match &opts.source_map {
        Some(s) if !s.trim().is_empty() => s.trim().to_string(),
        _ => {
            let caves = find_cave_maps(game);
            if caves.is_empty() {
                return Err(Error::format(
                    "aucune carte de caverne détectée dans le jeu (choisissez une carte modèle)",
                ));
            }
            let idx = (rng.roll() as usize) % caves.len();
            caves[idx].clone()
        }
    };

    let bytes = game.read_map_bytes(&source_name)?;
    let src = read_map(&bytes, game)?;
    let src_elev = opts
        .source_elevation
        .filter(|&e| e < 3 && src.tiles[e].is_some())
        .or_else(|| (0..3).find(|&e| src.tiles[e].is_some()))
        .ok_or_else(|| Error::format("la carte de caverne modèle n'a aucune élévation"))?;

    let mut map = Map::new_empty(name, 1);
    map.header.darkness = opts.darkness.clamp(0, 65_536);
    map.header.player_tile = src.header.player_tile;
    map.header.player_elevation = 0;
    map.header.player_orientation = src.header.player_orientation;

    let mut report = CaveReport {
        source_map: source_name,
        ..Default::default()
    };

    // Copie des tuiles (sols et toits) de l'élévation modèle vers l'élévation 0.
    if let (Some(src_tiles), Some(dst_tiles)) = (&src.tiles[src_elev], &mut map.tiles[0]) {
        for (i, t) in src_tiles.iter().enumerate() {
            if t.floor != EMPTY_TILE || t.roof != EMPTY_TILE {
                report.tiles_copied += 1;
            }
            dst_tiles[i] = *t;
        }
    }

    // Copie des limites de défilement (.edg) si présentes.
    if let Some(edge) = &src.edge {
        let mut cloned = edge.clone();
        let zone = cloned.elevations[src_elev].clone();
        cloned.elevations = [zone, Default::default(), Default::default()];
        map.edge = Some(cloned);
    }

    // Copie filtrée des objets.
    let mut next_id: i32 = 1;
    let mut occupied: HashSet<u32> = HashSet::new();
    let mut keep_clear: Vec<u32> = Vec::new();
    if map.header.player_tile >= 0 {
        keep_clear.push(map.header.player_tile as u32);
    }

    for o in &src.objects[src_elev] {
        let ty = o.object_type();
        if opts.strip_critters_and_scripts && ty == Some(ObjectType::Critter) {
            continue;
        }
        if opts.strip_items && ty == Some(ObjectType::Item) {
            continue;
        }
        let mut copy = o.clone();
        copy.words[word::ID] = next_id;
        next_id += 1;
        if opts.strip_critters_and_scripts {
            copy.words[word::SCRIPT_ID] = -1;
            copy.words[word::SCRIPT_INDEX] = -1;
            copy.inventory.clear();
        }
        if copy.tile() >= 0 {
            let t = copy.tile() as u32;
            occupied.insert(t);
            if copy.is_exit_grid() {
                report.exits += 1;
                keep_clear.push(t);
            }
        }
        match ty {
            Some(ObjectType::Wall) => report.walls += 1,
            Some(ObjectType::Scenery) => report.scenery += 1,
            _ => {}
        }
        map.objects[0].push(copy);
    }

    // Variation procédurale : semis de décors rocheux/stalagmites sur les hexagones praticables.
    let density = opts.extra_props.clamp(0.0, 1.0);
    if density > 0.0 && map.header.player_tile >= 0 {
        let palette = learn_palette(&src, game, 10);
        if !palette.is_empty() {
            let walk = reach::walk_map(&map, 0, game);
            let seen = reach::reachable(&walk.blocked, map.header.player_tile as u32);
            let candidates: Vec<u32> = seen
                .iter()
                .enumerate()
                .filter_map(|(h, &ok)| {
                    let h = h as u32;
                    if !ok || occupied.contains(&h) {
                        return None;
                    }
                    // Garder un dégagement autour du départ et des grilles de sortie.
                    let near_important = keep_clear.iter().any(|&k| geom::hex_distance(h, k) <= 3);
                    if near_important {
                        return None;
                    }
                    Some(h)
                })
                .collect();
            let target = ((candidates.len() as f32) * density * 0.025).round() as usize;
            let target = target.min(80);
            let mut used = HashSet::new();
            for _ in 0..(target * 3) {
                if report.extra_props >= target || candidates.is_empty() {
                    break;
                }
                let h = candidates[(rng.roll() as usize) % candidates.len()];
                if !used.insert(h) {
                    continue;
                }
                // Éviter d'agglutiner deux nouveaux rochers côte à côte (préserve les couloirs).
                if geom::hex_neighbors(h).iter().any(|n| used.contains(n)) {
                    continue;
                }
                if let Some(item) = pick_weighted(&palette, &mut rng)
                    && let Some(info) = game.proto_info(item.pid)
                    && let Some(mut obj) = MapObject::from_proto(&info, h, next_id)
                {
                    obj.words[word::FID] = item.fid as i32;
                    obj.words[word::ORIENTATION] = item.orient as i32;
                    next_id += 1;
                    map.objects[0].push(obj);
                    report.extra_props += 1;
                    report.scenery += 1;
                }
            }
        }
    }

    // Contrôle d'accessibilité des sorties.
    if map.header.player_tile >= 0 {
        let walk = reach::walk_map(&map, 0, game);
        let seen = reach::reachable(&walk.blocked, map.header.player_tile as u32);
        for o in &map.objects[0] {
            if o.is_exit_grid() && o.tile() >= 0 && !reach::touched(&seen, o.tile() as u32) {
                report.unreachable += 1;
            }
        }
    }

    Ok((map, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::exit::{DIR_LEFT, WORLD_MAP_EXIT};
    use crate::map::{ExitDestination, TileLayer, write_map};

    #[test]
    fn find_and_generate_cave_copies_layout_and_strips_critters_and_items() {
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("fo_cave_test_{}_{id}", std::process::id()));
        let data = dir.join("data");
        std::fs::create_dir_all(data.join("maps")).unwrap();
        std::fs::create_dir_all(data.join("proto/scenery")).unwrap();
        std::fs::create_dir_all(data.join("proto/walls")).unwrap();
        std::fs::create_dir_all(data.join("proto/critters")).unwrap();
        std::fs::create_dir_all(data.join("proto/items")).unwrap();

        // Prototypes synthétiques minimaux (scenery générique, mur, créature, objet).
        let write_pro = |sub: &str, pid: u32, extra_subtype: Option<i32>| {
            let mut raw = vec![0u8; 44];
            raw[0..4].copy_from_slice(&pid.to_be_bytes());
            if let Some(st) = extra_subtype {
                raw[32..36].copy_from_slice(&st.to_be_bytes());
            }
            let idx = pid & 0x00FF_FFFF;
            std::fs::write(data.join(format!("proto/{sub}/{sub}.lst")), format!("{idx:08}.pro\r\n")).unwrap();
            std::fs::write(data.join(format!("proto/{sub}/{idx:08}.pro")), &raw).unwrap();
        };
        write_pro("scenery", 0x0200_0001, Some(crate::formats::scenery_kind::GENERIC));
        write_pro("walls", 0x0300_0001, None);
        write_pro("critters", 0x0100_0001, None);
        write_pro("items", 0x0000_0001, None);

        let make_obj = |pid: u32, tile: u32, oid: i32| -> MapObject {
            let mut words = [0i32; crate::map::OBJECT_WORDS];
            words[word::ID] = oid;
            words[word::TILE] = tile as i32;
            words[word::FID] = pid as i32;
            words[word::PID] = pid as i32;
            words[word::CID] = -1;
            words[word::SCRIPT_ID] = -1;
            words[word::SCRIPT_INDEX] = -1;
            let (extra, subtype) = match ObjectType::from_index(pid >> 24) {
                Some(ObjectType::Critter) => (vec![0i32; 10], -1),
                Some(ObjectType::Scenery) => (Vec::new(), crate::formats::scenery_kind::GENERIC),
                Some(ObjectType::Item) => (Vec::new(), 0),
                _ => (Vec::new(), -1),
            };
            MapObject {
                words,
                extra,
                inventory: Vec::new(),
                subtype,
            }
        };

        // Carte de caverne modèle rndcav0.map.
        let mut src = Map::new_empty("rndcav0", 1);
        src.header.player_tile = 20_100;
        src.set_tile(0, 5050, TileLayer::Floor, 12);
        let mut wall = make_obj(0x0300_0001, 20_090, 1);
        wall.words[word::SCRIPT_ID] = 5;
        let rock = make_obj(0x0200_0001, 20_095, 2);
        let critter = make_obj(0x0100_0001, 20_105, 3);
        let item = make_obj(0x0000_0001, 20_106, 4);
        let exit = MapObject::exit_grid(
            DIR_LEFT,
            ExitDestination {
                map: WORLD_MAP_EXIT,
                tile: 0,
                elevation: 0,
                orientation: 0,
            },
            20_102,
            5,
        );
        src.objects[0] = vec![wall, rock, critter, item, exit];
        std::fs::write(data.join("maps/rndcav0.map"), write_map(&src).unwrap()).unwrap();

        let game = GameData::open(&dir).unwrap();
        let caves = find_cave_maps(&game);
        assert_eq!(caves, vec!["rndcav0".to_string()]);

        let (generated, report) = generate_cave(
            "mycave",
            &game,
            &CaveOptions {
                seed: 123,
                darkness: 20_000,
                extra_props: 0.2,
                ..Default::default()
            },
        )
        .unwrap();

        assert_eq!(report.source_map, "rndcav0");
        assert_eq!(report.tiles_copied, 1);
        assert_eq!(report.walls, 1);
        assert_eq!(report.exits, 1);
        assert_eq!(generated.header.darkness, 20_000);
        // Aucune créature ni aucun item ne subsiste ; les scripts ont été retirés.
        assert!(
            generated.objects[0]
                .iter()
                .all(|o| o.object_type() != Some(ObjectType::Critter)
                    && o.object_type() != Some(ObjectType::Item)
                    && o.script_id() == -1)
        );
        // Relecture binaire valide.
        let roundtrip = read_map(&write_map(&generated).unwrap(), &game).unwrap();
        assert_eq!(roundtrip.header.darkness, 20_000);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
