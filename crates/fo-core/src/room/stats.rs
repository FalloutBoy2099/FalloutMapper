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

    /// Modèle d'un style : seules les pièces pour lesquelles `in_style` est vrai sont considérées.
    pub fn model(&self, in_style: &dyn Fn(u32) -> bool) -> StyleModel {
        let strict = self.model_with(in_style, true);
        // Un style dont les pièces servent indifféremment sur les deux axes n'a pas d'enchaînement une fois le tri fait : on le garde tel quel.
        if strict.is_usable() {
            strict
        } else {
            self.model_with(in_style, false)
        }
    }

    fn model_with(&self, in_style: &dyn Fn(u32) -> bool, by_axis: bool) -> StyleModel {
        let mut m = StyleModel {
            floors: self.floors.for_style(in_style),
            roofs: self.floors.roofs_for_style(in_style),
            ..Default::default()
        };
        // Une pièce de mur sert surtout sur un axe (son dessin est de face ou de profil) : on ne la laisse pas enchaîner sur l'autre
        // à cause de quelques couples rares (deux murs parallèles, une cloison…), sans quoi un mur se compose de pièces tournées du
        // mauvais côté et laisse des trous.
        let axis_use = |fid: u32| -> (u32, u32) {
            let sum = |t: &HashMap<Key, u32>| {
                t.iter()
                    .filter(|(k, _)| k.2 == fid || k.3 == fid)
                    .map(|(_, n)| *n)
                    .sum::<u32>()
            };
            (sum(&self.col), sum(&self.row))
        };
        let fits = |axis: Axis, fid: u32| {
            let (c, r) = axis_use(fid);
            let (own, other) = if axis == Axis::Col { (c, r) } else { (r, c) };
            !by_axis || own * 3 >= other
        };
        for (axis, table) in [(Axis::Col, &self.col), (Axis::Row, &self.row)] {
            // Pour chaque (parité, pièce, pas) : la pièce suivante la plus fréquente ; puis le pas. Dans un mur continu, les
            // couples à 2 hexagones sont aussi nombreux que ceux à 1 : on garde le pas de 1 dès qu'il atteint la moitié de
            // l'effectif du pas de 2.
            let mut per_step: BTreeMap<(u8, u32, u8), (u32, u32)> = BTreeMap::new();
            for (&(step, par, a, b), &n) in table {
                if !in_style(a) || !in_style(b) || !fits(axis, a) || !fits(axis, b) {
                    continue;
                }
                let e = per_step.entry((par, a, step)).or_insert((n, b));
                if n > e.0 || (n == e.0 && b < e.1) {
                    *e = (n, b);
                }
            }
            let mut best: BTreeMap<(u8, u32), (u32, u8, u32)> = BTreeMap::new();
            for (&(par, a, step), &(n, b)) in &per_step {
                let cand = (n, step, b);
                match best.get(&(par, a)) {
                    None => {
                        best.insert((par, a), cand);
                    }
                    // Le pas plus court est déjà retenu (ordre du BTreeMap) : le grand pas ne le remplace que s'il est plus de deux fois
                    // plus fréquent.
                    Some(&(n0, _, _)) if n > n0 * 2 => {
                        best.insert((par, a), cand);
                    }
                    Some(_) => {}
                }
            }
            for (&(par, a), &(n, step, b)) in &best {
                if n >= MIN_COUNT {
                    m.strong.insert((axis, par, a), (step, b));
                    m.starts.entry((axis, par)).or_default().push((n, a));
                } else {
                    m.weak.insert((axis, par, a), (step, b));
                }
            }
        }
        for list in m.starts.values_mut() {
            list.sort_by_key(|&(n, a)| (std::cmp::Reverse(n), a));
        }
        m.pids = self
            .pids
            .iter()
            .filter(|(f, _)| in_style(**f))
            .map(|(&f, &p)| (f, p))
            .collect();
        // Pièce d'angle la plus courante par sorte et parité de colonne.
        let mut best_corner: HashMap<(u8, u8), (u32, u32)> = HashMap::new();
        for (&(kind, par, fid), &n) in &self.corners {
            // Une vraie pièce d'angle sert surtout d'angle : une pièce courante qui touche parfois un mur perpendiculaire n'en est pas une.
            let seen = self.total.get(&fid).copied().unwrap_or(1).max(1);
            let as_corner: u32 = self
                .corners
                .iter()
                .filter(|(k, _)| k.0 == kind && k.2 == fid)
                .map(|(_, c)| *c)
                .sum();
            if !in_style(fid) || as_corner == 0 {
                continue;
            }
            // La spécificité distingue un angle rare d'un mur droit très courant
            // qui touche accidentellement une cloison. Un angle peut aussi avoir
            // été classé comme jonction dans d'autres bâtiments.
            let score = (u64::from(n) * u64::from(n) * 1024 / u64::from(seen)) as u32;
            m.corner_choices
                .entry((kind, par))
                .or_default()
                .push((score, fid));
            let e = best_corner.entry((kind, par)).or_insert((score, fid));
            if score > e.0 || (score == e.0 && fid < e.1) {
                *e = (score, fid);
            }
        }
        m.corners = best_corner.into_iter().map(|(k, (_, f))| (k, f)).collect();
        for choices in m.corner_choices.values_mut() {
            choices.sort_by_key(|&(score, fid)| (std::cmp::Reverse(score), fid));
            choices.truncate(4);
        }
        // Garder les alternatives : la transition la plus fréquente n'est pas
        // nécessairement celle qui rejoint l'angle à la longueur demandée.
        for (axis, table) in [(Axis::Col, &self.col), (Axis::Row, &self.row)] {
            for (&(step, par, a, b), &count) in table {
                if in_style(a) && in_style(b) {
                    m.edges
                        .entry((axis, par, a))
                        .or_default()
                        .push((step, b, count));
                }
            }
        }
        for edges in m.edges.values_mut() {
            edges.sort_by_key(|&(step, fid, count)| (std::cmp::Reverse(count), step, fid));
        }
        // Voisine d'une pièce d'angle : le couple (pas, pièce) le plus courant, sans préférer le pas de 1 comme pour un mur continu (une pièce d'angle
        // couvre souvent deux hexagones, et la pièce qui la suit est alors à 2).
        let corner_fids: HashSet<u32> = m.corners.values().copied().collect();
        for (axis, table) in [(Axis::Col, &self.col), (Axis::Row, &self.row)] {
            let mut best: HashMap<(u8, u32), (u32, u8, u32)> = HashMap::new();
            for (&(step, par, a, b), &n) in table {
                if !corner_fids.contains(&a) || !in_style(a) || !in_style(b) {
                    continue;
                }
                let e = best.entry((par, a)).or_insert((n, step, b));
                if n > e.0 || (n == e.0 && (step, b) < (e.1, e.2)) {
                    *e = (n, step, b);
                }
            }
            for ((par, a), (_, step, b)) in best {
                m.corner_next.insert((axis, par, a), (step, b));
            }
        }
        let mut merged: BTreeMap<MergedDecorKey, u32> = BTreeMap::new();
        for (&(wall, axis, par, dr, dc, fid, orient, door), &n) in &self.decor {
            if in_style(wall) {
                *merged
                    .entry((wall, axis, par, dr, dc, fid, orient, door))
                    .or_default() += n;
            }
        }
        m.decor = merged
            .into_iter()
            .map(
                |((wall, axis, par, dr, dc, fid, orient, door), count)| Decor {
                    wall,
                    axis: if axis == 0 { Axis::Col } else { Axis::Row },
                    par,
                    dr,
                    dc,
                    fid,
                    orient,
                    door,
                    count,
                },
            )
            .collect();
        // Les plus fréquents d'abord ; on en garde assez pour varier sans alourdir.
        m.decor.sort_by_key(|d| (std::cmp::Reverse(d.count), d.fid));
        m.decor.truncate(600);
        // Certains jambages (ENCDOR…) appartiennent à une autre famille d'art.
        // Ne retenir hors du style que les pièces associées de façon répétée à
        // cette porte, et non les murs ordinaires des pièces voisines.
        let mut associated: HashMap<(u32, u32), u32> = HashMap::new();
        for (d, &count) in &self.doorways {
            let fids: HashSet<_> = d
                .walls
                .iter()
                .map(|p| p.1)
                .chain(d.frame_walls.iter().map(|p| p.2))
                .collect();
            for fid in fids {
                *associated.entry((d.fid, fid)).or_default() += count;
            }
        }
        let frame_for = |door, fid| {
            associated.get(&(door, fid)).is_some_and(|&n| {
                n >= MIN_COUNT && n * 4 >= self.total.get(&fid).copied().unwrap_or(u32::MAX)
            })
        };
        m.doorways = self
            .doorways
            .iter()
            .filter(|(d, _)| {
                d.walls.first().is_some_and(|p| in_style(p.1))
                    && d.walls.last().is_some_and(|p| in_style(p.1))
                    && d.walls
                        .iter()
                        .all(|p| in_style(p.1) || frame_for(d.fid, p.1))
            })
            .map(|(d, &n)| {
                let mut d = d.clone();
                d.frame_walls
                    .retain(|p| !in_style(p.2) && frame_for(d.fid, p.2));
                (d, n)
            })
            .collect();
        m.doorways.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        for (d, _) in &m.doorways {
            if let Some(&pid) = self.decor_pids.get(&d.fid) {
                m.pids.insert(d.fid, pid);
            }
            for fid in d
                .walls
                .iter()
                .map(|p| p.1)
                .chain(d.frame_walls.iter().map(|p| p.2))
            {
                if let Some(&pid) = self.pids.get(&fid) {
                    m.pids.insert(fid, pid);
                }
            }
        }
        for d in &m.decor {
            if let Some(&p) = self.decor_pids.get(&d.fid) {
                m.pids.insert(d.fid, p);
            }
        }
        // Types de pièce : autour de chaque meuble fréquent, ceux qu'on trouve à côté bien plus souvent que par hasard.
        {
            const MIN_PAIRS: u32 = 8;
            const MIN_LIFT: f64 = 10.0;
            const MIN_MEMBERS: usize = 2;
            let mut furniture: Vec<(u32, u32)> = m
                .decor
                .iter()
                .filter(|d| !d.door)
                .fold(HashMap::new(), |mut acc: HashMap<u32, u32>, d| {
                    *acc.entry(d.fid).or_default() += d.count;
                    acc
                })
                .into_iter()
                .collect();
            furniture.sort_by_key(|&(f, n)| (std::cmp::Reverse(n), f));
            let total = self.furniture_total.max(1) as f64;
            let mut taken: HashSet<u32> = HashSet::new();
            for &(seed, n) in &furniture {
                if taken.contains(&seed) {
                    continue;
                }
                let seed_count =
                    self.furniture_count.get(&seed).copied().unwrap_or(1).max(1) as f64;
                let mut members: Vec<u32> = vec![seed];
                for &(g, _) in &furniture {
                    if g == seed || taken.contains(&g) {
                        continue;
                    }
                    let g_count = self.furniture_count.get(&g).copied().unwrap_or(1).max(1) as f64;
                    // Un meuble « pivot » ne doit pas réunir deux ensembles qui ne
                    // coexistent jamais : chaque membre doit être compatible.
                    let fits = |f: &u32| {
                        let pair = self
                            .pairs
                            .get(&((*f).min(g), (*f).max(g)))
                            .copied()
                            .unwrap_or(0);
                        let count = if *f == seed {
                            seed_count
                        } else {
                            self.furniture_count.get(f).copied().unwrap_or(1).max(1) as f64
                        };
                        pair >= MIN_PAIRS
                            && f64::from(pair) * total / (count * g_count * 2.0) >= MIN_LIFT
                    };
                    if members.iter().all(fits) {
                        members.push(g);
                    }
                }
                if members.len() >= MIN_MEMBERS {
                    let count = members
                        .iter()
                        .map(|f| furniture.iter().find(|x| x.0 == *f).map_or(0, |x| x.1))
                        .sum();
                    taken.extend(members.iter().copied());
                    m.kinds.push(RoomKind {
                        seed,
                        members: Arc::new(members.into_iter().collect()),
                        count,
                    });
                } else {
                    let _ = n;
                }
            }
        }
        // Escaliers : les plus courants pour monter et pour descendre.
        let best = |up: bool| {
            self.stairs
                .iter()
                .filter(|((u, _, _), _)| *u == up)
                .max_by_key(|((_, f, p), n)| (**n, std::cmp::Reverse((*f, *p))))
                .map(|((_, f, p), _)| (*f, *p))
        };
        if let (Some((up_fid, up_pid)), Some((down_fid, down_pid))) = (best(true), best(false)) {
            m.stairs = Some(StairKinds {
                up_fid,
                up_pid,
                down_fid,
                down_pid,
            });
            m.pids.insert(up_fid, up_pid);
            m.pids.insert(down_fid, down_pid);
        }
        // Lumière : le décor lumineux le plus courant des cartes (hors style), et son écart habituel.
        const MIN_LIGHTS: u32 = 20;
        if let Some((&fid, &(n, pid))) = self
            .lights
            .iter()
            .max_by_key(|(f, (n, _))| (*n, std::cmp::Reverse(**f)))
            && n >= MIN_LIGHTS
        {
            let mut gaps = self.light_gaps.get(&fid).cloned().unwrap_or_default();
            gaps.sort_unstable();
            let median_px = gaps.get(gaps.len() / 2).copied().unwrap_or(110) as u32;
            // Un hexagone fait en moyenne une vingtaine de pixels de centre à centre.
            // Réglage le plus courant pour cette source (le prototype peut en prévoir un autre).
            let (distance, intensity) = self
                .light_params
                .iter()
                .filter(|((f, _, _), _)| *f == fid)
                .max_by_key(|((_, d, i), n)| (**n, std::cmp::Reverse((*d, *i))))
                .map_or((3, 65_536), |((_, d, i), _)| (*d, *i));
            m.light = Some(RoomLight {
                fid,
                spacing: (median_px / 22).clamp(3, 8),
                distance,
                intensity,
            });
            m.pids.insert(fid, pid);
        }
        // Fenêtres : pièces du style qui laissent presque toujours passer la lumière, dans un style qui est surtout plein
        // (dans une clôture, tout laisse passer la lumière : rien n'y est une fenêtre).
        let mut lit_total: HashMap<u32, u32> = HashMap::new();
        for (&(fid, _, _), &n) in &self.see_thru {
            *lit_total.entry(fid).or_default() += n;
        }
        let style_total: u32 = self
            .total
            .iter()
            .filter(|(f, _)| in_style(**f))
            .map(|(_, n)| *n)
            .sum();
        let style_lit: u32 = lit_total
            .iter()
            .filter(|(f, _)| in_style(**f))
            .map(|(_, n)| *n)
            .sum();
        if style_total > 0 && style_lit * 100 < style_total * 35 {
            for (&(fid, axis, par), &n) in &self.see_thru {
                let uses = self.total.get(&fid).copied().unwrap_or(0);
                if in_style(fid)
                    && n >= MIN_COUNT
                    && lit_total[&fid] * 10 >= uses * 6
                    && m.pids.contains_key(&fid)
                {
                    m.windows
                        .push((if axis == 0 { Axis::Col } else { Axis::Row }, par, fid, n));
                }
            }
            m.windows
                .sort_by_key(|w| (std::cmp::Reverse(w.3), w.2, w.1));
        }
        m
    }

    /// Ensembles de pièces, du plus employé au moins employé. Deux pièces sont dans le même ensemble quand elles se touchent
    /// dans les cartes (à `MIN_COUNT` reprises au moins) et appartiennent à la même famille d'art ; les préfixes des différentes
    /// fonctions d'un mur d'Abri sont regroupés. Un ensemble n'est conservé que
    /// s'il contient des enchaînements dans les deux sens. `names` est le contenu de `walls.lst`.
    pub fn sets(&self, names: &[String]) -> Vec<WallSet> {
        let prefix = |fid: u32| {
            names
                .get((fid & 0x00FF_FFFF) as usize)
                .map(|n| wall_family(n))
                .unwrap_or_default()
        };
        let ids: Vec<u32> = self
            .total
            .keys()
            .copied()
            .filter(|&f| !prefix(f).is_empty())
            .collect();
        let index: HashMap<u32, usize> = ids.iter().enumerate().map(|(i, &f)| (f, i)).collect();
        let mut parent: Vec<usize> = (0..ids.len()).collect();
        fn find(parent: &mut [usize], mut x: usize) -> usize {
            while parent[x] != x {
                parent[x] = parent[parent[x]];
                x = parent[x];
            }
            x
        }
        let mut edges: Vec<(usize, usize, bool)> = Vec::new();
        for (is_col, table) in [(true, &self.col), (false, &self.row)] {
            for (&(_, _, a, b), &n) in table {
                let (Some(&ia), Some(&ib)) = (index.get(&a), index.get(&b)) else {
                    continue;
                };
                if n >= MIN_COUNT && prefix(a) == prefix(b) {
                    edges.push((ia, ib, is_col));
                }
            }
        }
        for &(a, b, _) in &edges {
            let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
            if ra != rb {
                parent[rb] = ra;
            }
        }
        let mut axes: HashMap<usize, (bool, bool)> = HashMap::new();
        for &(a, _, is_col) in &edges {
            let e = axes.entry(find(&mut parent, a)).or_default();
            if is_col {
                e.0 = true;
            } else {
                e.1 = true;
            }
        }
        let mut groups: HashMap<usize, Vec<u32>> = HashMap::new();
        for (i, &f) in ids.iter().enumerate() {
            groups.entry(find(&mut parent, i)).or_default().push(f);
        }
        let mut out: Vec<WallSet> = groups
            .into_iter()
            .filter(|(root, _)| axes.get(root) == Some(&(true, true)))
            .map(|(_, members)| {
                let count: u32 = members.iter().map(|f| self.total[f]).sum();
                let rep = members
                    .iter()
                    .copied()
                    .max_by_key(|f| (self.total[f], std::cmp::Reverse(*f)))
                    .unwrap_or(0);
                let label = names
                    .get((rep & 0x00FF_FFFF) as usize)
                    .map(|n| {
                        n.trim_end_matches(".frm")
                            .trim_end_matches(".FRM")
                            .to_string()
                    })
                    .unwrap_or_else(|| format!("{rep:08X}"));
                WallSet {
                    rep,
                    label,
                    count,
                    members: Arc::new(members.into_iter().collect::<HashSet<u32>>()),
                }
            })
            .collect();
        out.sort_by_key(|s| (std::cmp::Reverse(s.count), s.label.clone()));
        out
    }
}
