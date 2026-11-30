//! Outil « Pièce » : construit deux murs du fond en L, d'après les enchaînements de pièces observés dans toutes les cartes,
//! et un sol d'une famille de tuiles choisie. Les statistiques viennent de l'analyse de toutes les cartes.

use crate::app::MapperApp;
use crate::i18n::t;
use eframe::egui::{self, Color32, Pos2, Rect, Stroke};
use fo_core::Fid;
use fo_core::build::{Counts, fill_tiles, floor_squares, interior_squares, place_plan};
use fo_core::map::{TileLayer, word};
use fo_core::pattern::{CapturedObject, CapturedTile, Pattern, PatternVariant};
use fo_core::room::{
    DecorOptions, RoomPlan, StyleModel, WallSet, plan_building, plan_room, plan_stairs,
    stair_destination,
};
use fo_core::tile_stats::{families, family_of};
use fo_core::{MapObject, geom};
use std::sync::Arc;

/// Ce qu'une construction a posé, pour l'enregistrer comme motif de la bibliothèque.
mod panel;
mod place;

#[derive(Clone)]
struct LastBuild {
    anchor: u32,
    objects: Vec<CapturedObject>,
    floor: Vec<CapturedTile>,
    roof: Vec<CapturedTile>,
}

pub(crate) struct RoomState {
    pub style: String,
    /// Longueur du mur de droite (le long des lignes) et du mur de gauche (le long des colonnes), en hexagones.
    pub rows: i32,
    pub cols: i32,
    pub floor: bool,
    pub family: String,
    pub auto_floor: bool,
    pub auto_roof: bool,
    pub edit_shell: Option<fo_core::construction::Shell>,
    pub door_target: Option<u32>,
    pub picking_door: bool,
    pub palette_thumbs: std::collections::HashMap<String, egui::TextureHandle>,
    pub palette_open: bool,
    /// Poser des sources lumineuses.
    pub lights: bool,
    /// Tailles de pièce variées dans un bâtiment.
    pub vary: bool,
    /// Ajouter un étage au-dessus (avec des escaliers).
    pub second_floor: bool,
    /// Graine des constructions : l'aperçu et la pose utilisent la même tant qu'on n'en demande pas une autre
    /// (bouton du panneau, boutons précédent / suivant de la souris).
    pub seed: u64,
    /// Graines déjà essayées et position de la graine courante, pour revenir en arrière.
    seeds: Vec<u64>,
    seed_at: usize,
    /// Nombre de pièces du bâtiment en largeur et en profondeur (1 × 1 : une seule pièce).
    pub nx: i32,
    pub ny: i32,
    /// Nom proposé pour enregistrer la dernière construction comme motif.
    pub pattern_name: String,
    /// Dernière construction : de quoi l'enregistrer comme motif.
    last: Option<LastBuild>,
    /// Construire aussi les murs de devant.
    pub front: bool,
    /// Poser un toit.
    pub roof: bool,
    pub roof_family: String,
    /// Nombre de fenêtres à poser dans les murs.
    pub windows: i32,
    /// Poser une porte dans un mur.
    pub door: bool,
    /// Nombre d'objets de mobilier à poser contre les murs.
    pub furniture: i32,
    /// Type de pièce (indice dans `StyleModel::kinds`) ; `None` : ensemble cohérent choisi selon la graine.
    pub kind: Option<usize>,
    styles: Vec<WallSet>,
    /// Nombre de cartes de l'analyse pour laquelle `styles` a été calculé (0 : pas encore).
    styles_for: usize,
    model: Option<(String, Arc<StyleModel>)>,
}

impl RoomState {
    /// Graine précédente de l'historique (sans effet sur la première).
    pub(crate) fn previous_seed(&mut self) {
        if self.seed_at > 0 {
            self.seed_at -= 1;
            self.seed = self.seeds[self.seed_at];
        }
    }

    /// Graine suivante de l'historique, ou une nouvelle si on est au bout.
    pub(crate) fn next_seed(&mut self) {
        if self.seed_at + 1 < self.seeds.len() {
            self.seed_at += 1;
        } else {
            let fresh = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(7, |d| d.as_nanos() as u64)
                | 1;
            self.seeds.push(fresh);
            self.seed_at = self.seeds.len() - 1;
        }
        self.seed = self.seeds[self.seed_at];
    }

    /// Styles de murs utilisables (après l'analyse de toutes les cartes).
    pub(crate) fn styles(&self) -> &[WallSet] {
        &self.styles
    }
}

impl Default for RoomState {
    fn default() -> Self {
        Self {
            style: String::new(),
            rows: 12,
            cols: 12,
            vary: false,
            second_floor: false,
            seed: 1,
            seeds: vec![1],
            seed_at: 0,
            nx: 1,
            ny: 1,
            pattern_name: String::new(),
            last: None,
            floor: true,
            family: String::new(),
            auto_floor: true,
            auto_roof: true,
            edit_shell: None,
            door_target: None,
            picking_door: false,
            palette_thumbs: Default::default(),
            palette_open: false,
            door: true,
            furniture: 6,
            kind: None,
            lights: true,
            front: false,
            roof: false,
            roof_family: String::new(),
            windows: 2,
            styles: Vec::new(),
            styles_for: 0,
            model: None,
        }
    }
}

/// Largeur visible d'une pièce de mur : pixels opaques divisés par le nombre de lignes qui en contiennent. Un dessin de 32 px de large
/// mais surtout transparent compte pour peu, ce que la largeur du fichier ne dit pas.
pub(crate) fn visible_width(art: &fo_core::ArtLibrary, fid: u32) -> Option<u32> {
    let (_, sprite) = art.object_sprite(Fid(fid), 0, 0)?;
    let opaque = sprite.rgba.chunks_exact(4).filter(|p| p[3] > 0).count() as u32;
    let rows = (0..sprite.height as usize)
        .filter(|&y| {
            sprite.rgba[y * sprite.width as usize * 4..(y + 1) * sprite.width as usize * 4]
                .chunks_exact(4)
                .any(|p| p[3] > 0)
        })
        .count() as u32;
    (rows > 0).then(|| opaque / rows)
}

/// Hexagone de colonne et de ligne paires le plus proche en arrière : les pièces s'alignent ainsi sur les cases de sol (2 × 2 hexagones),
/// et la disposition (murs, mobilier) ne change pas quand on déplace la souris.
pub(crate) fn snap_corner(hex: u32) -> u32 {
    let (c, r) = geom::hex_col_row(hex);
    (r & !1) * geom::HEX_GRID_WIDTH + (c & !1)
}

impl MapperApp {
    fn wall_names(&self) -> Option<Arc<Vec<String>>> {
        self.game
            .as_ref()
            .map(|g| g.data.list("art/walls/walls.lst"))
    }

    /// Met à jour la liste des styles et le modèle du style choisi.
    pub(crate) fn refresh_room_models(&mut self) {
        let Some(res) = self.analysis.result.as_ref() else {
            return;
        };
        let Some(names) = self.wall_names() else {
            return;
        };
        let analysis_id = Arc::as_ptr(&res.walls) as usize;
        if self.edit.room.styles_for != analysis_id {
            // Seuls les ensembles qui permettent une pièce complète de taille moyenne (enchaînements confirmés par les
            // cartes) sont proposés ; les pièces invisibles de blocage (« block ») sont écartées.
            let walls = res.walls.clone();
            let art = self.game.as_ref().map(|g| g.art.clone());
            self.edit.room.styles = walls
                .sets(&names)
                .into_iter()
                .filter(|s| !s.label.starts_with("block"))
                .filter(|s| {
                    let members = s.members.clone();
                    let mut model = walls.model(&|f| members.contains(&f)).strong_only();
                    if let Some(art) = &art {
                        model.set_widths(&|f| visible_width(art, f));
                    }
                    // Les quatre parités possibles du coin (colonne et ligne paires ou impaires).
                    [(100, 50), (100, 51), (101, 50), (101, 51)]
                        .iter()
                        .all(|&(row, col)| {
                            let plan = plan_room(&model, row * 200 + col, 8, 8);
                            !plan.short && !plan.walls.is_empty()
                        })
                })
                .collect();
            self.edit.room.styles_for = analysis_id;
            self.edit.room.model = None;
            self.edit.room.palette_thumbs.clear();
            if !self
                .edit
                .room
                .styles
                .iter()
                .any(|s| s.label == self.edit.room.style)
            {
                // Une ancienne sélection VB/VCN appartient désormais au style
                // complet d'Abri ; conserver ce matériau après le regroupement.
                let fid = names
                    .iter()
                    .position(|name| {
                        name.trim()
                            .trim_end_matches(".frm")
                            .trim_end_matches(".FRM")
                            .eq_ignore_ascii_case(&self.edit.room.style)
                    })
                    .map(|id| 0x0300_0000 | id as u32);
                self.edit.room.style = self
                    .edit
                    .room
                    .styles
                    .iter()
                    .find(|s| fid.is_some_and(|f| s.members.contains(&f)))
                    .or_else(|| self.edit.room.styles.first())
                    .map(|s| s.label.clone())
                    .unwrap_or_default();
            }
        }
        let wanted = self.edit.room.style.clone();
        if self
            .edit
            .room
            .model
            .as_ref()
            .is_none_or(|(s, _)| *s != wanted)
            && !wanted.is_empty()
        {
            if let Some(set) = self.edit.room.styles.iter().find(|s| s.label == wanted) {
                let members = set.members.clone();
                let mut model = res.walls.model(&|fid| members.contains(&fid)).strong_only();
                if let Some(g) = &self.game {
                    model.set_widths(&|fid| visible_width(&g.art, fid));
                }
                self.edit.room.model = Some((wanted, Arc::new(model)));
            }
        }
        if self.edit.room.auto_floor {
            self.room_floor_ids();
        }
        if self.edit.room.auto_roof {
            self.room_roof_ids();
        }
    }

    /// Capture d'écran : pose une pièce près du point de départ du joueur et recentre la vue dessus.
    #[cfg(feature = "dev-tools")]
    pub(crate) fn shot_place_room(&mut self, style: &str) {
        self.refresh_room_models();
        // `#n` : le n-ième style de la liste ; sinon le nom du style ; vide : le style par défaut.
        if let Some(i) = style
            .strip_prefix('#')
            .and_then(|n| n.parse::<usize>().ok())
        {
            if let Some(s) = self.edit.room.styles.get(i) {
                self.edit.room.style = s.label.clone();
            }
        } else if !style.is_empty() {
            self.edit.room.style = style.to_string();
        }
        self.refresh_room_models();
        self.edit.room.roof = std::env::var_os("FO_SHOT_NOROOF").is_none();
        self.edit.room.front = true;
        // Essai d'enregistrement du motif (FO_SHOT_KEEP=<nom>, avec FO_SELFTEST_WRITE_OK=1 sur un dossier jetable).
        let keep = std::env::var("FO_SHOT_KEEP")
            .ok()
            .filter(|_| std::env::var_os("FO_SELFTEST_WRITE_OK").is_some());
        self.edit.room.vary = std::env::var_os("FO_SHOT_VARY").is_some();
        self.edit.room.second_floor = std::env::var_os("FO_SHOT_FLOORS").is_some();
        if let Some((a, b)) = std::env::var("FO_SHOT_BUILD").ok().and_then(|v| {
            v.split_once('x')
                .map(|(a, b)| (a.to_string(), b.to_string()))
        }) {
            self.edit.room.nx = a.parse().unwrap_or(1);
            self.edit.room.ny = b.parse().unwrap_or(1);
            self.edit.room.cols = 7;
            self.edit.room.rows = 6;
        }
        // FO_SHOT_ROOM_SIZE=<colonnes>x<lignes> : taille de la pièce (mur de gauche x mur de droite).
        if let Some((a, b)) = std::env::var("FO_SHOT_ROOM_SIZE").ok().and_then(|v| v.split_once('x').map(|(a, b)| (a.to_string(), b.to_string()))) {
            self.edit.room.cols = a.parse().unwrap_or(8);
            self.edit.room.rows = b.parse().unwrap_or(8);
        }
        if let Some(k) = std::env::var("FO_SHOT_KIND")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
        {
            self.edit.room.kind = Some(k);
        }
        let Some(cur) = &self.current else { return };
        let start = cur.map.header.player_tile.max(0) as u32;
        let (c, r) = geom::hex_col_row(start);
        let corner = (r.saturating_sub(10)) * geom::HEX_GRID_WIDTH + c.saturating_sub(5);
        let corner = snap_corner(corner);
        self.place_room(corner);
        eprintln!("SHOT {}", self.status);
        if std::env::var_os("FO_SHOT_UPPER").is_some() {
            if let Some(cur) = self.current.as_ref() {
                eprintln!(
                    "SHOT objets étage 1: {}, escaliers: {:?}",
                    cur.map.objects[1].len(),
                    cur.map
                        .objects
                        .iter()
                        .enumerate()
                        .flat_map(|(e, l)| l
                            .iter()
                            .filter(|o| o.subtype == fo_core::formats::scenery_kind::STAIRS
                                && o.tile() >= 0)
                            .map(move |o| (e, o.tile(), o.extra.clone())))
                        .collect::<Vec<_>>()
                );
            }
            self.elevation = 1;
            self.rebuild_scene(1);
        }
        if let Some(name) = keep {
            self.edit.room.pattern_name = name;
            self.keep_last_build_as_pattern();
            eprintln!("KEEP {}", self.status);
        }
        let span = (self.edit.room.ny.max(1) as u32) * (self.edit.room.rows as u32 + 1) / 2;
        let (x, y) = geom::hex_to_screen(
            corner
                + (6 + span) * geom::HEX_GRID_WIDTH
                + self.edit.room.nx.max(1) as u32 * self.edit.room.cols as u32 / 2,
        );
        self.camera.center = Pos2::new(x as f32, y as f32);
        self.camera.zoom = 1.0;
        self.needs_fit = false;
    }

    /// Nom d'un type de pièce : les trois meubles les plus courants (noms du jeu, sans doublon).
    fn kind_label(&self, model: &StyleModel, kind: &fo_core::room::RoomKind) -> String {
        let mut members: Vec<(u32, u32)> = kind
            .members
            .iter()
            .map(|&f| (f, model.furniture_weight(f)))
            .collect();
        members.sort_by_key(|&(f, w)| (std::cmp::Reverse(w), f));
        let mut names: Vec<String> = Vec::new();
        for (f, _) in members {
            let name = model
                .pid_of(f)
                .and_then(|pid| self.proto_name(pid))
                .unwrap_or_default();
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
            if names.len() == 3 {
                break;
            }
        }
        if names.is_empty() {
            format!("{:08X}", kind.seed)
        } else {
            names.join(", ")
        }
    }

    /// Vérification des nouveaux outils (voir `FO_SHOT_VERIFY`) : les résultats vont sur la sortie d'erreur.
    #[cfg(feature = "dev-tools")]
    pub(crate) fn verify_new_tools(&mut self) {
        let count = |a: &MapperApp| a.current.as_ref().map_or(0, |c| c.map.objects[0].len());
        self.edit.enabled = true;
        self.refresh_room_models();
        let base = count(self);
        // 0. Correction du vérificateur : on injecte des défauts, on corrige, puis on annule.
        self.mutate_as("Essai", |m, _| {
            if let Some(mut o) = m.objects[0].iter().find(|o| o.tile() >= 0).cloned() {
                o.words[fo_core::map::word::TILE] = -5;
                o.words[fo_core::map::word::ID] = m.max_object_id() + 1;
                m.add_object(0, o);
            }
            m.header.player_tile = 99_999;
            true
        });
        self.check.open = true;
        self.run_check();
        let found = self.check.issues.len();
        let n0 = count(self);
        self.fix_check_issues(None);
        eprintln!(
            "VERIFY correction: {found} problème(s) -> {} après ; objets {n0} -> {} ; {}",
            self.check.issues.len(),
            count(self),
            self.status
        );
        self.undo();
        self.run_check();
        eprintln!(
            "VERIFY correction annulée: objets {} ; problèmes revenus {}",
            count(self),
            self.check.issues.len()
        );
        self.check.open = false;
        // 0 bis. Un bâtiment à étage et tailles variées, puis Ctrl+Z : l'élévation créée disparaît aussi.
        {
            self.edit.room.nx = 3;
            self.edit.room.ny = 2;
            self.edit.room.vary = true;
            self.edit.room.second_floor = true;
            let had = self
                .current
                .as_ref()
                .is_some_and(|c| c.map.header.has_elevation(1));
            self.place_room(90 * 200 + 95);
            let (has, upper_objects) = self.current.as_ref().map_or((false, 0), |c| {
                (c.map.header.has_elevation(1), c.map.objects[1].len())
            });
            self.undo();
            let after = self.current.as_ref().map_or((false, 0), |c| {
                (c.map.header.has_elevation(1), c.map.objects[1].len())
            });
            eprintln!(
                "VERIFY étage: avant {had}, après pose {has} ({upper_objects} objets à l'étage), après annulation {after:?}"
            );
            self.edit.room.vary = false;
            self.edit.room.second_floor = false;
        }
        // 1. Un bâtiment 3x2 puis Ctrl+Z.
        self.edit.room.nx = 3;
        self.edit.room.ny = 2;
        self.edit.room.roof = true;
        let tiles_before = self.current.as_ref().map(|c| c.map.tiles[0].clone());
        self.place_room(90 * 200 + 95);
        let built = count(self);
        self.undo();
        let tiles_back = self.current.as_ref().map(|c| c.map.tiles[0].clone()) == tiles_before;
        eprintln!(
            "VERIFY bâtiment: {base} -> {built} objets, après annulation {} (sol et toit restitués : {tiles_back})",
            count(self)
        );
        // 2. Enregistrement (crée la copie .bak), modification, comparaison.
        let saved = self.save_current();
        self.edit.room.nx = 1;
        self.edit.room.ny = 1;
        self.place_room(90 * 200 + 95);
        let saved_again = self.save_current();
        self.diff.open = true;
        self.run_diff();
        eprintln!(
            "VERIFY enregistrements: {saved} {saved_again} ; diff vs enregistrée: {}",
            self.status
        );
        self.diff.against = crate::diff_ui::Against::Backup;
        self.run_diff();
        eprintln!(
            "VERIFY diff vs .bak: {} ({})",
            self.status,
            self.diff.diff_summary()
        );
        self.diff.open = false;
        // 3. Remplacement en masse : tous les objets du prototype le plus répandu → un autre prototype, puis Ctrl+Z.
        let target = self.current.as_ref().and_then(|c| {
            let mut n: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
            for o in &c.map.objects[0] {
                if o.object_type() == Some(fo_core::ObjectType::Scenery) && o.tile() >= 0 {
                    *n.entry(o.pid()).or_default() += 1;
                }
            }
            n.into_iter().max_by_key(|(p, k)| (*k, *p))
        });
        if let (Some((pid, k)), Some(g)) = (target, self.game.as_ref()) {
            let other = g
                .data
                .proto_catalog(fo_core::ObjectType::Scenery)
                .into_iter()
                .find(|e| e.pid != pid && !e.name.is_empty());
            self.edit.place = other.clone();
            self.find.chosen = Some((pid, String::new()));
            self.find.all_elevations = false;
            self.run_find();
            let hits = self.find.hits.len();
            let before = count(self);
            self.replace_hits();
            let left = self
                .current
                .as_ref()
                .map_or(0, |c| c.map.find_objects(pid, Some(0)).len());
            let now = other
                .as_ref()
                .and_then(|o| {
                    self.current
                        .as_ref()
                        .map(|c| c.map.find_objects(o.pid, Some(0)).len())
                })
                .unwrap_or(0);
            self.undo();
            let back = self
                .current
                .as_ref()
                .map_or(0, |c| c.map.find_objects(pid, Some(0)).len());
            eprintln!(
                "VERIFY remplacement: {k} attendus, {hits} trouvés, objets {before} -> {} ; restant de l'ancien {left}, du nouveau {now} ; après annulation ancien {back}",
                count(self)
            );
        }
    }

    pub(crate) fn room_model(&self) -> Option<Arc<StyleModel>> {
        self.edit
            .room
            .model
            .as_ref()
            .map(|(_, m)| m.clone())
            .filter(|m| m.is_usable())
    }

    pub(crate) fn floor_names(&mut self) -> Arc<Vec<String>> {
        if self.edit.tile_names.is_none()
            && let Some(g) = &self.game
        {
            self.edit.tile_names = Some(g.data.list("art/tiles/tiles.lst"));
        }
        self.edit.tile_names.clone().unwrap_or_default()
    }

    pub(crate) fn room_floor_ids(&mut self) -> Vec<u16> {
        let names = self.floor_names();
        if self.edit.room.auto_floor {
            if let Some((family, ids)) = self.room_model().and_then(|m| m.floor_choice(&names)) {
                self.edit.room.family = family;
                ids
            } else {
                self.edit.room.family.clear();
                Vec::new()
            }
        } else {
            families(&names)
                .get(&self.edit.room.family)
                .cloned()
                .unwrap_or_default()
        }
    }

    pub(crate) fn room_roof_ids(&mut self) -> Vec<u16> {
        let names = self.floor_names();
        if self.edit.room.auto_roof {
            if let Some((family, ids)) = self.room_model().and_then(|m| m.roof_choice(&names)) {
                self.edit.room.roof_family = family;
                ids
            } else {
                self.edit.room.roof_family.clear();
                Vec::new()
            }
        } else {
            families(&names)
                .get(&self.edit.room.roof_family)
                .cloned()
                .unwrap_or_default()
        }
    }
}
