use super::decor::{add_decor, replacement_fits};
use super::*;

/// Plan d'une pièce dont le coin du haut est `corner`. `cols` : longueur du mur de gauche (le long des colonnes),
/// `rows` : longueur du mur de droite (le long des lignes), en hexagones. Les parties hors de la carte sont ignorées.
pub fn plan_room(model: &StyleModel, corner: u32, rows: u32, cols: u32) -> RoomPlan {
    plan_room_with(model, corner, rows, cols, &DecorOptions::default())
}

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

/// Recherche un chemin entre deux angles à une distance exacte. Chaque raccord
/// doit avoir été observé ; on ne remplace jamais la dernière pièce après coup.
pub(super) fn wall_between(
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

/// Résout toutes les jonctions d'un bâtiment ensemble. La frontière de recherche
/// garde plusieurs affectations : un choix local ne doit pas condamner le raccord
/// avec la rangée suivante. Les chemins sont mis en cache par couple de pièces.
fn building_walls(model: &StyleModel, columns: &[u32], rows: &[u32]) -> Option<Vec<(u32, u32)>> {
    type Edge = (Axis, u8, u32, u32, u32);
    type Path = Option<(u64, Vec<Piece>)>;
    let width = columns.len();
    let height = rows.len();
    let mut paths: HashMap<Edge, Path> = HashMap::new();
    let mut beam: Vec<(u64, Vec<u32>)> = vec![(0, Vec::new())];
    for (j, &r) in rows.iter().enumerate() {
        for (i, &c) in columns.iter().enumerate() {
            let kind = match (i == 0, i == width - 1, j == 0, j == height - 1) {
                (true, _, true, _) => 3,
                (_, true, true, _) => 1,
                (true, _, _, true) => 2,
                (_, true, _, true) => 0,
                (_, _, true, _) => 5,
                (_, _, _, true) => 4,
                (true, _, _, _) => 7,
                (_, true, _, _) => 6,
                _ => 8,
            };
            let choices = model.corner_choices.get(&(kind, (c % 2) as u8))?;
            let max_score = choices[0].0.max(1);
            let mut next = Vec::new();
            for (cost, fids) in &beam {
                for &(score, fid) in choices {
                    let mut score = *cost + u64::from((max_score - score) * 1024 / max_score);
                    let mut compatible = true;
                    for edge in [
                        (i > 0).then(|| {
                            (
                                Axis::Col,
                                (columns[i - 1] % 2) as u8,
                                fids[fids.len() - 1],
                                fid,
                                c - columns[i - 1],
                            )
                        }),
                        (j > 0).then(|| {
                            (
                                Axis::Row,
                                (rows[j - 1] % 2) as u8,
                                fids[fids.len() - width],
                                fid,
                                r - rows[j - 1],
                            )
                        }),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        let path = paths.entry(edge).or_insert_with(|| {
                            wall_between(model, edge.0, edge.1, edge.2, edge.3, edge.4)
                        });
                        match path {
                            Some((cost, _)) => score += *cost,
                            None => {
                                compatible = false;
                                break;
                            }
                        }
                    }
                    if compatible {
                        let mut fids = fids.clone();
                        fids.push(fid);
                        next.push((score, fids));
                    }
                }
            }
            next.sort();
            // Conserver la meilleure histoire pour une même frontière active.
            let mut frontiers = HashSet::new();
            next.retain(|(_, fids)| {
                frontiers.insert(fids[fids.len().saturating_sub(width)..].to_vec())
            });
            next.truncate(512);
            if next.is_empty() {
                return None;
            }
            beam = next;
        }
    }
    let (_, fids) = &beam[0];
    let mut walls = BTreeMap::new();
    for (j, &r) in rows.iter().enumerate() {
        for (i, &c) in columns.iter().enumerate() {
            let last = fids[j * width + i];
            for (axis, x, y, first, distance) in [
                (i > 0).then(|| {
                    (
                        Axis::Col,
                        columns[i - 1],
                        r,
                        fids[j * width + i - 1],
                        c - columns[i - 1],
                    )
                }),
                (j > 0).then(|| {
                    (
                        Axis::Row,
                        c,
                        rows[j - 1],
                        fids[(j - 1) * width + i],
                        r - rows[j - 1],
                    )
                }),
            ]
            .into_iter()
            .flatten()
            {
                let par = if axis == Axis::Col { x % 2 } else { y % 2 } as u8;
                let (_, path) = paths.get(&(axis, par, first, last, distance))?.as_ref()?;
                for &(off, fid) in path {
                    let (c, r) = if axis == Axis::Col {
                        (x + off, y)
                    } else {
                        (x, y + off)
                    };
                    walls.insert(r * geom::HEX_GRID_WIDTH + c, fid);
                }
            }
        }
    }
    Some(walls.into_iter().collect())
}

fn plan_grid_building(
    model: &StyleModel,
    corner: u32,
    widths: &[u32],
    depths: &[u32],
    opts: &DecorOptions,
) -> Option<RoomPlan> {
    let (clicked_col, r0) = geom::hex_col_row(corner);
    let par =
        (0..2u8).find(|&p| (0..4).all(|kind| model.corner_choices.contains_key(&(kind, p))))?;
    let c0 = if clicked_col % 2 == u32::from(par) {
        clicked_col
    } else if clicked_col > 0 {
        clicked_col - 1
    } else {
        1
    };
    let mut columns = vec![c0];
    let mut rows = vec![r0];
    for &w in widths {
        columns.push(columns.last()? + (w & !1));
    }
    for &d in depths {
        rows.push(rows.last()? + d);
    }
    if *columns.last()? >= geom::HEX_GRID_WIDTH || *rows.last()? >= geom::HEX_GRID_WIDTH {
        return None;
    }
    let walls = building_walls(model, &columns, &rows)?;
    let mut out = RoomPlan {
        walls,
        ..RoomPlan::default()
    };
    for r in r0..=*rows.last()? {
        for c in c0..=*columns.last()? {
            out.hexes.push(r * geom::HEX_GRID_WIDTH + c);
        }
    }
    let mut rng = Rng(opts.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut edited: BTreeMap<u32, u32> = out.walls.iter().copied().collect();
    for j in 0..depths.len() {
        for i in 0..widths.len() {
            let (c, r, ce, re) = (columns[i], rows[j], columns[i + 1], rows[j + 1]);
            let mut room = RoomPlan {
                walls: edited
                    .iter()
                    .map(|(&h, &fid)| (h, fid))
                    .filter(|&(h, _)| {
                        let (hc, hr) = geom::hex_col_row(h);
                        (c..=ce).contains(&hc) && (r..=re).contains(&hr)
                    })
                    .collect(),
                ..RoomPlan::default()
            };
            let before: Vec<_> = room.walls.iter().map(|p| p.0).collect();
            let mut anchors = Vec::new();
            let mut front = Vec::new();
            for &(h, _) in &room.walls {
                let (hc, hr) = geom::hex_col_row(h);
                if hr == r {
                    anchors.push((Axis::Col, hc, hr));
                } else if hc == c {
                    anchors.push((Axis::Row, hc, hr));
                } else if j == depths.len() - 1 && hr == re {
                    front.push((Axis::Col, hc, hr));
                } else if i == widths.len() - 1 && hc == ce {
                    front.push((Axis::Row, hc, hr));
                }
            }
            let kind = opts.kind.or_else(|| {
                (!model.kinds.is_empty()).then(|| (rng.next() % model.kinds.len() as u64) as usize)
            });
            let room_opts = DecorOptions {
                door: i == widths.len() - 1 && j == depths.len() - 1,
                door_in_col_wall: j > 0,
                door_in_row_wall: i > 0,
                kind,
                seed: rng.next() | 1,
                windows: if (i + j) % 2 == 0 { opts.windows } else { 0 },
                ..opts.clone()
            };
            add_decor(
                &mut room,
                model,
                &anchors,
                &front,
                (c, r, ce - c + 1, re - r),
                &room_opts,
            );
            for h in before {
                edited.remove(&h);
            }
            edited.extend(room.walls);
            out.doors.extend(room.doors);
            out.furniture.extend(room.furniture);
            out.lights.extend(room.lights);
            out.windows += room.windows;
            out.openings += room.openings;
        }
    }
    for door in &out.doors {
        edited.remove(&door.hex);
    }
    out.walls = edited.into_iter().collect();
    let source = r0 * geom::HEX_GRID_WIDTH + c0;
    if source != corner {
        translate_room(&mut out, source, corner);
    }
    Some(out)
}

/// Les angles d'un style n'existent pas toujours sur les deux parités de colonne.
/// Construire dans son repère appris, puis translater en coordonnées cube garde
/// exactement les raccords à l'écran, même lorsque le clic est sur une colonne impaire.
fn plan_closed_room(
    model: &StyleModel,
    corner: u32,
    rows: u32,
    cols: u32,
    opts: &DecorOptions,
) -> Option<RoomPlan> {
    let (clicked_col, r0) = geom::hex_col_row(corner);
    let nw_kind = match (opts.door_in_row_wall, opts.door_in_col_wall) {
        (false, false) => 3,
        (true, false) => 5,
        (false, true) => 7,
        (true, true) => 8,
    };
    let kinds = [
        nw_kind,
        if opts.door_in_col_wall { 6 } else { 1 },
        if opts.door_in_row_wall { 4 } else { 2 },
        0,
    ];
    let par = (0..2u8).find(|&p| {
        kinds
            .iter()
            .all(|&kind| model.corner_choices.contains_key(&(kind, p)))
    })?;
    let c0 = if clicked_col % 2 == u32::from(par) {
        clicked_col
    } else if clicked_col > 0 {
        clicked_col - 1
    } else {
        1
    };
    // Une largeur entière de tuiles, angles inclus. Ne pas poser un angle pair
    // sur une colonne impaire simplement parce que cette variante manque.
    let span = cols & !1;
    if span < 2 || c0 + span >= geom::HEX_GRID_WIDTH || r0 + rows >= geom::HEX_GRID_WIDTH {
        return None;
    }
    let choices: Vec<_> = kinds
        .iter()
        .map(|&kind| &model.corner_choices[&(kind, par)])
        .collect();
    let corner_cost =
        |i: usize, score: u32| u64::from((choices[i][0].0 - score) * 1024 / choices[i][0].0.max(1));
    let mut best: Option<(u64, [Vec<Piece>; 4])> = None;
    // Calculer chaque côté une seule fois par couple d'angles.
    let sides = [
        (Axis::Col, 0, 1, span, par),
        (Axis::Row, 0, 2, rows, (r0 % 2) as u8),
        (Axis::Col, 2, 3, span, par),
        (Axis::Row, 1, 3, rows, (r0 % 2) as u8),
    ];
    let paths: Vec<_> = sides
        .iter()
        .map(|&(axis, a, b, len, p)| {
            choices[a]
                .iter()
                .map(|&(_, first)| {
                    choices[b]
                        .iter()
                        .map(|&(_, last)| wall_between(model, axis, p, first, last, len))
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        })
        .collect();
    for (a, &(sa, _)) in choices[0].iter().enumerate() {
        for (b, &(sb, _)) in choices[1].iter().enumerate() {
            let Some(top) = &paths[0][a][b] else { continue };
            for (c, &(sc, _)) in choices[2].iter().enumerate() {
                let Some(left) = &paths[1][a][c] else {
                    continue;
                };
                for (d, &(sd, _)) in choices[3].iter().enumerate() {
                    let (Some(bottom), Some(right)) = (&paths[2][c][d], &paths[3][b][d]) else {
                        continue;
                    };
                    let cost = top.0
                        + left.0
                        + bottom.0
                        + right.0
                        + corner_cost(0, sa)
                        + corner_cost(1, sb)
                        + corner_cost(2, sc)
                        + corner_cost(3, sd);
                    if best.as_ref().is_none_or(|(old, _)| cost < *old) {
                        best = Some((
                            cost,
                            [
                                top.1.clone(),
                                left.1.clone(),
                                bottom.1.clone(),
                                right.1.clone(),
                            ],
                        ));
                    }
                }
            }
        }
    }
    let (_, [top, left, bottom, right]) = best?;
    let mut plan = RoomPlan::default();
    let (mut anchors, mut front) = (Vec::new(), Vec::new());
    let mut add = |axis: Axis, c: u32, r: u32, fid, is_front| {
        plan.walls.push((r * geom::HEX_GRID_WIDTH + c, fid));
        if is_front {
            front.push((axis, c, r))
        } else {
            anchors.push((axis, c, r))
        }
    };
    for (off, fid) in top {
        add(Axis::Col, c0 + off, r0, fid, false);
    }
    for (off, fid) in left.into_iter().filter(|p| p.0 > 0) {
        add(Axis::Row, c0, r0 + off, fid, false);
    }
    if opts.front || opts.front_bottom {
        for (off, fid) in bottom.into_iter().filter(|p| p.0 > 0) {
            add(Axis::Col, c0 + off, r0 + rows, fid, true);
        }
    }
    if opts.front || opts.front_right {
        for (off, fid) in right
            .into_iter()
            .filter(|p| p.0 > 0 && (p.0 < rows || !(opts.front || opts.front_bottom)))
        {
            add(Axis::Row, c0 + span, r0 + off, fid, true);
        }
    }
    for r in r0..=r0 + rows {
        for c in c0..=c0 + span {
            plan.hexes.push(r * geom::HEX_GRID_WIDTH + c);
        }
    }
    add_decor(
        &mut plan,
        model,
        &anchors,
        &front,
        (c0, r0, span + 1, rows),
        opts,
    );
    let source = r0 * geom::HEX_GRID_WIDTH + c0;
    if source != corner {
        translate_room(&mut plan, source, corner);
    }
    Some(plan)
}

fn plan_room_legacy(
    model: &StyleModel,
    corner: u32,
    rows: u32,
    cols: u32,
    opts: &DecorOptions,
) -> RoomPlan {
    let (c0, r0) = geom::hex_col_row(corner);
    let at = |c: u32, r: u32| {
        (c < geom::HEX_GRID_WIDTH && r < geom::HEX_GRID_WIDTH).then(|| r * geom::HEX_GRID_WIDTH + c)
    };
    let (p_col, p_row) = ((c0 % 2) as u8, (r0 % 2) as u8);
    type RoomCandidate = ((bool, usize), Vec<Piece>, Vec<Piece>, bool);
    // Le coin appartient au mur de gauche ; celui de droite part de ce qui suit le coin le long des lignes. On retient le
    // coin qui permet les deux murs jusqu'à la longueur demandée (puis le plus de pièces au total), pour que les deux
    // murs soient de la même matière.
    let mut candidates: Vec<RoomCandidate> = model
        .start_candidates(Axis::Col, p_col)
        .filter_map(|a| {
            let (step, b) = model.next(Axis::Row, p_row, a)?;
            let (l, lshort) = model.chain_from(Axis::Col, p_col, a, 0, cols);
            let (r, rshort) =
                model.chain_from(Axis::Row, ((r0 + step) % 2) as u8, b, step, rows + 1);
            Some((
                (!lshort && !rshort, l.len() + r.len()),
                l,
                r,
                lshort || rshort,
            ))
        })
        .collect();
    // Le coin qui permet les deux murs complets avec le plus de pièces ; la graine choisit parmi les coins presque aussi bons
    // (même variante tant que la graine ne change pas).
    candidates.sort_by_key(|b| std::cmp::Reverse(b.0));
    let top = candidates.first().map(|c| c.0);
    let near = candidates
        .iter()
        .take_while(|c| top.is_some_and(|t| c.0.0 == t.0 && c.0.1 * 10 >= t.1 * 8))
        .count()
        .min(4);
    let best = (near > 0).then(|| candidates.swap_remove((opts.seed % near as u64) as usize));
    let (left, right, short) = match best {
        Some((_, l, r, s)) => (l, r, s),
        None => {
            let (l, ls) = model.chain(Axis::Col, p_col, cols);
            let (r, rs) = model.chain(Axis::Row, ((r0 + 1) % 2) as u8, rows);
            // Sans coin commun, le mur de droite part à la ligne suivante.
            (
                l,
                r.into_iter().map(|(o, f)| (o + 1, f)).collect(),
                ls || rs,
            )
        }
    };
    let mut left = model.fill_gaps(Axis::Col, c0, cols, left);
    let mut right = model.fill_gaps(Axis::Row, r0, rows + 1, right);
    // Les angles ont leurs propres pièces dans les cartes du jeu (coin du haut, de droite, de gauche, du bas) et chaque mur part de sa
    // pièce d'angle : le voisin et le pas (une pièce d'angle couvre souvent deux hexagones) sont ceux appris pour elle. Un côté sans mur de
    // devant se termine par la pièce courante.
    let (want_bottom, want_right) = (
        opts.front || opts.front_bottom,
        opts.front || opts.front_right,
    );
    let corners_on = (want_bottom || want_right) && cols >= 3 && rows >= 3;
    let (c_end, r_end) = (c0 + cols - 1, r0 + rows);
    // Dans un bâtiment à plusieurs pièces, le coin du haut d'une pièce qui a une voisine à l'ouest (`door_in_row_wall`) ou au nord
    // (`door_in_col_wall`) est une jonction en T ou un croisement, pas un angle.
    let nw_kind = match (opts.door_in_row_wall, opts.door_in_col_wall) {
        (false, false) => 3,
        (true, false) => 5,
        (false, true) => 7,
        (true, true) => 8,
    };
    let nw = model.corner(nw_kind, c0);
    let ne = (corners_on && want_right)
        .then(|| model.corner(if opts.door_in_col_wall { 6 } else { 1 }, c_end))
        .flatten();
    let sw = (corners_on && want_bottom)
        .then(|| model.corner(if opts.door_in_row_wall { 4 } else { 2 }, c0))
        .flatten();
    let se = (corners_on && want_bottom && want_right)
        .then(|| model.corner(0, c_end))
        .flatten();
    // Pièces d'un mur qui part de `corner` (posée à l'écart 0 de `origin`, colonne ou ligne) : leurs écarts vont jusqu'à `limit` exclu.
    let incomplete = std::cell::Cell::new(false);
    let from_corner = |axis: Axis, origin: u32, corner: u32, limit: u32| -> Option<Vec<Piece>> {
        let Some((step, first)) = model.after_corner(axis, origin, corner) else {
            incomplete.set(true);
            return None;
        };
        let (pieces, short) =
            model.chain_from(axis, ((origin + step) % 2) as u8, first, step, limit);
        incomplete.set(incomplete.get() || short);
        Some(pieces)
    };
    if let Some(nw) = nw {
        let limit = if ne.is_some() { cols - 1 } else { cols };
        match from_corner(Axis::Col, c0, nw, limit) {
            Some(rest) => left = std::iter::once((0, nw)).chain(rest).collect(),
            None => {
                left.retain(|p| p.0 > 0);
                left.push((0, nw));
            }
        }
        let limit = if sw.is_some() { rows } else { rows + 1 };
        if let Some(rest) = from_corner(Axis::Row, r0, nw, limit) {
            right = rest;
        }
    }
    if let Some(ne) = ne {
        left.retain(|p| p.0 < cols - 1);
        left.push((cols - 1, ne));
    }
    if let Some(sw) = sw {
        right.retain(|p| p.0 < rows);
        right.push((rows, sw));
    }
    left.sort_by_key(|p| p.0);
    right.sort_by_key(|p| p.0);
    let mut plan = RoomPlan {
        short: short || incomplete.get(),
        ..RoomPlan::default()
    };
    // Pièces de mur avec leur position (colonne, ligne), pour servir de repères au décor.
    let mut anchors: Vec<(Axis, u32, u32)> = Vec::new();
    for (off, fid) in left {
        if let Some(h) = at(c0 + off, r0) {
            plan.walls.push((h, fid));
            anchors.push((Axis::Col, c0 + off, r0));
        }
    }
    for (off, fid) in right {
        if let Some(h) = at(c0, r0 + off) {
            plan.walls.push((h, fid));
            anchors.push((Axis::Row, c0, r0 + off));
        }
    }
    for j in 0..=rows {
        for i in 0..cols {
            if let Some(h) = at(c0 + i, r0 + j) {
                plan.hexes.push(h);
            }
        }
    }
    // Murs de devant : le long des colonnes sur la dernière ligne, le long des lignes sur la dernière colonne ; les deux coins
    // du fond appartiennent déjà aux murs du fond.
    let mut front_anchors: Vec<(Axis, u32, u32)> = Vec::new();
    if corners_on {
        let mut bottom: Vec<Piece> = Vec::new();
        if want_bottom {
            // Écarts depuis la colonne `c0` ; le coin du bas à gauche est déjà dans le mur de gauche.
            let limit = if se.is_some() { cols - 1 } else { cols };
            bottom = match sw.and_then(|sw| from_corner(Axis::Col, c0, sw, limit)) {
                Some(rest) => rest.into_iter().filter(|p| p.0 > 0).collect(),
                None => {
                    let (v, s) = model.chain(Axis::Col, ((c0 + 1) % 2) as u8, cols - 1);
                    plan.short |= s;
                    model
                        .fill_gaps(Axis::Col, c0 + 1, cols - 1, v)
                        .into_iter()
                        .map(|(o, f)| (o + 1, f))
                        .collect()
                }
            };
            if let Some(se) = se {
                bottom.retain(|p| p.0 < cols - 1);
                bottom.push((cols - 1, se));
            }
        }
        let mut side: Vec<Piece> = Vec::new();
        if want_right {
            // Écarts depuis la ligne `r0` ; le coin du haut à droite est dans le mur du fond, celui du bas dans le mur de devant.
            side = match ne.and_then(|ne| from_corner(Axis::Row, r0, ne, rows)) {
                Some(rest) => rest.into_iter().filter(|p| p.0 > 0).collect(),
                None => {
                    let (v, s) = model.chain(Axis::Row, ((r0 + 1) % 2) as u8, rows - 1);
                    plan.short |= s;
                    model
                        .fill_gaps(Axis::Row, r0 + 1, rows - 1, v)
                        .into_iter()
                        .map(|(o, f)| (o + 1, f))
                        .collect()
                }
            };
        }
        for (off, fid) in bottom {
            if let Some(h) = at(c0 + off, r_end) {
                plan.walls.push((h, fid));
                front_anchors.push((Axis::Col, c0 + off, r_end));
            }
        }
        for (off, fid) in side {
            if let Some(h) = at(c_end, r0 + off) {
                plan.walls.push((h, fid));
                front_anchors.push((Axis::Row, c_end, r0 + off));
            }
        }
    }
    if opts.door
        || opts.door_in_col_wall
        || opts.door_in_row_wall
        || opts.furniture > 0
        || opts.windows > 0
        || opts.lights
    {
        add_decor(
            &mut plan,
            model,
            &anchors,
            &front_anchors,
            (c0, r0, cols, rows),
            opts,
        );
    }
    plan.short |= incomplete.get();
    plan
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
