//! Génération d'une pièce : les enchaînements de pièces de mur observés dans toutes les cartes servent à construire les
//! deux murs du fond (en L, comme dans le jeu : le mur de gauche suit les colonnes, celui de droite suit les lignes).
//!
//! Une pièce de mur couvre un ou deux hexagones : dans les cartes, la pièce suivante est à 1 ou 2 hexagones. Les pièces d'un
//! même mur alternent selon la parité de leur position ; chaque enchaînement apprend donc le pas (1 ou 2), la parité de la
//! pièce de départ et la pièce suivante.
//!
//! Un ensemble (« style ») regroupe les pièces qui se touchent dans les cartes et partagent le même préfixe de nom d'art.

use crate::formats::ObjectType;
use crate::geom;
use crate::map::Map;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;


mod decor;
mod model;
mod plan;
mod stats;
#[cfg(test)]
mod tests;

pub use plan::{
    join_wall_corners, opening_at, plan_building, plan_room, plan_room_with, plan_stairs,
    plan_wall_run, stair_destination,
};

/// Nombre minimal d'observations pour qu'un enchaînement soit « sûr ».
const MIN_COUNT: u32 = 2;
/// Plus grand écart (en hexagones) entre deux pièces consécutives.
const MAX_STEP: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Axis {
    /// Même ligne, colonne suivante : le mur de gauche.
    Col,
    /// Même colonne, ligne suivante : le mur de droite.
    Row,
}

/// Clé d'un voisinage : pas, parité de la position de la pièce, pièce, pièce suivante.
type Key = (u8, u8, u32, u32);
/// Transitions candidates : (axe, parité, départ) → (pas, arrivée, observations).
type EdgeTable = HashMap<(Axis, u8, u32), Vec<(u8, u32, u32)>>;

/// Objet de décor (porte, mobilier) vu près d'un mur : mur voisin, axe du mur (0 colonnes, 1 lignes), parité de la position du
/// mur (colonne × 2 + ligne), écart en lignes puis en colonnes depuis le mur, FID et orientation de l'objet, porte ou non.
type DecorKey = (u32, u8, u8, i8, i8, u32, u8, bool);

/// Clé d'un décor une fois regroupé par style : axe, parité, écarts, FID, orientation, porte.
type MergedDecorKey = (u32, u8, u8, i8, i8, u32, u8, bool);

/// Distance maximale (en hexagones) entre un objet de décor et le mur qui lui sert de repère.
const DECOR_REACH: i32 = 3;

/// Voisinages de pièces de mur observés dans les cartes.
#[derive(Debug, Default, Clone)]
pub struct WallStats {
    floors: crate::room_floors::RoomFloors,
    col: HashMap<Key, u32>,
    row: HashMap<Key, u32>,
    total: HashMap<u32, u32>,
    /// Identifiant de prototype vu pour chaque pièce (FID).
    pids: HashMap<u32, u32>,
    decor: HashMap<DecorKey, u32>,
    decor_pids: HashMap<u32, u32>,
    doorways: HashMap<Doorway, u32>,
    /// Pièces d'angle vues dans les cartes : (sorte, parité de la colonne, FID) → nombre. La sorte dit où sont les deux voisines :
    /// 3 = plus loin en colonne et en ligne (angle du haut), 1 = moins loin en colonne et plus loin en ligne, 2 = l'inverse, 0 = les deux en arrière.
    corners: HashMap<(u8, u8, u32), u32>,
    /// Pièces de mur qui laissent passer la lumière : (FID, axe 0 colonnes / 1 lignes, parité de la position) → nombre.
    see_thru: HashMap<(u32, u8, u8), u32>,
    /// Décors qui émettent de la lumière : FID → (nombre, prototype).
    lights: HashMap<u32, (u32, u32)>,
    /// Meubles vus à moins de 6 hexagones l'un de l'autre près d'un mur : (FID, FID) triés → nombre.
    pairs: HashMap<(u32, u32), u32>,
    /// Nombre de fois où chaque meuble a été vu près d'un mur, et total.
    furniture_count: HashMap<u32, u32>,
    furniture_total: u32,
    /// Escaliers vus : (monte ?, FID, PID) → nombre. Le sens vient de l'élévation d'arrivée codée dans l'objet.
    stairs: HashMap<(bool, u32, u32), u32>,
    /// Écart (en pixels) entre une source lumineuse et la plus proche du même FID dans la même carte, par FID.
    light_gaps: HashMap<u32, Vec<u16>>,
    /// Réglages de lumière vus : (FID, rayon, intensité) → nombre.
    light_params: HashMap<(u32, i32, i32), u32>,
}


/// Ensemble de pièces de mur qui vont ensemble (même matière).
#[derive(Debug, Clone)]
pub struct WallSet {
    /// Pièce la plus employée.
    pub rep: u32,
    /// Nom d'art de la pièce la plus employée, sans extension.
    pub label: String,
    /// Nombre de pièces posées dans les cartes.
    pub count: u32,
    pub members: Arc<HashSet<u32>>,
}

/// Style d'un mur d'après son nom d'art : les lettres du début, en minuscules (`FEN7000.FRM` → `fen`).
pub fn style_of(name: &str) -> String {
    name.chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect::<String>()
        .to_ascii_lowercase()
}

/// Les préfixes des murs classiques d'Abri décrivent leur rôle, pas des matériaux
/// différents : VA/VB sont les deux axes, VCN les angles, VD les encadrements et
/// VT les jonctions. Les séparer produit des colonnes isolées avec les pièces VB.
fn wall_family(name: &str) -> String {
    let prefix = style_of(name);
    match prefix.as_str() {
        "va" | "vaw" | "vb" | "vcn" | "vd" | "ve" | "vt" | "vtx" | "vx" => {
            "classic_vault".to_string()
        }
        _ => prefix,
    }
}

/// Un objet de décor observé près d'un mur du style : position relative à une pièce du mur (`dr` lignes, `dc` colonnes),
/// côté intérieur de la pièce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decor {
    /// Le dessin du mur d'origine fixe aussi la face sur laquelle poser le décor.
    pub wall: u32,
    /// Axe du mur qui sert de repère.
    pub axis: Axis,
    /// Parité de la position de la pièce de mur (colonne × 2 + ligne).
    pub par: u8,
    pub dr: i8,
    pub dc: i8,
    pub fid: u32,
    pub orient: u8,
    pub door: bool,
    /// Nombre d'observations.
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Doorway {
    axis: Axis,
    col_par: u8,
    fid: u32,
    orient: u8,
    offset: (i32, i32),
    flags: u32,
    /// Position le long du mur, relative à la porte, et FID de chaque panneau.
    walls: Vec<(i8, u32)>,
    frame_walls: Vec<(i8, i8, u32)>,
}

/// Une pièce d'un mur : écart en hexagones depuis le début du mur, et FID.
pub type Piece = (u32, u32);

/// Enchaînements d'un style : pour une pièce et la parité de sa position, (pas, pièce suivante).
#[derive(Debug, Default, Clone)]
pub struct StyleModel {
    floors: BTreeMap<u16, u32>,
    roofs: BTreeMap<u16, u32>,
    strong: HashMap<(Axis, u8, u32), (u8, u32)>,
    /// Enchaînements vus une seule fois : second recours quand il n'y en a pas de plus sûr.
    weak: HashMap<(Axis, u8, u32), (u8, u32)>,
    /// Pièces de départ possibles par axe et parité, de la plus observée à la moins observée.
    starts: HashMap<(Axis, u8), Vec<(u32, u32)>>,
    pids: HashMap<u32, u32>,
    /// Largeur en pixels du dessin de chaque pièce (donnée par l'appelant, qui a accès aux images) ; vide : inconnue.
    widths: HashMap<u32, u32>,
    /// Pièce d'angle par sorte (voir `WallStats::corners`) et parité de la colonne.
    corners: HashMap<(u8, u8), u32>,
    /// Voisine d'une pièce d'angle le long d'un axe : (axe, parité, pièce) → (pas, pièce suivante).
    corner_next: HashMap<(Axis, u8, u32), (u8, u32)>,
    /// Alternatives de raccord et d'angle, conservées pour fermer un contour.
    edges: EdgeTable,
    corner_choices: HashMap<(u8, u8), Vec<(u32, u32)>>,
    decor: Vec<Decor>,
    doorways: Vec<(Doorway, u32)>,
    /// Pièces de mur qui servent de fenêtres dans ce style : (axe, parité, FID, observations).
    windows: Vec<(Axis, u8, u32, u32)>,
    /// Source lumineuse la plus courante dans les cartes et écart habituel entre deux sources, en hexagones.
    light: Option<RoomLight>,
    /// Types de pièce : meubles qui vont ensemble dans ce style.
    kinds: Vec<RoomKind>,
    /// Escaliers appris : pour monter et pour descendre (indépendants du style de murs).
    stairs: Option<StairKinds>,
}

/// Escaliers à poser entre deux étages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StairKinds {
    pub up_fid: u32,
    pub up_pid: u32,
    pub down_fid: u32,
    pub down_pid: u32,
}

/// Type de pièce : un meuble de référence et ceux qui l'accompagnent.
#[derive(Debug, Clone)]
pub struct RoomKind {
    /// Meuble de référence du type (le plus courant du style).
    pub seed: u32,
    pub members: Arc<HashSet<u32>>,
    /// Nombre de meubles posés dans les cartes.
    pub count: u32,
}

/// Source lumineuse que l'on pose dans les pièces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoomLight {
    pub fid: u32,
    /// Écart habituel entre deux sources voisines, en hexagones (de 3 à 8).
    pub spacing: u32,
    /// Rayon et intensité de lumière à donner à l'objet posé (ceux des cartes, pas ceux du prototype).
    pub distance: i32,
    pub intensity: i32,
}


/// Une pièce à poser : les pièces de mur (hexagone, FID), tous les hexagones du rectangle (pour le sol) et `true` si l'un des
/// murs s'arrête avant la longueur demandée faute de données.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RoomPlan {
    pub walls: Vec<(u32, u32)>,
    pub hexes: Vec<u32>,
    pub short: bool,
    /// Portes (posées à la place de pièces de mur) et mobilier.
    pub doors: Vec<Placed>,
    pub furniture: Vec<Placed>,
    /// Sources lumineuses (décors invisibles qui éclairent), en grille dans la pièce.
    pub lights: Vec<Placed>,
    /// Nombre de pièces de mur remplacées par une fenêtre.
    pub windows: usize,
    /// Passages ouverts dans une cloison (pièce de mur retirée) faute de porte connue pour ce mur.
    pub openings: usize,
}

/// Un objet de décor posé : hexagone, FID, orientation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    pub hex: u32,
    pub fid: u32,
    pub orient: u8,
    pub offset: (i32, i32),
    pub flags: Option<u32>,
}

impl Placed {
    fn new(hex: u32, fid: u32, orient: u8) -> Self {
        Self {
            hex,
            fid,
            orient,
            offset: (0, 0),
            flags: None,
        }
    }
}

/// Ce qu'on ajoute aux murs.
#[derive(Debug, Clone, Default)]
pub struct DecorOptions {
    pub door: bool,
    /// Poser des sources lumineuses en grille dans la pièce.
    pub lights: bool,
    /// Tailles de pièce variables dans un bâtiment (couloirs étroits, grandes salles) ; sinon toutes les pièces sont identiques.
    pub vary_sizes: bool,
    /// Graine des tailles de pièce ; `None` : celle de `seed`. Deux étages d'un même bâtiment la partagent pour avoir la même empreinte.
    pub size_seed: Option<u64>,
    /// Type de pièce (indice dans `StyleModel::kinds`) ; `None` choisit un ensemble cohérent selon la graine.
    pub kind: Option<usize>,
    /// Construire aussi les deux murs de devant (les deux autres côtés du rectangle).
    pub front: bool,
    /// Seulement le mur de devant le long des colonnes (côté « bas »), ou seulement celui le long des lignes (côté « droit »).
    pub front_bottom: bool,
    pub front_right: bool,
    /// Une porte dans le mur du fond le long des colonnes / le long des lignes (portes entre deux pièces d'un bâtiment).
    pub door_in_col_wall: bool,
    pub door_in_row_wall: bool,
    /// Nombre de fenêtres voulues.
    pub windows: u32,
    /// Nombre d'objets de mobilier voulus.
    pub furniture: u32,
    pub seed: u64,
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StairPlan {
    pub hex: u32,
    /// Hexagone d'arrivée sur l'étage du haut (en montant) et sur celui du bas (en descendant).
    pub arrive_up: u32,
    pub arrive_down: u32,
    pub kinds: StairKinds,
}

/// Petit générateur pseudo-aléatoire (xorshift) pour des résultats reproductibles avec la même graine.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// Indice tiré au hasard, proportionnellement aux poids.
    fn pick(&mut self, weights: &[u32]) -> Option<usize> {
        let total: u64 = weights.iter().map(|&w| w as u64).sum();
        if total == 0 {
            return None;
        }
        let mut roll = self.next() % total;
        weights.iter().position(|&w| {
            let w = w as u64;
            if roll < w {
                true
            } else {
                roll -= w;
                false
            }
        })
    }
}
