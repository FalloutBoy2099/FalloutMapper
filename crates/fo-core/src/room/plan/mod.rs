mod layout;
mod walls;

use super::*;
use layout::{plan_closed_room, plan_grid_building, plan_room_legacy};
pub use walls::{join_wall_corners, opening_at, plan_wall_run};
#[cfg(test)]
pub(super) use walls::wall_between;

/// Plan d'une pièce dont le coin du haut est `corner`. `cols` : longueur du mur de gauche (le long des colonnes),
/// `rows` : longueur du mur de droite (le long des lignes), en hexagones. Les parties hors de la carte sont ignorées.
pub fn plan_room(model: &StyleModel, corner: u32, rows: u32, cols: u32) -> RoomPlan {
    plan_room_with(model, corner, rows, cols, &DecorOptions::default())
}

/// Comme `plan_room`, avec une porte et du mobilier d'après les objets observés près des murs du style.
pub fn plan_room_with(
    model: &StyleModel,
    corner: u32,
    rows: u32,
    cols: u32,
    opts: &DecorOptions,
) -> RoomPlan {
    let closed = opts.front || opts.front_bottom || opts.front_right;
    if rows >= 3 && cols >= 3 && !model.corner_choices.is_empty() {
        if let Some(plan) = plan_closed_room(model, corner, rows, cols, opts) {
            return plan;
        }
        let mut plan = plan_room_aligned(model, corner, rows, cols, opts);
        plan.short |= closed;
        return plan;
    }
    plan_room_aligned(model, corner, rows, cols, opts)
}

fn plan_room_aligned(
    model: &StyleModel,
    corner: u32,
    rows: u32,
    cols: u32,
    opts: &DecorOptions,
) -> RoomPlan {
    if cols < 3 || model.corner_choices.is_empty() {
        return plan_room_legacy(model, corner, rows, cols, opts);
    }
    let par = (0..2u8)
        .filter_map(|p| {
            model
                .corner_choices
                .get(&(3, p))
                .map(|choices| (choices[0].0, p))
        })
        .max_by_key(|&(score, par)| (score, std::cmp::Reverse(par)))
        .map_or(0, |(_, par)| par);
    let (c, r) = geom::hex_col_row(corner);
    let canonical = if c % 2 == u32::from(par) {
        c
    } else if c > 0 {
        c - 1
    } else {
        1
    };
    let source = r * geom::HEX_GRID_WIDTH + canonical;
    let mut plan = plan_room_legacy(model, source, rows, (cols & !1) + 1, opts);
    if source != corner {
        translate_room(&mut plan, source, corner);
    }
    plan
}

fn translate_room(plan: &mut RoomPlan, from: u32, to: u32) {
    let translate = |h| geom::hex_translate(h, from, to);
    let mut dropped = false;
    plan.walls.retain_mut(|(hex, _)| match translate(*hex) {
        Some(h) => {
            *hex = h;
            true
        }
        None => {
            dropped = true;
            false
        }
    });
    plan.hexes = plan.hexes.iter().filter_map(|&h| translate(h)).collect();
    for list in [&mut plan.doors, &mut plan.furniture, &mut plan.lights] {
        list.retain_mut(|p| match translate(p.hex) {
            Some(h) => {
                p.hex = h;
                true
            }
            None => {
                dropped = true;
                false
            }
        });
    }
    plan.short |= dropped;
}

/// Largeurs des colonnes et profondeurs des rangées d'un bâtiment : toutes égales, ou variées (au moins 5 et 4 hexagones).
/// Les pièces d'une même colonne partagent leur largeur et celles d'une même rangée leur profondeur : les cloisons restent alignées.
pub(super) fn room_sizes(
    rng: &mut Rng,
    nx: u32,
    ny: u32,
    cols: u32,
    rows: u32,
    vary: bool,
) -> (Vec<u32>, Vec<u32>) {
    let pick = |rng: &mut Rng, base: u32, min: u32| -> u32 {
        if !vary {
            return base;
        }
        // Plus souvent proche de la taille demandée que très différent ; un couloir (min) ou une grande salle de temps en temps.
        const DELTA: [i32; 8] = [-3, -2, -1, 0, 0, 1, 2, 4];
        (base as i32 + DELTA[(rng.next() % DELTA.len() as u64) as usize]).max(min as i32) as u32
    };
    (
        (0..nx).map(|_| pick(rng, cols, 5)).collect(),
        (0..ny).map(|_| pick(rng, rows, 4)).collect(),
    )
}

/// Position de départ de chaque pièce le long d'un axe : `extra` hexagones s'ajoutent entre deux pièces pour les rangées (leur
/// dernière ligne de sol et le mur de la rangée suivante).
pub(super) fn starts(sizes: &[u32], extra: u32) -> Vec<u32> {
    let mut at = 0;
    sizes
        .iter()
        .map(|&w| {
            let s = at;
            at += w + extra;
            s
        })
        .collect()
}

/// Plan d'un bâtiment : une grille de `nx` × `ny` pièces dont le coin du haut de la première est `corner`. Chaque pièce garde ses
/// deux murs du fond (ceux d'une pièce voisine servent de cloison) ; seules les pièces du bord ont des murs de devant, et la
/// dernière pièce a la porte d'entrée sur sa façade. Une porte relie chaque pièce à sa voisine de l'ouest et à celle du nord.
/// Sans type de pièce imposé, chaque pièce reçoit un type de mobilier tiré au hasard parmi ceux du style.
pub fn plan_building(
    model: &StyleModel,
    corner: u32,
    nx: u32,
    ny: u32,
    rows: u32,
    cols: u32,
    opts: &DecorOptions,
) -> RoomPlan {
    let (nx, ny) = (nx.max(1), ny.max(1));
    if nx == 1 && ny == 1 {
        // Une pièce seule est un bâtiment : ses quatre murs sont construits (la porte d'entrée est sur la façade).
        return plan_room_with(
            model,
            corner,
            rows,
            cols,
            &DecorOptions {
                front_bottom: true,
                front_right: true,
                ..opts.clone()
            },
        );
    }
    let (c0, r0) = geom::hex_col_row(corner);
    let mut out = RoomPlan::default();
    let mut rng = Rng(opts.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut size_rng = Rng(opts
        .size_seed
        .unwrap_or(opts.seed)
        .wrapping_mul(0xA24B_AED4_963E_E407)
        | 1);
    let (widths, depths) = room_sizes(&mut size_rng, nx, ny, cols, rows, opts.vary_sizes);
    if !model.corner_choices.is_empty() {
        if let Some(plan) = plan_grid_building(model, corner, &widths, &depths, opts) {
            return plan;
        }
        // Une disposition que les données ne permettent pas de raccorder doit
        // être signalée, même si l'aperçu de secours reste disponible.
        out.short = true;
    }
    let (col_starts, row_starts) = (starts(&widths, 0), starts(&depths, 1));
    for j in 0..ny {
        for i in 0..nx {
            let (c, r) = (c0 + col_starts[i as usize], r0 + row_starts[j as usize]);
            let (cols, rows) = (widths[i as usize], depths[j as usize]);
            if c >= geom::HEX_GRID_WIDTH || r >= geom::HEX_GRID_WIDTH {
                continue;
            }
            let last_row = j == ny - 1;
            let last_col = i == nx - 1;
            let kind = opts.kind.or_else(|| {
                (!model.kinds.is_empty()).then(|| (rng.next() % model.kinds.len() as u64) as usize)
            });
            let room_opts = DecorOptions {
                front: false,
                front_bottom: last_row,
                front_right: last_col,
                door: last_row && last_col,
                door_in_col_wall: j > 0,
                door_in_row_wall: i > 0,
                kind,
                seed: rng.next() | 1,
                // Les fenêtres : une pièce sur deux au plus, pour garder des pièces aveugles.
                windows: if (i + j) % 2 == 0 { opts.windows } else { 0 },
                ..opts.clone()
            };
            let room = plan_room_with(model, r * geom::HEX_GRID_WIDTH + c, rows, cols, &room_opts);
            out.walls.extend(room.walls);
            out.hexes.extend(room.hexes);
            out.doors.extend(room.doors);
            out.furniture.extend(room.furniture);
            out.lights.extend(room.lights);
            out.windows += room.windows;
            out.openings += room.openings;
            out.short |= room.short;
        }
    }
    out
}

/// Une paire d'escaliers entre deux étages : l'escalier qui monte (étage du bas) et celui qui descend (étage du haut), au même
/// Valeur du premier mot d'un escalier : élévation d'arrivée et hexagone, comme dans les cartes du jeu
/// (`1 << 29 | 3 << 26 | hexagone` : élévation 1, hexagone donné).
pub fn stair_destination(elevation: u32, hex: u32) -> i32 {
    ((elevation << 29) | (3 << 26) | hex) as i32
}

/// Place une paire d'escaliers dans une case libre à l'intérieur du bâtiment, sur les deux étages. Il faut une case libre dans les
/// deux plans (ni mur, ni porte, ni meuble, ni lumière) et la case voisine (à droite) libre aussi, pour l'arrivée.
pub fn plan_stairs(
    model: &StyleModel,
    lower: &RoomPlan,
    upper: &RoomPlan,
    seed: u64,
) -> Option<StairPlan> {
    let kinds = model.stairs()?;
    let occupied = |plan: &RoomPlan| -> HashSet<u32> {
        plan.walls
            .iter()
            .map(|w| w.0)
            .chain(plan.doors.iter().map(|d| d.hex))
            .chain(plan.furniture.iter().map(|f| f.hex))
            .chain(plan.lights.iter().map(|l| l.hex))
            .collect()
    };
    let (busy_lower, busy_upper) = (occupied(lower), occupied(upper));
    let in_upper: HashSet<u32> = upper.hexes.iter().copied().collect();
    let free = |h: u32| {
        h < geom::HEX_COUNT
            && in_upper.contains(&h)
            && !busy_lower.contains(&h)
            && !busy_upper.contains(&h)
    };
    // Intérieur seulement : les cases du rectangle dont les quatre voisines directes (gauche, droite, haut, bas) en font partie.
    let hexes: HashSet<u32> = lower.hexes.iter().copied().collect();
    let width = geom::HEX_GRID_WIDTH;
    let mut candidates: Vec<u32> = lower
        .hexes
        .iter()
        .copied()
        .filter(|&h| {
            h % width > 0
                && h >= width
                && [h - 1, h + 1, h - width, h + width]
                    .iter()
                    .all(|n| hexes.contains(n))
        })
        .filter(|&h| free(h) && free(h + 1) && free(h + width))
        .collect();
    candidates.sort_unstable();
    candidates.dedup();
    if candidates.is_empty() {
        return None;
    }
    let mut rng = Rng(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
    let hex = candidates[(rng.next() % candidates.len() as u64) as usize];
    Some(StairPlan {
        hex,
        arrive_up: hex + 1,
        arrive_down: hex + 1,
        kinds,
    })
}
