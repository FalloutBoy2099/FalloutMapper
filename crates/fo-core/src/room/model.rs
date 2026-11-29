use super::*;

impl StyleModel {
    /// Famille de sol la plus observée à l'intérieur près de ces murs, et uniquement ses tuiles observées.
    pub fn floor_choice(&self, names: &[String]) -> Option<(String, Vec<u16>)> {
        Self::tile_choice(&self.floors, names)
    }

    pub fn roof_choice(&self, names: &[String]) -> Option<(String, Vec<u16>)> {
        Self::tile_choice(&self.roofs, names)
    }

    fn tile_choice(counts: &BTreeMap<u16, u32>, names: &[String]) -> Option<(String, Vec<u16>)> {
        let mut families: BTreeMap<String, u64> = BTreeMap::new();
        for (&id, &n) in counts {
            if let Some(name) = names.get(id as usize) {
                *families
                    .entry(crate::tile_stats::family_of(name))
                    .or_default() += u64::from(n);
            }
        }
        let family = families
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))?
            .0;
        let ids = counts
            .keys()
            .copied()
            .filter(|&id| {
                names
                    .get(id as usize)
                    .is_some_and(|n| crate::tile_stats::family_of(n) == family)
            })
            .collect();
        Some((family, ids))
    }
    /// Pièce d'angle de cette sorte pour une colonne de parité `par` (à défaut, celle de l'autre parité).
    pub fn corner(&self, kind: u8, par: u32) -> Option<u32> {
        self.corners
            .get(&(kind, (par % 2) as u8))
            .or_else(|| self.corners.get(&(kind, ((par + 1) % 2) as u8)))
            .copied()
    }

    /// Pièce qui suit une pièce d'angle le long de `axis` : (pas, pièce).
    pub fn after_corner(&self, axis: Axis, par: u32, corner: u32) -> Option<(u32, u32)> {
        self.corner_next
            .get(&(axis, (par % 2) as u8, corner))
            .map(|&(s, b)| (u32::from(s), b))
            .or_else(|| self.next(axis, (par % 2) as u8, corner))
    }

    /// Renseigne la largeur du dessin de chaque pièce connue (`width(fid)`), pour repérer les murs qui laisseraient des trous.
    pub fn set_widths(&mut self, width: &dyn Fn(u32) -> Option<u32>) {
        let fids: Vec<u32> = self.pids.keys().copied().collect();
        self.widths = fids
            .into_iter()
            .filter_map(|f| width(f).map(|w| (f, w)))
            .collect();
    }

    /// Mur dont toutes les pièces sont espacées de 2 hexagones avec des dessins trop étroits pour se toucher : on y ajoute la
    /// suite d'en face (décalée d'un hexagone) pour que le mur soit plein. `start` : position (colonne ou ligne) de l'hexagone
    /// d'origine du mur, `len` : sa longueur, `first_off` : écart de sa première pièce.
    pub(super) fn fill_gaps(&self, axis: Axis, start: u32, len: u32, chain: Vec<Piece>) -> Vec<Piece> {
        if self.widths.is_empty()
            || chain.len() < 3
            || chain.windows(2).any(|w| w[1].0 - w[0].0 != 2)
        {
            return chain;
        }
        // Un pas de 2 hexagones fait 48 pixels le long des colonnes et 32 le long des lignes.
        let span = if axis == Axis::Col { 48.0 } else { 32.0 };
        let covered: f64 = chain
            .iter()
            .map(|p| f64::from(self.widths.get(&p.1).copied().unwrap_or(0)))
            .sum::<f64>()
            / chain.len() as f64;
        if covered >= span * 0.8 {
            return chain;
        }
        let first = chain[0].0;
        let par = ((start + first + 1) % 2) as u8;
        let (extra, _) = self.chain_from(
            axis,
            par,
            match self.start_candidates(axis, par).next() {
                Some(a) => a,
                None => return chain,
            },
            first + 1,
            len,
        );
        let mut merged = chain;
        merged.extend(extra);
        merged.sort_by_key(|p| p.0);
        merged.dedup_by_key(|p| p.0);
        merged
    }

    /// Écarte les suites ordinaires vues une seule fois. Les raccords de jonction
    /// restent disponibles au solveur : certains croisements du jeu sont uniques.
    pub fn strong_only(&self) -> StyleModel {
        let mut model = self.clone();
        model.weak.clear();
        let junctions: HashSet<u32> = model
            .corner_choices
            .values()
            .flatten()
            .map(|&(_, fid)| fid)
            .collect();
        for (&(_, _, first), edges) in &mut model.edges {
            edges.retain(|&(_, last, count)| {
                count >= MIN_COUNT || junctions.contains(&first) || junctions.contains(&last)
            });
        }
        model
    }

    /// Vrai si les deux murs peuvent être construits.
    pub fn is_usable(&self) -> bool {
        [Axis::Col, Axis::Row]
            .iter()
            .all(|&a| (0..2u8).any(|p| self.starts.contains_key(&(a, p))))
    }

    /// Combien de fois ce meuble a été vu près des murs de ce style.
    pub fn furniture_weight(&self, fid: u32) -> u32 {
        self.decor
            .iter()
            .filter(|d| !d.door && d.fid == fid)
            .map(|d| d.count)
            .sum()
    }

    /// Escaliers appris des cartes (monter, descendre), s'il y en a assez dans les deux sens.
    pub fn stairs(&self) -> Option<StairKinds> {
        self.stairs
    }

    /// Types de pièce appris pour ce style, du plus fourni au moins fourni.
    pub fn kinds(&self) -> &[RoomKind] {
        &self.kinds
    }

    /// Source lumineuse que l'on peut poser, si les cartes en contiennent assez.
    pub fn light(&self) -> Option<RoomLight> {
        self.light
    }

    /// Nombre de variantes de fenêtre connues pour ce style.
    pub fn window_count(&self) -> usize {
        self.windows.len()
    }

    pub fn door_sample(&self) -> Option<(u32, u8)> {
        self.doorways.first().map(|(d, _)| (d.fid, d.orient))
    }
    pub fn window_sample(&self) -> Option<u32> {
        self.windows.first().map(|w| w.2)
    }

    /// Nombre de portes et d'objets de décor observés près des murs de ce style.
    pub fn decor_counts(&self) -> (usize, usize) {
        let doors = self.decor.iter().filter(|d| d.door).count();
        (doors, self.decor.len() - doors)
    }

    /// Prototype d'une pièce du style (ou d'un objet de décor observé).
    pub fn pid_of(&self, fid: u32) -> Option<u32> {
        self.pids.get(&fid).copied()
    }

    /// Voisin de `piece` le long de `axis` quand elle est sur une position de parité `par` : (pas, pièce).
    pub fn next(&self, axis: Axis, par: u8, piece: u32) -> Option<(u32, u32)> {
        let k = (axis, par % 2, piece);
        self.strong
            .get(&k)
            .or_else(|| self.weak.get(&k))
            .map(|&(s, b)| (s as u32, b))
    }

    /// Pièces de départ possibles le long de `axis`, de la plus observée à la moins observée.
    pub fn start_candidates(&self, axis: Axis, par: u8) -> impl Iterator<Item = u32> + '_ {
        self.starts
            .get(&(axis, par % 2))
            .into_iter()
            .flatten()
            .map(|&(_, a)| a)
    }

    /// Mur de `len` hexagones le long de `axis` dont la première pièce est `first`, posée à l'écart `offset` du début et
    /// sur une position de parité `par0`. Renvoie les pièces et `true` si l'enchaînement s'est arrêté faute de données
    /// avant d'atteindre la longueur.
    pub fn chain_from(
        &self,
        axis: Axis,
        par0: u8,
        first: u32,
        offset: u32,
        len: u32,
    ) -> (Vec<Piece>, bool) {
        let mut out = Vec::new();
        let (mut cur, mut off, mut par) = (first, offset, par0 % 2);
        while off < len {
            out.push((off, cur));
            let Some((step, next)) = self.next(axis, par, cur) else {
                return (out, true);
            };
            off += step;
            par = (par + step as u8) % 2;
            cur = next;
        }
        (out, false)
    }

    /// Mur de `len` hexagones qui commence par la pièce de départ la plus observée pour cette parité.
    pub fn chain(&self, axis: Axis, par0: u8, len: u32) -> (Vec<Piece>, bool) {
        match self.start_candidates(axis, par0).next() {
            Some(first) => self.chain_from(axis, par0, first, 0, len),
            None => (Vec::new(), true),
        }
    }
}
