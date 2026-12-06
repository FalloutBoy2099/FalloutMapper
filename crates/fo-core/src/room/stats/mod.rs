mod model;

use super::*;

/// Nombre maximal d'écarts mémorisés par type de lumière.
const MAX_GAPS: usize = 600;

/// Vérifie le segment entre deux meubles ; les trous d'un hexagone entre deux
/// panneaux sont une cloison aussi, pas un passage vers la pièce voisine.
pub(super) fn decor_same_room(a: (i32, i32), b: (i32, i32), walls: &HashMap<(u32, u32), Vec<u32>>) -> bool {
    let steps = (a.0 - b.0).abs().max((a.1 - b.1).abs()) * 2;
    let has = |c: i32, r: i32| c >= 0 && r >= 0 && walls.contains_key(&(c as u32, r as u32));
    (1..steps).all(|i| {
        let c = a.0 + ((b.0 - a.0) as f32 * i as f32 / steps as f32).round() as i32;
        let r = a.1 + ((b.1 - a.1) as f32 * i as f32 / steps as f32).round() as i32;
        !has(c, r) && !(has(c - 1, r) && has(c + 1, r)) && !(has(c, r - 1) && has(c, r + 1))
    })
}

impl WallStats {
    pub fn add_map(&mut self, map: &Map) {
        self.floors.add_map(map);
        for (elevation, objects) in map.objects.iter().enumerate() {
            self.add_stairs(elevation, objects);
            let mut at: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
            let mut lit: Vec<((u32, u32), u32)> = Vec::new();
            for o in objects {
                // Les bloqueurs invisibles du jeu sont des murs FLAT (pas HIDDEN).
                // Ils remplissent notamment l'hexagone sous les angles et faussent
                // les voisins, les jonctions et les pas appris pour les vrais murs.
                if o.object_type() != Some(ObjectType::Wall)
                    || o.tile() < 0
                    || o.flags() & (crate::map::flags::HIDDEN | crate::map::flags::FLAT) != 0
                {
                    continue;
                }
                at.entry(geom::hex_col_row(o.tile() as u32))
                    .or_default()
                    .push(o.fid());
                if o.has_flag(crate::map::flags::LIGHT_THRU) {
                    lit.push((geom::hex_col_row(o.tile() as u32), o.fid()));
                }
                *self.total.entry(o.fid()).or_default() += 1;
                self.pids.entry(o.fid()).or_insert(o.pid());
            }
            for (&(c, r), fids) in &at {
                for step in 1..=MAX_STEP {
                    for (axis, next, par) in [
                        (Axis::Col, (c + step, r), (c % 2) as u8),
                        (Axis::Row, (c, r + step), (r % 2) as u8),
                    ] {
                        if next.0 >= geom::HEX_GRID_WIDTH || next.1 >= geom::HEX_GRID_WIDTH {
                            continue;
                        }
                        let Some(others) = at.get(&next) else {
                            continue;
                        };
                        // Ne pas apprendre A→C à travers la pièce B de A,B,C.
                        // Ce faux pas de deux faisait sauter une pièce après les angles.
                        let between = if axis == Axis::Col {
                            (c + 1, r)
                        } else {
                            (c, r + 1)
                        };
                        if step > 1 && at.contains_key(&between) {
                            continue;
                        }
                        let table = if axis == Axis::Col {
                            &mut self.col
                        } else {
                            &mut self.row
                        };
                        for &a in fids {
                            for &b in others {
                                *table.entry((step as u8, par, a, b)).or_default() += 1;
                                // Translater un mur le long des lignes ne change
                                // pas son dessin : seule la parité des colonnes
                                // impose des pièces de largeurs différentes.
                                if axis == Axis::Row {
                                    *table.entry((step as u8, 1 - par, a, b)).or_default() += 1;
                                }
                            }
                        }
                    }
                }
            }
            for &((c, r), fid) in &lit {
                let has = |dc: i32, dr: i32| {
                    let (nc, nr) = (c as i32 + dc, r as i32 + dr);
                    nc >= 0 && nr >= 0 && at.contains_key(&(nc as u32, nr as u32))
                };
                let col = [-2, -1, 1, 2].iter().any(|&d| has(d, 0));
                let row = [-2, -1, 1, 2].iter().any(|&d| has(0, d));
                let (axis, par) = if col {
                    (0u8, (c % 2) as u8)
                } else if row {
                    (1u8, (r % 2) as u8)
                } else {
                    continue;
                };
                *self.see_thru.entry((fid, axis, par)).or_default() += 1;
            }
            for (&(c, r), fids) in &at {
                let has = |dc: i32, dr: i32| {
                    let (nc, nr) = (c as i32 + dc, r as i32 + dr);
                    nc >= 0 && nr >= 0 && at.contains_key(&(nc as u32, nr as u32))
                };
                let (cp, cm) = (
                    [1, 2].iter().any(|&d| has(d, 0)),
                    [1, 2].iter().any(|&d| has(-d, 0)),
                );
                let (rp, rm) = (
                    [1, 2].iter().any(|&d| has(0, d)),
                    [1, 2].iter().any(|&d| has(0, -d)),
                );
                // Un angle (sortes 0 à 3) : une voisine d'un seul côté le long des colonnes et d'un seul côté le long des lignes. Une jonction en T
                // (4 à 7) : deux côtés sur un axe, un seul sur l'autre ; un croisement (8) : les quatre.
                let kind = if cp != cm && rp != rm {
                    Some(u8::from(cp) * 2 + u8::from(rp))
                } else if cp && cm && rp != rm {
                    Some(4 + u8::from(rp))
                } else if rp && rm && cp != cm {
                    Some(6 + u8::from(cp))
                } else if cp && cm && rp && rm {
                    Some(8)
                } else {
                    None
                };
                if let Some(kind) = kind {
                    for &f in fids {
                        *self.corners.entry((kind, (c % 2) as u8, f)).or_default() += 1;
                    }
                }
            }
            self.add_decor(objects, &at);
            self.add_doorways(objects, &at);
            self.add_lights(objects);
        }
    }

    /// Une ouverture est un assemblage de jambages et de panneaux, pas une porte
    /// posée à la place d'une pièce quelconque. Garder aussi les deux extrémités
    /// du segment permet de le raccorder au mur construit sans trou ni recouvrement.
    fn add_doorways(
        &mut self,
        objects: &[crate::map::MapObject],
        at: &HashMap<(u32, u32), Vec<u32>>,
    ) {
        use crate::map::flags;
        for o in objects.iter().filter(|o| {
            o.object_type() == Some(ObjectType::Scenery)
                && o.subtype == crate::formats::scenery_kind::DOOR
                && o.tile() >= 0
                && o.frame() == 0
                && !o.has_flag(flags::HIDDEN)
        }) {
            let (c, r) = geom::hex_col_row(o.tile() as u32);
            for axis in [Axis::Col, Axis::Row] {
                for reach in 2..=4i32 {
                    let mut walls = Vec::new();
                    for off in -reach..=reach {
                        let (nc, nr) = if axis == Axis::Col {
                            (c as i32 + off, r as i32)
                        } else {
                            (c as i32, r as i32 + off)
                        };
                        if nc < 0 || nr < 0 {
                            continue;
                        }
                        if let Some(fids) = at.get(&(nc as u32, nr as u32)) {
                            if fids.len() != 1 {
                                walls.clear();
                                break;
                            }
                            walls.push((off as i8, fids[0]));
                        }
                    }
                    let (Some(first), Some(last)) = (walls.first(), walls.last()) else {
                        continue;
                    };
                    if first.0 >= 0 || last.0 <= 0 || walls.iter().any(|p| p.0 == 0) {
                        continue;
                    }
                    // Ne pas capturer une seconde ouverture sans sa porte.
                    let another = objects.iter().any(|other| {
                        other.tile() != o.tile()
                            && other.tile() >= 0
                            && other.object_type() == Some(ObjectType::Scenery)
                            && other.subtype == crate::formats::scenery_kind::DOOR
                            && {
                                let (oc, or) = geom::hex_col_row(other.tile() as u32);
                                let off = if axis == Axis::Col {
                                    oc as i32 - c as i32
                                } else {
                                    or as i32 - r as i32
                                };
                                (if axis == Axis::Col { or == r } else { oc == c })
                                    && off >= first.0 as i32
                                    && off <= last.0 as i32
                            }
                    });
                    if another {
                        continue;
                    }
                    let mut frame_walls = Vec::new();
                    for dc in -2..=2i32 {
                        for dr in -2..=2i32 {
                            if (axis == Axis::Col && dr == 0)
                                || (axis == Axis::Row && dc == 0)
                                || c as i32 + dc < 0
                                || r as i32 + dr < 0
                            {
                                continue;
                            }
                            if let Some(fids) =
                                at.get(&((c as i32 + dc) as u32, (r as i32 + dr) as u32))
                            {
                                for &fid in fids {
                                    frame_walls.push((dc as i8, dr as i8, fid));
                                }
                            }
                        }
                    }
                    let doorway = Doorway {
                        axis,
                        col_par: (c % 2) as u8,
                        fid: o.fid(),
                        orient: o.orientation().clamp(0, 5) as u8,
                        offset: o.offset(),
                        flags: o.flags() & !0x4000_0000,
                        walls,
                        frame_walls,
                    };
                    *self.doorways.entry(doorway).or_default() += 1;
                    self.decor_pids.entry(o.fid()).or_insert(o.pid());
                }
            }
        }
    }

    /// Escaliers entre élévations : on retient le décor le plus courant pour monter et celui pour descendre.
    fn add_stairs(&mut self, elevation: usize, objects: &[crate::map::MapObject]) {
        for o in objects {
            if o.object_type() != Some(ObjectType::Scenery)
                || o.subtype != crate::formats::scenery_kind::STAIRS
                || o.tile() < 0
            {
                continue;
            }
            let Some(&dest) = o.extra.first().filter(|d| **d != -1) else {
                continue;
            };
            let target = (dest as u32 >> 29) as usize;
            if target == elevation || target > 2 {
                continue;
            }
            *self
                .stairs
                .entry((target > elevation, o.fid(), o.pid()))
                .or_default() += 1;
        }
    }

    /// Sources lumineuses (décors qui éclairent) : combien de chaque sorte, et l'écart habituel entre deux sources voisines.
    fn add_lights(&mut self, objects: &[crate::map::MapObject]) {
        use crate::map::word;
        let mut by_fid: HashMap<u32, Vec<(i32, i32)>> = HashMap::new();
        for o in objects {
            if o.object_type() != Some(ObjectType::Scenery)
                || o.tile() < 0
                || o.words[word::LIGHT_DISTANCE] <= 0
                || o.words[word::LIGHT_INTENSITY] <= 0
            {
                continue;
            }
            let e = self.lights.entry(o.fid()).or_insert((0, o.pid()));
            e.0 += 1;
            *self
                .light_params
                .entry((
                    o.fid(),
                    o.words[word::LIGHT_DISTANCE],
                    o.words[word::LIGHT_INTENSITY],
                ))
                .or_default() += 1;
            by_fid
                .entry(o.fid())
                .or_default()
                .push(geom::hex_to_screen(o.tile() as u32));
        }
        for (fid, pts) in by_fid {
            if pts.len() < 2 {
                continue;
            }
            let gaps = self.light_gaps.entry(fid).or_default();
            for (i, a) in pts.iter().enumerate() {
                let nearest = pts
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != i)
                    .map(|(_, b)| (((a.0 - b.0).pow(2) + (a.1 - b.1).pow(2)) as f64).sqrt())
                    .fold(f64::MAX, f64::min);
                if gaps.len() < MAX_GAPS && nearest < 400.0 {
                    gaps.push(nearest as u16);
                }
            }
        }
    }

    /// Objets de décor (portes, décors, objets) vus près d'un mur : on retient, pour chacun, le mur le plus proche et sa
    /// position relative, côté intérieur de la pièce seulement (les portes peuvent aussi être sur la ligne du mur).
    pub(super) fn add_decor(&mut self, objects: &[crate::map::MapObject], at: &HashMap<(u32, u32), Vec<u32>>) {
        // Meubles retenus dans cette carte, pour compter ceux qui vont ensemble.
        let mut placed: Vec<(u32, i32, i32)> = Vec::new();
        let has_wall = |c: i32, r: i32| c >= 0 && r >= 0 && at.contains_key(&(c as u32, r as u32));
        for o in objects {
            let ty = o.object_type();
            if o.tile() < 0
                || o.has_flag(crate::map::flags::HIDDEN)
                || !matches!(ty, Some(ObjectType::Scenery) | Some(ObjectType::Item))
            {
                continue;
            }
            // Un objet ramassable n'est pas un meuble (armes, médicaments, clés…).
            if ty == Some(ObjectType::Item) && o.subtype != crate::formats::item_kind::CONTAINER {
                continue;
            }
            // Escaliers, ascenseurs et échelles ne sont pas du mobilier : ils mènent ailleurs (ils sont appris à part).
            if ty == Some(ObjectType::Scenery)
                && !matches!(
                    o.subtype,
                    crate::formats::scenery_kind::DOOR | crate::formats::scenery_kind::GENERIC
                )
            {
                continue;
            }
            let door = ty == Some(ObjectType::Scenery) && o.subtype == 0;
            // Les luminaires ont leur propre apprentissage et option de placement.
            if !door
                && o.words[crate::map::word::LIGHT_DISTANCE] > 0
                && o.words[crate::map::word::LIGHT_INTENSITY] > 0
            {
                continue;
            }
            let (c, r) = geom::hex_col_row(o.tile() as u32);
            let (c, r) = (c as i32, r as i32);
            // Mur le plus proche (distance max, puis plus petit FID).
            let mut near: Option<(i32, u32, i32, i32)> = None;
            for dr in -DECOR_REACH..=DECOR_REACH {
                for dc in -DECOR_REACH..=DECOR_REACH {
                    let Some(fids) = (c + dc >= 0 && r + dr >= 0)
                        .then(|| at.get(&((c + dc) as u32, (r + dr) as u32)))
                        .flatten()
                    else {
                        continue;
                    };
                    let dist = dr.abs().max(dc.abs());
                    for &w in fids {
                        if near.is_none_or(|(d, f, _, _)| (dist, w) < (d, f)) {
                            near = Some((dist, w, c + dc, r + dr));
                        }
                    }
                }
            }
            let Some((_, wall, cw, rw)) = near else {
                continue;
            };
            let (dc, dr) = (c - cw, r - rw);
            let col_wall = [-2, -1, 1, 2].iter().any(|d| has_wall(cw + d, rw));
            let row_wall = [-2, -1, 1, 2].iter().any(|d| has_wall(cw, rw + d));
            let min_inside = if door { 0 } else { 1 };
            let axis = if col_wall && dr >= min_inside && dr <= DECOR_REACH {
                0u8
            } else if row_wall && dc >= min_inside && dc <= DECOR_REACH {
                1u8
            } else {
                continue;
            };
            let par = ((cw % 2) * 2 + (rw % 2)) as u8;
            let key: DecorKey = (
                wall,
                axis,
                par,
                dr as i8,
                dc as i8,
                o.fid(),
                o.orientation().clamp(0, 5) as u8,
                door,
            );
            *self.decor.entry(key).or_default() += 1;
            self.decor_pids.entry(o.fid()).or_insert(o.pid());
            if !door && !o.has_flag(crate::map::flags::HIDDEN) {
                placed.push((o.fid(), c, r));
            }
        }
        // Meubles voisins (6 hexagones au plus dans chaque direction) : rangés par cases de 6 pour éviter les comparaisons inutiles.
        let mut cells: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (i, p) in placed.iter().enumerate() {
            cells.entry((p.1 / 6, p.2 / 6)).or_default().push(i);
            *self.furniture_count.entry(p.0).or_default() += 1;
            self.furniture_total += 1;
        }
        for (i, a) in placed.iter().enumerate() {
            for cx in (a.1 / 6 - 1).max(0)..=a.1 / 6 + 1 {
                for cy in (a.2 / 6 - 1).max(0)..=a.2 / 6 + 1 {
                    for &j in cells.get(&(cx, cy)).into_iter().flatten() {
                        let b = &placed[j];
                        if j > i
                            && a.0 != b.0
                            && (a.1 - b.1).abs() <= 6
                            && (a.2 - b.2).abs() <= 6
                            && decor_same_room((a.1, a.2), (b.1, b.2), at)
                        {
                            *self.pairs.entry((a.0.min(b.0), a.0.max(b.0))).or_default() += 1;
                        }
                    }
                }
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.total.is_empty()
    }
}
