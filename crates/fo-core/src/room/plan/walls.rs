use super::super::decor::replacement_fits;
use super::super::*;

/// Mur libre aligné sur un des deux axes isométriques. Les variantes suivent les raccords appris.
pub fn plan_wall_run(model: &StyleModel, start: u32, axis: Axis, length: u32) -> RoomPlan {
    let (c, r) = geom::hex_col_row(start);
    let length = length.clamp(1, 200);
    let pos = if axis == Axis::Col { c } else { r };
    let (pieces, short) = model.chain(axis, (pos % 2) as u8, length);
    let pieces = model.fill_gaps(axis, pos, length, pieces);
    let mut plan = RoomPlan {
        short,
        ..Default::default()
    };
    for off in 0..length {
        let (col, row) = if axis == Axis::Col {
            (c + off, r)
        } else {
            (c, r + off)
        };
        if col < 200 && row < 200 {
            plan.hexes.push(row * 200 + col);
        } else {
            plan.short = true;
        }
    }
    for (off, fid) in pieces {
        let (col, row) = if axis == Axis::Col {
            (c + off, r)
        } else {
            (c, r + off)
        };
        if col < 200 && row < 200 {
            plan.walls.push((row * 200 + col, fid));
        }
    }
    plan
}

/// Recalcule les angles aux jonctions, uniquement si tous les raccords voisins sont connus.
pub fn join_wall_corners(model: &StyleModel, walls: &mut [(u32, u32)], changed: &[u32]) {
    let snapshot = walls.to_vec();
    for (hex, fid) in walls {
        if !changed.contains(hex) {
            continue;
        }
        let (c, r) = geom::hex_col_row(*hex);
        let mut neighbors = Vec::new();
        for (axis, dc, dr) in [
            (Axis::Col, -1, 0),
            (Axis::Col, 1, 0),
            (Axis::Row, 0, -1),
            (Axis::Row, 0, 1),
        ] {
            for step in 1..=2i32 {
                let (nc, nr) = (c as i32 + dc * step, r as i32 + dr * step);
                if nc < 0 || nr < 0 || nc >= 200 || nr >= 200 {
                    break;
                }
                if let Some(&(_, f)) = snapshot.iter().find(|p| p.0 == (nr * 200 + nc) as u32) {
                    neighbors.push((axis, step as u8, dc + dr > 0, f));
                    break;
                }
            }
        }
        if !neighbors.iter().any(|n| n.0 == Axis::Col)
            || !neighbors.iter().any(|n| n.0 == Axis::Row)
        {
            continue;
        }
        let mut candidates: Vec<_> = model
            .corner_choices
            .iter()
            .filter(|(k, _)| k.1 == (c % 2) as u8)
            .flat_map(|(_, v)| v.iter().copied())
            .collect();
        candidates.sort_by_key(|&(n, f)| (std::cmp::Reverse(n), f));
        if let Some((_, corner)) = candidates.into_iter().find(|&(_, candidate)| {
            neighbors.iter().all(|&(axis, step, after, other)| {
                let pos = if axis == Axis::Col { c } else { r };
                let (first, last, par) = if after {
                    (candidate, other, (pos % 2) as u8)
                } else {
                    (other, candidate, ((pos - step as u32) % 2) as u8)
                };
                model
                    .edges
                    .get(&(axis, par, first))
                    .is_some_and(|v| v.iter().any(|&(s, f, _)| s == step && f == last))
            })
        }) {
            *fid = corner;
        }
    }
}

/// Remplace un panneau par une fenêtre compatible ou un encadrement de porte complet.
pub fn opening_at(
    model: &StyleModel,
    walls: &[(u32, u32)],
    target: u32,
    window: bool,
) -> Option<RoomPlan> {
    let mut plan = RoomPlan {
        walls: walls.to_vec(),
        ..Default::default()
    };
    if window {
        let mut candidates = Vec::new();
        for &(hex, _) in walls {
            if geom::hex_distance(hex, target) > 1 {
                continue;
            }
            let (c, r) = geom::hex_col_row(hex);
            for &(axis, par, fid, n) in &model.windows {
                if par == (if axis == Axis::Col { c % 2 } else { r % 2 }) as u8
                    && replacement_fits(&plan, model, axis, c, r, fid)
                {
                    candidates.push((
                        geom::hex_distance(hex, target),
                        std::cmp::Reverse(n),
                        hex,
                        fid,
                    ));
                }
            }
        }
        candidates.sort_unstable();
        let &(_, _, hex, fid) = candidates.first()?;
        plan.walls.iter_mut().find(|p| p.0 == hex)?.1 = fid;
        plan.windows = 1;
        return Some(plan);
    }
    let at: BTreeMap<_, _> = walls.iter().copied().collect();
    let mut candidates = Vec::new();
    for (index, (door, n)) in model.doorways.iter().enumerate() {
        for &(hex, _) in walls {
            if geom::hex_distance(hex, target) > 2 {
                continue;
            }
            let (c, r) = geom::hex_col_row(hex);
            if (c % 2) as u8 != door.col_par {
                continue;
            }
            let shifted = |dc: i32, dr: i32| {
                let (x, y) = (c as i32 + dc, r as i32 + dr);
                (x >= 0 && y >= 0 && x < 200 && y < 200).then_some((y * 200 + x) as u32)
            };
            let line = |off: i8| {
                if door.axis == Axis::Col {
                    shifted(off as i32, 0)
                } else {
                    shifted(0, off as i32)
                }
            };
            let (first, last) = (door.walls.first()?, door.walls.last()?);
            if line(first.0).and_then(|h| at.get(&h)) != Some(&first.1)
                || line(last.0).and_then(|h| at.get(&h)) != Some(&last.1)
            {
                continue;
            }
            if door.frame_walls.iter().any(|&(dc, dr, f)| {
                shifted(dc as i32, dr as i32)
                    .is_none_or(|h| at.get(&h).is_some_and(|&old| old != f))
            }) {
                continue;
            }
            candidates.push((
                geom::hex_distance(hex, target),
                std::cmp::Reverse(*n),
                index,
                hex,
            ));
        }
    }
    candidates.sort_unstable();
    let &(_, _, index, hex) = candidates.first()?;
    let door = &model.doorways[index].0;
    let (c, r) = geom::hex_col_row(hex);
    let (lo, hi) = (door.walls.first()?.0 as i32, door.walls.last()?.0 as i32);
    plan.walls.retain(|&(h, _)| {
        let (hc, hr) = geom::hex_col_row(h);
        let off = if door.axis == Axis::Col {
            hc as i32 - c as i32
        } else {
            hr as i32 - r as i32
        };
        !(off >= lo
            && off <= hi
            && if door.axis == Axis::Col {
                hr == r
            } else {
                hc == c
            })
    });
    for &(off, fid) in &door.walls {
        let h = if door.axis == Axis::Col {
            (r as i32 * 200 + c as i32 + off as i32) as u32
        } else {
            ((r as i32 + off as i32) * 200 + c as i32) as u32
        };
        plan.walls.push((h, fid));
    }
    for &(dc, dr, fid) in &door.frame_walls {
        let h = ((r as i32 + dr as i32) * 200 + c as i32 + dc as i32) as u32;
        plan.walls.retain(|p| p.0 != h);
        plan.walls.push((h, fid));
    }
    plan.doors.push(Placed {
        hex,
        fid: door.fid,
        orient: door.orient,
        offset: door.offset,
        flags: Some(door.flags),
    });
    Some(plan)
}


/// Recherche un chemin entre deux angles à une distance exacte. Chaque raccord
/// doit avoir été observé ; on ne remplace jamais la dernière pièce après coup.
pub(crate) fn wall_between(
    model: &StyleModel,
    axis: Axis,
    par: u8,
    first: u32,
    last: u32,
    distance: u32,
) -> Option<(u64, Vec<Piece>)> {
    type State = (u64, Vec<Piece>);
    let mut states: Vec<BTreeMap<u32, State>> = vec![BTreeMap::new(); distance as usize + 1];
    states[0].insert(first, (0, vec![(0, first)]));
    for off in 0..distance {
        let current = std::mem::take(&mut states[off as usize]);
        for (fid, (cost, path)) in current {
            let Some(edges) = model.edges.get(&(axis, (par + off as u8) % 2, fid)) else {
                continue;
            };
            let maximum = edges.iter().map(|e| e.2).max().unwrap_or(1).max(1);
            for &(step, next, count) in edges {
                let dest = off + u32::from(step);
                if step == 0 || dest > distance || (dest == distance && next != last) {
                    continue;
                }
                let next_cost = cost
                    + 1
                    + u64::from((maximum - count) * 1024 / maximum)
                    + if count < MIN_COUNT { 4096 } else { 0 };
                let entry = states[dest as usize].get(&next);
                if entry.is_none_or(|(old, _)| next_cost < *old) {
                    let mut next_path = path.clone();
                    next_path.push((dest, next));
                    states[dest as usize].insert(next, (next_cost, next_path));
                }
            }
        }
    }
    states[distance as usize].remove(&last)
}
