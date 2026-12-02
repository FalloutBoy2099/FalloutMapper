//! Routes continues : au lieu de tirer au hasard une tuile de la famille de route pour chaque case, on choisit pour chacune la tuile dont la
//! terre (le bord de l'asphalte) se trouve du côté où la route s'arrête. Une case entourée de route reçoit de l'asphalte plein ; une case au
//! bord reçoit une tuile de transition dont la terre longe ce bord ; les angles cumulent deux côtés.
//!
//! La terre de chaque tuile est mesurée sur son image : part de pixels bruns dans chacun des quatre quarts du losange (haut-gauche,
//! haut-droit, bas-gauche, bas-droit). Dans la grille des cases carrées, le voisin « ligne − 1 » est en haut à gauche de l'écran,
//! « colonne − 1 » en haut à droite, « colonne + 1 » en bas à gauche et « ligne + 1 » en bas à droite.

use crate::ArtLibrary;
use crate::map::{EMPTY_TILE, Map, TileLayer};
use std::collections::{HashMap, HashSet};

const SIDE: usize = 100;
/// Part de terre (en %) qu'on attend d'un côté qui borde la route.
const EDGE: i32 = 70;
/// Part de terre modérée (en %) attendue dans les quarts touchant un angle rentrant (virage / carrefour).
const INNER_CORNER: i32 = 22;

/// Les tuiles d'une famille de route et la terre qu'elles portent dans chaque quart.
#[derive(Debug, Clone, Default)]
pub struct RoadSet {
    tiles: Vec<(u16, [u8; 4])>,
}

impl RoadSet {
    /// Mesure les tuiles `ids` (famille de route) d'après leurs images.
    pub fn measure(art: &ArtLibrary, ids: &[u16]) -> RoadSet {
        let tiles = ids
            .iter()
            .filter_map(|&id| {
                let sp = art.tile_sprite(id as usize)?;
                Some((id, dirt_by_quarter(&sp.rgba, sp.width as usize, sp.height as usize)))
            })
            .collect();
        RoadSet { tiles }
    }

    /// Construit un jeu de tuiles à partir de mesures déjà faites (essais).
    pub fn from_measures(tiles: Vec<(u16, [u8; 4])>) -> RoadSet {
        RoadSet { tiles }
    }

    /// Une famille qui a de l'asphalte plein et au moins une tuile de bord peut être posée en continu.
    pub fn is_usable(&self) -> bool {
        self.tiles.iter().any(|(_, d)| d.iter().all(|&q| q < 8)) && self.tiles.iter().any(|(_, d)| d.iter().any(|&q| q > 35))
    }

    /// La tuile qui convient à `open` (haut-gauche, haut-droit, bas-gauche, bas-droit : `true` si la route s'arrête de ce côté).
    /// Parmi les meilleures, `roll` départage pour varier l'asphalte.
    pub fn pick(&self, open: [bool; 4], roll: u64) -> Option<u16> {
        let target = open.map(|o| if o { EDGE } else { 0 });
        self.pick_target(target, roll)
    }

    /// Variante générale de `pick` avec une part de terre cible par quart (0 = asphalte plein, ~22 = angle rentrant, ~70 = bord).
    pub fn pick_target(&self, target: [i32; 4], roll: u64) -> Option<u16> {
        let score = |d: &[u8; 4]| -> i32 { (0..4).map(|q| (i32::from(d[q]) - target[q]).abs()).sum() };
        let best = self.tiles.iter().map(|(_, d)| score(d)).min()?;
        // Les cases pleines tolèrent un peu de terre dispersée (fissures) ; les bords demandent la tuile la plus proche.
        let slack = if target == [0; 4] { 14 } else { 6 };
        let near: Vec<u16> = self.tiles.iter().filter(|(_, d)| score(d) <= best + slack).map(|(id, _)| *id).collect();
        near.get((roll % near.len().max(1) as u64) as usize).copied()
    }
}

/// Part de pixels bruns (terre) dans chaque quart de l'image, en pourcents : haut-gauche, haut-droit, bas-gauche, bas-droit.
fn dirt_by_quarter(rgba: &[u8], w: usize, h: usize) -> [u8; 4] {
    let mut q = [(0u32, 0u32); 4];
    for y in 0..h {
        for x in 0..w {
            let p = &rgba[(y * w + x) * 4..(y * w + x) * 4 + 4];
            if p[3] == 0 {
                continue;
            }
            let k = usize::from(x >= w / 2) + 2 * usize::from(y >= h / 2);
            q[k].1 += 1;
            if p[0] > 62 && i32::from(p[0]) - i32::from(p[2]) > 14 {
                q[k].0 += 1;
            }
        }
    }
    q.map(|(d, n)| (d * 100 / n.max(1)).min(100) as u8)
}

/// Les tronçons de route d'un seul tenant (cases voisines par un côté ou un coin), chacun trié.
pub fn components(squares: &[usize]) -> Vec<Vec<usize>> {
    let set: HashSet<usize> = squares.iter().copied().collect();
    let mut seen: HashSet<usize> = HashSet::new();
    let mut sorted: Vec<usize> = set.iter().copied().collect();
    sorted.sort_unstable();
    let mut out = Vec::new();
    for &start in &sorted {
        if !seen.insert(start) {
            continue;
        }
        let mut part = vec![start];
        let mut i = 0;
        while i < part.len() {
            let (c, r) = ((part[i] % SIDE) as i32, (part[i] / SIDE) as i32);
            i += 1;
            for (dc, dr) in D8 {
                let (nc, nr) = (c + dc, r + dr);
                if (0..SIDE as i32).contains(&nc) && (0..SIDE as i32).contains(&nr) {
                    let n = nr as usize * SIDE + nc as usize;
                    if set.contains(&n) && seen.insert(n) {
                        part.push(n);
                    }
                }
            }
        }
        part.sort_unstable();
        out.push(part);
    }
    out
}

/// Cibles de terre par quart de losange pour `sq` : les 4 côtés cardinaux ouverts demandent `EDGE`,
/// et un angle rentrant (diagonale ouverte entre deux côtés routiers adjacents) demande `INNER_CORNER`
/// pour adoucir les virages et carrefours.
fn dirt_target(roads: &HashSet<usize>, sq: usize) -> [i32; 4] {
    let (c, r) = (sq % SIDE, sq / SIDE);
    let has = |dc: i32, dr: i32| {
        let (nc, nr) = (c as i32 + dc, r as i32 + dr);
        (0..SIDE as i32).contains(&nc)
            && (0..SIDE as i32).contains(&nr)
            && roads.contains(&(nr as usize * SIDE + nc as usize))
    };
    let (n, w, e, s) = (has(0, -1), has(-1, 0), has(1, 0), has(0, 1));
    let mut target = [
        if !n { EDGE } else { 0 },
        if !w { EDGE } else { 0 },
        if !e { EDGE } else { 0 },
        if !s { EDGE } else { 0 },
    ];
    // Angles rentrants : deux côtés adjacents sont de la route, mais la diagonale entre eux est de la terre.
    if n && w && !has(-1, -1) {
        target[0] = target[0].max(INNER_CORNER);
        target[1] = target[1].max(INNER_CORNER);
    }
    if n && e && !has(1, -1) {
        target[0] = target[0].max(INNER_CORNER);
        target[2] = target[2].max(INNER_CORNER);
    }
    if s && w && !has(-1, 1) {
        target[1] = target[1].max(INNER_CORNER);
        target[3] = target[3].max(INNER_CORNER);
    }
    if s && e && !has(1, 1) {
        target[2] = target[2].max(INNER_CORNER);
        target[3] = target[3].max(INNER_CORNER);
    }
    target
}

/// Lisse l'empreinte d'une route en supprimant les pincements purement diagonaux (marches d'escalier)
/// et les encoches de 1 case, hors `except` (emprises des bâtiments).
pub fn smooth_road_squares(squares: &[usize], except: &HashSet<usize>) -> Vec<usize> {
    let mut set: HashSet<usize> = squares.iter().copied().filter(|&s| s < SIDE * SIDE).collect();
    for _ in 0..3 {
        let mut add = Vec::new();
        let current: Vec<usize> = set.iter().copied().collect();
        for sq in current {
            let (c, r) = ((sq % SIDE) as i32, (sq / SIDE) as i32);
            // 1. Pincement diagonal : deux cases de route se touchent uniquement en diagonale → on comble un pont orthogonal.
            for (dc, dr) in [(1i32, 1i32), (1, -1)] {
                let (nc, nr) = (c + dc, r + dr);
                if !(0..SIDE as i32).contains(&nc) || !(0..SIDE as i32).contains(&nr) {
                    continue;
                }
                let diag = nr as usize * SIDE + nc as usize;
                if !set.contains(&diag) {
                    continue;
                }
                let a = r as usize * SIDE + nc as usize;
                let b = nr as usize * SIDE + c as usize;
                if !set.contains(&a) && !set.contains(&b) {
                    if !except.contains(&a) {
                        add.push(a);
                    } else if !except.contains(&b) {
                        add.push(b);
                    }
                }
            }
        }
        // 2. Comble les encoches (case libre entourée de route sur >= 3 côtés cardinaux).
        let candidates: HashSet<usize> = set
            .iter()
            .flat_map(|&s| {
                let (c, r) = ((s % SIDE) as i32, (s / SIDE) as i32);
                [(-1, 0), (1, 0), (0, -1), (0, 1)]
                    .into_iter()
                    .filter_map(move |(dc, dr)| {
                        let (nc, nr) = (c + dc, r + dr);
                        ((0..SIDE as i32).contains(&nc) && (0..SIDE as i32).contains(&nr))
                            .then_some(nr as usize * SIDE + nc as usize)
                    })
            })
            .filter(|c| !set.contains(c) && !except.contains(c))
            .collect();
        for c_sq in candidates {
            let (c, r) = ((c_sq % SIDE) as i32, (c_sq / SIDE) as i32);
            let n = [(-1, 0), (1, 0), (0, -1), (0, 1)]
                .into_iter()
                .filter(|&(dc, dr)| {
                    let (nc, nr) = (c + dc, r + dr);
                    (0..SIDE as i32).contains(&nc)
                        && (0..SIDE as i32).contains(&nr)
                        && set.contains(&(nr as usize * SIDE + nc as usize))
                })
                .count();
            if n >= 3 {
                add.push(c_sq);
            }
        }
        if add.is_empty() {
            break;
        }
        set.extend(add);
    }
    let mut out: Vec<usize> = set.into_iter().collect();
    out.sort_unstable();
    out
}

/// Pose les tuiles de `set` sur `squares` (la route) : asphalte plein au milieu, tuiles de bord là où la route s'arrête,
/// et transitions adoucies dans les angles rentrants. Renvoie le nombre de cases posées.
pub fn paint_roads(map: &mut Map, elevation: usize, squares: &[usize], set: &RoadSet, seed: u64) -> usize {
    let roads: HashSet<usize> = squares.iter().copied().collect();
    let mut state = seed | 1;
    let mut roll = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut ordered: Vec<usize> = roads.iter().copied().collect();
    ordered.sort_unstable();
    let mut placed = 0;
    for sq in ordered {
        if let Some(id) = set.pick_target(dirt_target(&roads, sq), roll())
            && map.set_tile(elevation, sq, TileLayer::Floor, id)
        {
            placed += 1;
        }
    }
    placed
}

/// Les huit voisins d'une case (colonne, ligne), dans l'ordre : le voisin opposé de `d` est `7 - d`.
const D8: [(i32, i32); 8] = [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)];
/// « Hors de la famille » : une autre famille de tuiles, une case vide.
const OUT: u16 = 0;

/// Ce que les cartes du jeu enseignent sur l'agencement d'une famille de tuiles : pour chaque tuile et chacun des huit côtés, combien
/// de fois chaque tuile de la même famille (ou le « dehors ») s'y trouve. Une route se pose ensuite en ne gardant que des voisinages vus.
#[derive(Debug, Default, Clone)]
pub struct RoadModel {
    adj: HashMap<(u8, u16, u16), u32>,
    total: HashMap<u16, u32>,
    /// Combien de fois chaque tuile se trouve sur l'axe de la route (`true`) ou sur son flanc (`false`).
    spine: HashMap<(u16, bool), u32>,
}

/// Éloignement de chaque case de `inside` du bord de la zone (1 sur le bord, jusqu'à `CAP`), 0 hors de la zone ; l'axe de la route est
/// l'ensemble des cases au moins aussi éloignées du bord que leurs huit voisines.
const CAP: i32 = 6;
fn depths(inside: &dyn Fn(i32, i32) -> bool, cells: &[(i32, i32)]) -> HashMap<(i32, i32), i32> {
    cells
        .iter()
        .map(|&(c, r)| {
            let d = (1..=CAP).find(|&k| (-k..=k).any(|i| [(i, -k), (i, k), (-k, i), (k, i)].iter().any(|&(dc, dr)| !inside(c + dc, r + dr)))).unwrap_or(CAP + 1);
            ((c, r), d)
        })
        .collect()
}

fn on_spine(depth: &HashMap<(i32, i32), i32>, c: i32, r: i32) -> bool {
    let d = depth[&(c, r)];
    if !D8.iter().all(|&(dc, dr)| depth.get(&(c + dc, r + dr)).copied().unwrap_or(0) <= d) {
        return false;
    }
    // Route de largeur paire : deux rangées se partagent l'axe ; on n'en garde qu'une (la même tout le long), pour que la ligne se suive.
    let same = |dc: i32, dr: i32| depth.get(&(c + dc, r + dr)).copied() == Some(d);
    let equal = [(-1, 0), (1, 0), (0, -1), (0, 1)].into_iter().filter(|&(dc, dr)| same(dc, dr)).count();
    if equal == 3 {
        // Le partenaire est le voisin égal qui n'a pas d'opposé égal.
        let partner = if same(-1, 0) && same(1, 0) {
            if same(0, -1) { (0, -1) } else { (0, 1) }
        } else if same(-1, 0) {
            (-1, 0)
        } else {
            (1, 0)
        };
        return (r + partner.1) * SIDE as i32 + c + partner.0 > r * SIDE as i32 + c;
    }
    true
}

impl RoadModel {
    /// Compte les voisinages de `map` ; `fam[id]` est le numéro (non nul) de la famille de la tuile `id`, 0 si elle n'en a pas.
    pub fn add_map(&mut self, map: &Map, fam: &[u16], wanted: &[bool]) {
        for e in 0..crate::map::ELEVATION_COUNT {
            let Some(tiles) = map.tiles[e].as_ref() else { continue };
            let family = |sq: usize| -> u16 {
                tiles.get(sq).map_or(0, |t| {
                    let v = t.floor;
                    if v == EMPTY_TILE || v <= 1 { 0 } else { fam.get(v as usize).copied().unwrap_or(0) }
                })
            };
            for sq in 0..SIDE * SIDE {
                let f = family(sq);
                if f == 0 || !wanted.get(f as usize).copied().unwrap_or(false) {
                    continue;
                }
                let a = tiles[sq].floor;
                *self.total.entry(a).or_default() += 1;
                let (c, r) = ((sq % SIDE) as i32, (sq / SIDE) as i32);
                for (d, (dc, dr)) in D8.iter().enumerate() {
                    let (nc, nr) = (c + dc, r + dr);
                    if !(0..SIDE as i32).contains(&nc) || !(0..SIDE as i32).contains(&nr) {
                        continue;
                    }
                    let n = nr as usize * SIDE + nc as usize;
                    let b = if family(n) == f { tiles[n].floor } else { OUT };
                    *self.adj.entry((d as u8, a, b)).or_default() += 1;
                }
            }
            // Axe ou flanc : calculé par famille, sur les cases de cette famille seulement.
            let cells: Vec<(i32, i32)> = (0..SIDE * SIDE).filter(|&sq| { let f = family(sq); f != 0 && wanted.get(f as usize).copied().unwrap_or(false) }).map(|sq| ((sq % SIDE) as i32, (sq / SIDE) as i32)).collect();
            if cells.is_empty() {
                continue;
            }
            let fam_at = |c: i32, r: i32| if (0..SIDE as i32).contains(&c) && (0..SIDE as i32).contains(&r) { family(r as usize * SIDE + c as usize) } else { 0 };
            let mut by_family: HashMap<u16, Vec<(i32, i32)>> = HashMap::new();
            for &(c, r) in &cells {
                by_family.entry(fam_at(c, r)).or_default().push((c, r));
            }
            for (f, group) in by_family {
                let depth = depths(&|c, r| fam_at(c, r) == f, &group);
                for &(c, r) in &group {
                    let a = tiles[r as usize * SIDE + c as usize].floor;
                    *self.spine.entry((a, on_spine(&depth, c, r))).or_default() += 1;
                }
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.total.is_empty()
    }

    /// Pose sur `squares` des tuiles de `ids` en suivant les voisinages observés (bords, angles, lignes centrales…) : chaque case garde
    /// seulement les tuiles compatibles avec ses voisines, jusqu'à ce qu'il n'en reste qu'une. Renvoie `false` (sans rien poser) si les
    /// cartes ne permettent pas cette forme de route.
    pub fn paint(&self, map: &mut Map, elevation: usize, squares: &[usize], ids: &[u16], seed: u64) -> bool {
        let mut tiles: Vec<u16> = ids.iter().copied().filter(|id| self.total.contains_key(id)).collect();
        tiles.sort_unstable();
        tiles.dedup();
        tiles.sort_by_key(|id| std::cmp::Reverse(self.total[id]));
        tiles.truncate(128);
        if tiles.is_empty() || squares.is_empty() {
            return false;
        }
        let mut cells: Vec<usize> = squares.iter().copied().filter(|&s| s < SIDE * SIDE).collect();
        cells.sort_unstable();
        cells.dedup();
        let index: HashMap<usize, usize> = cells.iter().enumerate().map(|(i, &s)| (s, i)).collect();
        let nb: Vec<[Option<usize>; 8]> = cells
            .iter()
            .map(|&s| {
                let (c, r) = ((s % SIDE) as i32, (s / SIDE) as i32);
                std::array::from_fn(|d| {
                    let (nc, nr) = (c + D8[d].0, r + D8[d].1);
                    ((0..SIDE as i32).contains(&nc) && (0..SIDE as i32).contains(&nr)).then(|| index.get(&(nr as usize * SIDE + nc as usize)).copied()).flatten()
                })
            })
            .collect();
        let pos: HashMap<u16, usize> = tiles.iter().enumerate().map(|(i, &t)| (t, i)).collect();
        let all: u128 = if tiles.len() == 128 { u128::MAX } else { (1u128 << tiles.len()) - 1 };
        let mut state = seed | 1;
        let mut roll = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        // Tuiles de ligne centrale : presque toujours sur l'axe, et se répétant le long des colonnes (`true`) ou des lignes (`false`).
        let line_axis: Vec<Option<bool>> = tiles
            .iter()
            .map(|&t| {
                let total = self.total[&t];
                let (ee, ss) = (self.adj.get(&(4, t, t)).copied().unwrap_or(0), self.adj.get(&(6, t, t)).copied().unwrap_or(0));
                // Un bord de trottoir touche toujours le dehors ; une ligne centrale presque jamais, et ne se répète que dans un sens.
                let touching: u32 = [1u8, 3, 4, 6].iter().map(|&d| self.adj.get(&(d, t, OUT)).copied().unwrap_or(0)).sum();
                
                (total >= 20 && touching * 10 < total * 3 && (ee >= ss * 2 || ss >= ee * 2) && ee.max(ss) >= total / 4).then_some(ee > ss)
            })
            .collect();
        let bits = |axis: Option<bool>| line_axis.iter().enumerate().filter(|(_, a)| **a == axis && axis.is_some()).fold(0u128, |m, (i, _)| m | 1u128 << i);
        let (col_lines, row_lines) = (bits(Some(true)), bits(Some(false)));
        let any_lines = col_lines | row_lines;
        // Tuiles de bord (trottoir, terre) : elles touchent presque toujours le dehors ; jamais au milieu d'un carrefour ou d'une chaussée.
        let edge_tiles: u128 = tiles
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                let touching: u32 = [1u8, 3, 4, 6].iter().map(|&d| self.adj.get(&(d, **t, OUT)).copied().unwrap_or(0)).sum();
                touching * 10 >= self.total[*t] * 6
            })
            .fold(0u128, |m, (i, _)| m | 1u128 << i);
        // D'abord avec la ligne centrale continue le long de chaque tronçon droit, puis, si les cartes ne le permettent pas, sans cette règle.
        for (force, (thr, rel)) in [true, false].into_iter().flat_map(|f| [(3u32, 0.12f64), (3, 0.04), (2, 0.0), (1, 0.0)].into_iter().map(move |t| (f, t))) {
            if force && any_lines == 0 {
                continue;
            }
            let mut mask = vec![[0u128; 8]; tiles.len()];
            let mut outside = vec![[false; 8]; tiles.len()];
            for (&(d, a, b), &n) in &self.adj {
                // Un voisinage doit être vu `thr` fois et représenter une part notable des emplacements de la tuile (sinon un bord de
                // trottoir se retrouverait au milieu de la route parce qu'il touche parfois de l'asphalte ailleurs).
                if n < thr || f64::from(n) < rel * f64::from(self.total.get(&a).copied().unwrap_or(0)) {
                    continue;
                }
                let Some(&ia) = pos.get(&a) else { continue };
                if b == OUT {
                    outside[ia][d as usize] = true;
                } else if let Some(&ib) = pos.get(&b) {
                    mask[ia][d as usize] |= 1u128 << ib;
                }
            }
            // Un côté qui donne sur le dehors n'admet que les tuiles vues au bord de leur famille de ce côté ; l'axe de la route
            // n'admet que les tuiles vues sur un axe (lignes centrales), et son flanc que celles vues sur un flanc.
            let cell_set: HashSet<(i32, i32)> = cells.iter().map(|&s| ((s % SIDE) as i32, (s / SIDE) as i32)).collect();
            let coords: Vec<(i32, i32)> = cells.iter().map(|&s| ((s % SIDE) as i32, (s / SIDE) as i32)).collect();
            let depth = depths(&|c, r| cell_set.contains(&(c, r)), &coords);
            let mut start = vec![all; cells.len()];
            for (i, dom) in start.iter_mut().enumerate() {
                if nb[i].iter().all(|n| n.is_some()) {
                    *dom &= !edge_tiles;
                }
                let axis = on_spine(&depth, coords[i].0, coords[i].1);
                if force {
                    let flag = |dc: i32, dr: i32| depth.contains_key(&(coords[i].0 + dc, coords[i].1 + dr)) && on_spine(&depth, coords[i].0 + dc, coords[i].1 + dr);
                    // Seul l'intérieur d'un tronçon droit porte la ligne (les deux voisines de l'axe sont aussi sur l'axe) ; les bouts,
                    // les carrefours et les marches d'escalier n'en ont pas.
                    let (c0, r0) = coords[i];
                    let spine_at = |c: i32, r: i32| depth.contains_key(&(c, r)) && on_spine(&depth, c, r);
                    let crossing = |c: i32, r: i32| spine_at(c, r) && (spine_at(c - 1, r) || spine_at(c + 1, r)) && (spine_at(c, r - 1) || spine_at(c, r + 1));
                    // Le carré du carrefour a la largeur de la rue qui croise : la ligne s'arrête à son bord, pas avant.
                    let near_crossing = (-3..=3).any(|dr| (-3..=3).any(|dc| crossing(c0 + dc, r0 + dr) && dc.abs().max(dr.abs()) < depth[&(c0 + dc, r0 + dr)]));
                    let (run_col, run_row) = (flag(-1, 0) && flag(1, 0) && !near_crossing, flag(0, -1) && flag(0, 1) && !near_crossing);
                    if axis && depth[&coords[i]] >= 2 && run_col != run_row {
                        let lines = if run_col { col_lines } else { row_lines };
                        *dom &= if lines != 0 { lines } else { !any_lines };
                    } else {
                        *dom &= !any_lines;
                    }
                }
                for (ia, out) in outside.iter().enumerate() {
                    let seen = self.spine.get(&(tiles[ia], axis)).copied().unwrap_or(0) >= thr;
                    if !seen || (0..8).any(|d| nb[i][d].is_none() && !out[d]) {
                        *dom &= !(1u128 << ia);
                    }
                }
            }
            for _attempt in 0..12 {
                let Some(dom) = solve(&start, &nb, &mask, &tiles, &self.total, &mut roll) else { continue };
                for (i, &sq) in cells.iter().enumerate() {
                    let t = tiles[dom[i].trailing_zeros() as usize];
                    map.set_tile(elevation, sq, TileLayer::Floor, t);
                }
                return true;
            }
        }
        false
    }
}

/// Réduit les possibilités de chaque case jusqu'à une seule tuile (la plus fréquente est la plus probable), en propageant les voisinages.
fn solve(start: &[u128], nb: &[[Option<usize>; 8]], mask: &[[u128; 8]], tiles: &[u16], total: &HashMap<u16, u32>, roll: &mut dyn FnMut() -> u64) -> Option<Vec<u128>> {
    let mut dom = start.to_vec();
    if dom.contains(&0) {
        return None;
    }
    let mut queue: Vec<usize> = (0..dom.len()).collect();
    loop {
        if propagate(&mut dom, &mut queue, nb, mask).is_err() {
            return None;
        }
        // La case la moins libre parmi celles qui hésitent encore ; à égalité, au hasard.
        let mut best: Option<(u32, u64, usize)> = None;
        for (i, d) in dom.iter().enumerate() {
            let n = d.count_ones();
            if n > 1 {
                let key = (n, roll() >> 8, i);
                if best.is_none_or(|b| (key.0, key.1) < (b.0, b.1)) {
                    best = Some(key);
                }
            }
        }
        let Some((_, _, i)) = best else { return Some(dom) };
        let options: Vec<usize> = (0..tiles.len()).filter(|&t| dom[i] >> t & 1 == 1).collect();
        let sum: u64 = options.iter().map(|&t| u64::from(total[&tiles[t]])).sum();
        let mut target = roll() % sum.max(1);
        let mut pick = options[0];
        for &t in &options {
            let w = u64::from(total[&tiles[t]]);
            if target < w {
                pick = t;
                break;
            }
            target -= w;
        }
        dom[i] = 1u128 << pick;
        queue.push(i);
    }
}

/// Propage les restrictions des cases de `queue` à leurs voisines ; `false` si une case n'a plus aucune tuile possible.
fn propagate(dom: &mut [u128], queue: &mut Vec<usize>, nb: &[[Option<usize>; 8]], mask: &[[u128; 8]]) -> Result<(), (usize, usize)> {
    while let Some(c) = queue.pop() {
        for d in 0..8 {
            let Some(n) = nb[c][d] else { continue };
            let mut support = 0u128;
            let mut bits = dom[c];
            while bits != 0 {
                let a = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                support |= mask[a][d];
            }
            let new = dom[n] & support;
            if new != dom[n] {
                if new == 0 {
                    return Err((c, n));
                }
                dom[n] = new;
                queue.push(n);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Quelques tuiles de mesures réalistes : trois pleines, une par côté (terre à 70 % d'un quart) et un coin double.
    fn set() -> RoadSet {
        RoadSet::from_measures(vec![
            (1000, [0, 0, 0, 0]),
            (1001, [2, 0, 0, 1]),
            (1002, [0, 3, 0, 0]),
            (1010, [70, 0, 0, 0]), // terre en haut à gauche
            (1011, [0, 70, 0, 0]),
            (1012, [0, 0, 70, 0]),
            (1013, [0, 0, 0, 70]),
            (1020, [70, 70, 0, 0]), // coin
        ])
    }

    #[test]
    fn interior_gets_plain_asphalt_and_edges_get_their_side() {
        let s = set();
        assert!(s.is_usable());
        assert!([1000, 1001, 1002].contains(&s.pick([false; 4], 5).unwrap()));
        assert_eq!(s.pick([true, false, false, false], 0), Some(1010));
        assert_eq!(s.pick([false, false, false, true], 0), Some(1013));
        assert_eq!(s.pick([true, true, false, false], 0), Some(1020));
    }

    #[test]
    fn a_rectangle_of_road_is_bordered_all_around() {
        let mut map = Map::new_empty("r", 1);
        let squares: Vec<usize> = (10..16).flat_map(|r| (10..18).map(move |c| r * SIDE + c)).collect();
        let n = paint_roads(&mut map, 0, &squares, &set(), 3);
        assert_eq!(n, squares.len());
        // Au milieu de la bande : de l'asphalte plein ; sur le bord haut-gauche (ligne la plus basse) : une tuile de terre en haut à gauche.
        let id = |c: usize, r: usize| map.tile(0, r * SIDE + c).unwrap().floor;
        assert!([1000, 1001, 1002].contains(&id(13, 12)));
        assert_eq!(id(13, 10), 1010);
        assert_eq!(id(13, 15), 1013);
        assert_eq!(id(10, 12), 1011);
        assert_eq!(id(17, 12), 1012);
    }

    #[test]
    fn a_family_without_edges_is_not_usable() {
        assert!(!RoadSet::from_measures(vec![(1, [0, 0, 0, 0]), (2, [1, 1, 1, 1])]).is_usable());
        assert_eq!(RoadSet::default().pick([false; 4], 0), None);
    }

    /// Une route de trois lignes (bord, milieu, bord) sur fond neutre : le modèle la reproduit sur une autre zone, bords du bon côté.
    #[test]
    fn learned_layout_reproduces_a_three_row_road() {
        let mut src = Map::new_empty("s", 1);
        for sq in 0..SIDE * SIDE {
            src.set_tile(0, sq, TileLayer::Floor, 5);
        }
        for c in 10..30 {
            for (r, id) in [(10, 11), (11, 12), (12, 13)] {
                src.set_tile(0, r * SIDE + c, TileLayer::Floor, id);
            }
        }
        let mut fam = vec![0u16; 20];
        fam[11] = 1;
        fam[12] = 1;
        fam[13] = 1;
        let mut model = RoadModel::default();
        model.add_map(&src, &fam, &[false, true]);
        let mut dst = Map::new_empty("d", 1);
        let squares: Vec<usize> = (20..23).flat_map(|r| (40..60).map(move |c| r * SIDE + c)).collect();
        assert!(model.paint(&mut dst, 0, &squares, &[11, 12, 13], 9));
        for c in 41..59 {
            assert_eq!(dst.tile(0, 20 * SIDE + c).unwrap().floor, 11);
            assert_eq!(dst.tile(0, 21 * SIDE + c).unwrap().floor, 12);
            assert_eq!(dst.tile(0, 22 * SIDE + c).unwrap().floor, 13);
        }
        // Une forme jamais vue (une seule ligne) est refusée.
        let one: Vec<usize> = (40..60).map(|c| 30 * SIDE + c).collect();
        assert!(!model.paint(&mut dst, 0, &one, &[11, 12, 13], 9));
    }

    #[test]
    fn smooth_road_squares_bridges_diagonal_stairs_and_respects_buildings() {
        // Escalier diagonal pur : (10,10), (11,11), (12,12)
        let stairs = vec![10 * SIDE + 10, 11 * SIDE + 11, 12 * SIDE + 12];
        let mut building = HashSet::new();
        building.insert(10 * SIDE + 11); // bloque le pont haut-droit entre (10,10) et (11,11)
        let smoothed = smooth_road_squares(&stairs, &building);
        // Le pont alternatif (11,10) est posé sans empiéter sur le bâtiment (10,11).
        assert!(!smoothed.contains(&(10 * SIDE + 11)));
        assert!(smoothed.contains(&(11 * SIDE + 10)));
        // Entre (11,11) et (12,12), le pont (11,12) est posé.
        assert!(smoothed.contains(&(11 * SIDE + 12)));
    }

    #[test]
    fn paint_roads_rounds_inner_corners_when_corner_tile_exists() {
        let set = RoadSet::from_measures(vec![
            (1000, [0, 0, 0, 0]),    // asphalte plein
            (1005, [22, 22, 0, 0]),  // angle rentrant haut (-1, -1) ouvert
            (1010, [70, 0, 0, 0]),   // bord haut-gauche
            (1011, [0, 70, 0, 0]),   // bord haut-droit
            (1012, [0, 0, 70, 0]),   // bord bas-gauche
            (1013, [0, 0, 0, 70]),   // bord bas-droit
        ]);
        // Carrefour en L autour de (20, 20) : les 4 voisins cardinaux sont route, mais (-1,-1) = (19,19) est terre.
        let mut sqs = Vec::new();
        for r in 19..=21 {
            for c in 19..=21 {
                if (c, r) != (19, 19) {
                    sqs.push(r * SIDE + c);
                }
            }
        }
        let mut map = Map::new_empty("l", 1);
        paint_roads(&mut map, 0, &sqs, &set, 1);
        assert_eq!(map.tile(0, 20 * SIDE + 20).unwrap().floor, 1005);
    }
}
