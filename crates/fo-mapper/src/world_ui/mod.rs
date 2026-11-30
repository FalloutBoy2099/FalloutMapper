//! Éditeur de `maps.txt` (liste des cartes du jeu) et carte du monde (zones de `city.txt` sur le fond de `worldmap.txt`).

use crate::app::MapperApp;
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, TextureHandle, TextureOptions, Vec2};
use fo_core::ini_doc::IniDoc;
use fo_core::maps_txt;
use fo_core::worldmap::{
    AREA_SIZES, Area, Entrance, TerrainMap, apply_areas, is_random_area, parse_areas,
    parse_terrain, parse_tiles, placement_rule, roll_position,
};
use std::collections::HashMap;


mod maps_txt_ui;
mod worldmap_ui;
#[cfg(test)]
mod tests;

const MAPS_TXT: &str = "data/maps.txt";
const CITY_TXT: &str = "data/city.txt";
const WORLDMAP_TXT: &str = "data/worldmap.txt";
/// Clés modifiables d'une carte dans maps.txt.
const MAP_KEYS: [&str; 7] = [
    "lookup_name",
    "map_name",
    "music",
    "ambient_sfx",
    "saved",
    "dead_bodies_age",
    "can_rest_here",
];

/// Texte → octets Latin-1 (les fichiers du jeu n'ont pas d'autre codage) ; un caractère hors Latin-1 devient `?`.
/// Traduit un problème signalé par `maps_txt::validate` (texte français de `fo-core`).
fn problem_text(p: &str) -> String {
    use crate::i18n::{quote, t, tr};
    let Some((section, msg)) = p.split_once(" : ") else {
        return tr(p);
    };
    if let Some(rest) = msg.strip_prefix("numéro attendu ")
        && let Some((n, _)) = rest.split_once(" (")
    {
        return format!(
            "{section} : {} {n} ({})",
            t("numéro attendu"),
            t("la liste ne doit avoir aucun trou")
        );
    }
    if let Some(field) = msg.strip_suffix(" manquant") {
        return format!("{section} : {field} {}", t("manquant"));
    }
    if let Some(rest) = msg.strip_prefix("map_name « ")
        && let Some((name, n)) = rest.split_once(" » déjà utilisé par la carte ")
    {
        return format!(
            "{section} : map_name {} {} {n}",
            quote(name),
            t("déjà utilisé par la carte")
        );
    }
    tr(p)
}

fn to_latin1(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| u8::try_from(c as u32).unwrap_or(b'?'))
        .collect()
}

#[derive(Debug)]
pub(crate) struct MapsTxtDialog {
    doc: IniDoc,
    selected: Option<usize>,
    dirty: bool,
}

pub(crate) struct WorldDialog {
    city: IniDoc,
    areas: Vec<Area>,
    selected: Option<usize>,
    background: Option<TextureHandle>,
    background_size: Vec2,
    zoom: f32,
    dirty: bool,
    pan: Vec2,
    filter: String,
    focus: Option<usize>,
    dragging: Option<usize>,
    open_area: Option<usize>,
    /// Terrain de la carte du monde (désert, montagne, ville, océan), pour placer les lieux aléatoires.
    terrain: TerrainMap,
    /// Position tirée au hasard des lieux aléatoires (aperçu : `city.txt` garde leur position d'origine).
    rolled: HashMap<usize, (i32, i32)>,
    seed: u64,
}

/// Position affichée d'une zone : celle tirée au hasard pour un lieu aléatoire, sinon celle du fichier.
fn shown_pos(areas: &[Area], rolled: &HashMap<usize, (i32, i32)>, i: usize) -> (i32, i32) {
    rolled
        .get(&i)
        .copied()
        .unwrap_or_else(|| areas.get(i).map_or((0, 0), |a| a.world_pos))
}

fn resolve_entrance_map<'a>(
    name: &str,
    maps: &'a [(String, String)],
) -> Option<&'a (String, String)> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    maps.iter()
        .find(|(lookup, _)| lookup.eq_ignore_ascii_case(name))
        .or_else(|| {
            let stem = name
                .rsplit_once('.')
                .filter(|(_, ext)| ext.eq_ignore_ascii_case("map"))
                .map_or(name, |(stem, _)| stem);
            maps.iter()
                .find(|(_, file)| file.eq_ignore_ascii_case(stem))
        })
}

fn world_map_choices(
    defs: &[fo_core::formats::MapDef],
    maps: &[fo_core::game::MapEntry],
) -> Vec<(String, String)> {
    maps.iter()
        .map(|map| {
            let lookup = defs
                .iter()
                .find(|d| d.file.eq_ignore_ascii_case(&map.file))
                .and_then(|d| d.display.clone())
                .unwrap_or_else(|| map.file.clone());
            (lookup, map.file.clone())
        })
        .collect()
}

/// Une carte peut avoir plusieurs entrées, même cachées au début de la partie.
fn area_maps(area: &Area, maps: &[(String, String)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for entrance in &area.entrances {
        if let Some(target) = resolve_entrance_map(&entrance.map, maps)
            && !out
                .iter()
                .any(|(_, file)| file.eq_ignore_ascii_case(&target.1))
        {
            out.push(target.clone());
        }
    }
    out
}

/// (Re)tire la position d'un lieu aléatoire, ou de tous (`None`). Un nouveau tirage donne un autre endroit.
fn reroll(dlg: &mut WorldDialog, which: Option<usize>) {
    dlg.seed = dlg.seed.wrapping_add(0x9E37_79B9_7F4A_7C15).max(1);
    let indexes: Vec<usize> = match which {
        Some(i) => vec![i],
        None => (0..dlg.areas.len()).collect(),
    };
    for i in indexes {
        if !is_random_area(&dlg.areas, i) {
            continue;
        }
        // Chaque zone a sa propre graine : deux lieux aléatoires n'arrivent pas au même endroit.
        if let Some(pos) = roll_position(
            &dlg.terrain,
            &dlg.areas,
            i,
            dlg.seed ^ (i as u64 + 1).wrapping_mul(0xD1B5_4A32_D192_ED03),
        ) {
            // Éloigne aussi des lieux aléatoires déjà tirés.
            let too_close = dlg
                .rolled
                .iter()
                .any(|(j, p)| *j != i && (p.0 - pos.0).pow(2) + (p.1 - pos.1).pow(2) < 45 * 45);
            if !too_close {
                dlg.rolled.insert(i, pos);
            }
        }
    }
}

impl std::fmt::Debug for WorldDialog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorldDialog")
            .field("areas", &self.areas.len())
            .finish()
    }
}

#[derive(Debug, Default)]
pub(crate) struct WorldUi {
    pub maps_txt: Option<MapsTxtDialog>,
    pub world: Option<WorldDialog>,
}

impl MapperApp {
    pub(crate) fn world_windows(&mut self, ctx: &egui::Context) {
        self.maps_txt_window(ctx);
    }
}
