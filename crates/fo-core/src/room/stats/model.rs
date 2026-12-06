use super::super::*;

impl WallStats {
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
