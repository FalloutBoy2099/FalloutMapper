use super::*;

/// Une fenêtre isolée doit conserver les deux raccords du panneau remplacé.
pub(super) fn replacement_fits(
    plan: &RoomPlan,
    model: &StyleModel,
    axis: Axis,
    c: u32,
    r: u32,
    fid: u32,
) -> bool {
    let pos = if axis == Axis::Col { c } else { r };
    let mut line: Vec<_> = plan
        .walls
        .iter()
        .filter_map(|&(h, f)| {
            let (hc, hr) = geom::hex_col_row(h);
            (if axis == Axis::Col { hr == r } else { hc == c })
                .then_some((if axis == Axis::Col { hc } else { hr }, f))
        })
        .collect();
    line.sort_unstable();
    let (Some(&(before, a)), Some(&(after, b))) = (
        line.iter().rev().find(|p| p.0 < pos),
        line.iter().find(|p| p.0 > pos),
    ) else {
        return false;
    };
    let connects = |start: u32, a: u32, end: u32, b: u32| {
        model
            .edges
            .get(&(axis, (start % 2) as u8, a))
            .is_some_and(|edges| {
                edges
                    .iter()
                    .any(|&(step, next, _)| start + u32::from(step) == end && next == b)
            })
    };
    connects(before, a, pos, fid) && connects(pos, fid, after, b)
}

/// Pose une porte avec son encadrement puis du mobilier côté intérieur.
pub(super) fn add_decor(
    plan: &mut RoomPlan,
    model: &StyleModel,
    anchors: &[(Axis, u32, u32)],
    front: &[(Axis, u32, u32)],
    (c0, r0, cols, rows): (u32, u32, u32, u32),
    opts: &DecorOptions,
) {
    let mut rng = Rng(opts.seed | 1);
    let hex_of = |c: i32, r: i32| {
        (c >= 0 && r >= 0 && (c as u32) < geom::HEX_GRID_WIDTH && (r as u32) < geom::HEX_GRID_WIDTH)
            .then(|| r as u32 * geom::HEX_GRID_WIDTH + c as u32)
    };
    let par = |c: u32, r: u32| ((c % 2) * 2 + (r % 2)) as u8;
    // Hexagones occupés : murs, puis portes et mobilier au fur et à mesure.
    let mut used: HashSet<u32> = plan.walls.iter().map(|w| w.0).collect();

    // Portes : sur la ligne d'un mur, loin des extrémités. L'entrée est sur un mur de devant s'il y en a ; les portes entre deux
    // pièces d'un bâtiment sont dans les murs du fond demandés.
    // (axe, colonne, ligne, rang dans son mur, longueur de son mur)
    type DoorSpot = (Axis, u32, u32, usize, usize);
    let describe = |list: &[(Axis, u32, u32)], start_c: u32, start_r: u32| -> Vec<DoorSpot> {
        list.iter()
            .map(|&(axis, c, r)| {
                let len = list.iter().filter(|a| a.0 == axis).count();
                let idx = if axis == Axis::Col {
                    c - start_c
                } else {
                    r - start_r
                } as usize;
                (axis, c, r, idx, len)
            })
            .collect()
    };
    let back_spots = describe(anchors, c0, r0);
    let mut requests: Vec<(Vec<DoorSpot>, Option<Axis>)> = Vec::new();
    if opts.door {
        requests.push((
            if front.is_empty() {
                back_spots.clone()
            } else {
                describe(front, c0 + 1, r0 + 1)
            },
            None,
        ));
    }
    if opts.door_in_col_wall {
        requests.push((back_spots.clone(), Some(Axis::Col)));
    }
    if opts.door_in_row_wall {
        requests.push((back_spots.clone(), Some(Axis::Row)));
    }
    for (spots, only_axis) in requests {
        let before = plan.doors.len();
        let existing: BTreeMap<u32, u32> = plan.walls.iter().copied().collect();
        let mut candidates = Vec::new();
        for (index, (d, count)) in model.doorways.iter().enumerate() {
            if only_axis.is_some_and(|axis| axis != d.axis) {
                continue;
            }
            for a in spots
                .iter()
                .filter(|a| a.0 == d.axis && (a.1 % 2) as u8 == d.col_par)
            {
                let Some(hex) = hex_of(a.1 as i32, a.2 as i32) else {
                    continue;
                };
                let at = |off: i8| {
                    if d.axis == Axis::Col {
                        hex_of(a.1 as i32 + off as i32, a.2 as i32)
                    } else {
                        hex_of(a.1 as i32, a.2 as i32 + off as i32)
                    }
                };
                let (Some(first), Some(last)) = (d.walls.first(), d.walls.last()) else {
                    continue;
                };
                let (Some(start), Some(end)) = (at(first.0), at(last.0)) else {
                    continue;
                };
                let (sc, sr) = geom::hex_col_row(start);
                let (ec, er) = geom::hex_col_row(end);
                if (d.axis == Axis::Col && (sc <= c0 || ec >= c0 + cols - 1))
                    || (d.axis == Axis::Row && (sr <= r0 || er >= r0 + rows))
                {
                    continue;
                }
                if existing.get(&start) != Some(&first.1) || existing.get(&end) != Some(&last.1) {
                    continue;
                }
                if d.frame_walls.iter().any(|&(dc, dr, fid)| {
                    hex_of(a.1 as i32 + dc as i32, a.2 as i32 + dr as i32)
                        .is_none_or(|h| existing.get(&h).is_some_and(|&f| f != fid))
                }) {
                    continue;
                }
                if plan.doors.iter().any(|p| {
                    p.hex >= start
                        && p.hex <= end
                        && (if d.axis == Axis::Col {
                            p.hex / 200 == a.2
                        } else {
                            p.hex % 200 == a.1
                        })
                }) {
                    continue;
                }
                candidates.push((*count, index, hex));
            }
        }
        if let Some(i) = rng.pick(&candidates.iter().map(|p| p.0).collect::<Vec<_>>()) {
            let (_, index, hex) = candidates[i];
            let d = &model.doorways[index].0;
            let (c, r) = geom::hex_col_row(hex);
            let (Some(first_w), Some(last_w)) = (d.walls.first(), d.walls.last()) else {
                continue;
            };
            let start = first_w.0 as i32;
            let end = last_w.0 as i32;
            plan.walls.retain(|&(h, _)| {
                let (hc, hr) = geom::hex_col_row(h);
                let off = if d.axis == Axis::Col {
                    hc as i32 - c as i32
                } else {
                    hr as i32 - r as i32
                };
                !(off >= start
                    && off <= end
                    && (if d.axis == Axis::Col {
                        hr == r
                    } else {
                        hc == c
                    }))
            });
            for &(off, fid) in &d.walls {
                let h = if d.axis == Axis::Col {
                    hex_of(c as i32 + off as i32, r as i32)
                } else {
                    hex_of(c as i32, r as i32 + off as i32)
                };
                if let Some(h) = h {
                    plan.walls.push((h, fid));
                }
            }
            for &(dc, dr, fid) in &d.frame_walls {
                if let Some(h) = hex_of(c as i32 + dc as i32, r as i32 + dr as i32) {
                    plan.walls.retain(|p| p.0 != h);
                    plan.walls.push((h, fid));
                }
            }
            plan.doors.push(Placed {
                hex,
                fid: d.fid,
                orient: d.orient,
                offset: d.offset,
                flags: Some(d.flags),
            });
            used = plan
                .walls
                .iter()
                .map(|p| p.0)
                .chain(plan.doors.iter().map(|p| p.hex))
                .collect();
        }
        // Pas de porte connue pour ce mur : on ouvre un passage à la place d'une pièce de mur.
        if let (Some(axis), true) = (only_axis, plan.doors.len() == before) {
            let candidates: Vec<&DoorSpot> = spots
                .iter()
                .filter(|a| a.0 == axis && a.3 >= 2 && a.3 + 2 < a.4.max(3))
                .collect();
            if !candidates.is_empty() {
                let a = candidates[(rng.next() % candidates.len() as u64) as usize];
                if let Some(hex) = hex_of(a.1 as i32, a.2 as i32) {
                    plan.walls.retain(|w| w.0 != hex);
                    plan.openings += 1;
                }
            }
        }
    }

    // Fenêtres : une pièce du mur est remplacée par une variante qui laisse passer la lumière, loin des coins et espacées.
    let mut window_hexes: Vec<(Axis, u32, u32)> = Vec::new();
    for _ in 0..opts.windows * 8 {
        if plan.windows as u32 >= opts.windows || model.windows.is_empty() {
            break;
        }
        let Some(i) = rng.pick(&model.windows.iter().map(|w| w.3).collect::<Vec<_>>()) else {
            break;
        };
        let (axis, wpar, fid, _) = model.windows[i];
        let n_axis = anchors.iter().filter(|a| a.0 == axis).count();
        let usable: Vec<&(Axis, u32, u32)> = anchors
            .iter()
            .filter(|a| {
                let idx = if axis == Axis::Col {
                    a.1 - c0
                } else {
                    a.2 - r0
                } as usize;
                let own_par = if axis == Axis::Col { a.1 % 2 } else { a.2 % 2 } as u8;
                a.0 == axis && own_par == wpar && idx >= 2 && idx + 2 < n_axis.max(3)
            })
            .filter(|a| {
                plan.doors.iter().all(|p| {
                    let (dc, dr) = geom::hex_col_row(p.hex);
                    (dc as i32 - a.1 as i32)
                        .abs()
                        .max((dr as i32 - a.2 as i32).abs())
                        > 3
                })
            })
            .filter(|a| replacement_fits(plan, model, axis, a.1, a.2, fid))
            .filter(|a| {
                window_hexes.iter().all(|w| {
                    w.0 != axis
                        || (w.1 as i32 - a.1 as i32).abs() + (w.2 as i32 - a.2 as i32).abs() >= 3
                })
            })
            .collect();
        if usable.is_empty() {
            continue;
        }
        let a = usable[(rng.next() % usable.len() as u64) as usize];
        let Some(hex) = hex_of(a.1 as i32, a.2 as i32) else {
            continue;
        };
        if let Some(w) = plan.walls.iter_mut().find(|w| w.0 == hex) {
            w.1 = fid;
            plan.windows += 1;
            window_hexes.push((axis, a.1, a.2));
        }
    }

    // Mobilier : à l'intérieur, contre les murs.
    let (c_lo, c_hi, r_lo, r_hi) = (
        c0 as i32 + 1,
        (c0 + cols) as i32 - 1,
        r0 as i32 + 1,
        (r0 + rows) as i32 - 1,
    );
    let kind = opts.kind.filter(|&k| k < model.kinds.len()).or_else(|| {
        (!model.kinds.is_empty()).then(|| (rng.next() % model.kinds.len() as u64) as usize)
    });
    let kind_members = kind
        .and_then(|k| model.kinds.get(k))
        .map(|k| k.members.clone());
    // La source lumineuse des pièces se pose avec l'option « éclairage » : elle n'est pas un meuble.
    let light_fid = model.light.map(|l| l.fid);
    let furniture: Vec<&Decor> = model
        .decor
        .iter()
        .filter(|d| {
            !d.door
                && Some(d.fid) != light_fid
                && kind_members.as_ref().is_none_or(|ms| ms.contains(&d.fid))
        })
        .collect();
    let weights: Vec<u32> = furniture.iter().map(|d| d.count).collect();
    let mut tries = 0;
    while (plan.furniture.len() as u32) < opts.furniture && tries < opts.furniture * 30 {
        tries += 1;
        let Some(i) = rng.pick(&weights) else { break };
        let d = furniture[i];
        let compatible = |a: &&(Axis, u32, u32)| {
            a.0 == d.axis
                && plan
                    .walls
                    .iter()
                    .any(|&(hex, fid)| hex == a.2 * geom::HEX_GRID_WIDTH + a.1 && fid == d.wall)
        };
        let mut of_axis: Vec<&(Axis, u32, u32)> = anchors
            .iter()
            .filter(compatible)
            .filter(|a| par(a.1, a.2) == d.par)
            .collect();
        if of_axis.is_empty() {
            // Repli : aucun mur de cette parité (un type de pièce a peu d'exemples) : les écarts en colonnes et en lignes restent valables.
            of_axis = anchors.iter().filter(compatible).collect();
        }
        if of_axis.is_empty() {
            continue;
        }
        let a = of_axis[(rng.next() % of_axis.len() as u64) as usize];
        let (c, r) = (a.1 as i32 + d.dc as i32, a.2 as i32 + d.dr as i32);
        if c < c_lo || c > c_hi || r < r_lo || r > r_hi {
            continue;
        }
        let Some(hex) = hex_of(c, r) else { continue };
        // Laisser libre le seuil et le premier pas après chaque porte.
        if plan
            .doors
            .iter()
            .any(|door| geom::hex_distance(hex, door.hex) <= 1)
        {
            continue;
        }
        if !used.insert(hex) {
            continue;
        }
        plan.furniture.push(Placed::new(hex, d.fid, d.orient));
    }

    // Éclairage : des cellules régulières d'environ `spacing` hexagones, avec une source au centre de chacune.
    if opts.lights
        && let Some(light) = model.light
    {
        let step = light.spacing.max(1);
        let (w, h) = (cols.saturating_sub(2).max(1), rows.saturating_sub(1).max(1));
        let (n_c, n_r) = (
            ((w + step / 2) / step).max(1),
            ((h + step / 2) / step).max(1),
        );
        for j in 0..n_r {
            for i in 0..n_c {
                let c = c0 + 1 + (2 * i + 1) * w / (2 * n_c);
                let r = r0 + 1 + (2 * j + 1) * h / (2 * n_r);
                if let Some(hex) = hex_of(c as i32, r as i32)
                    && used.insert(hex)
                {
                    plan.lights.push(Placed::new(hex, light.fid, 0));
                }
            }
        }
    }
}
