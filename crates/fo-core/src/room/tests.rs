    use super::plan::{room_sizes, starts, wall_between};
    use super::stats::decor_same_room;
    use super::*;

    #[test]
    fn manual_windows_use_axis_parity_and_keep_both_neighbors() {
        let mut model = StyleModel::default();
        model.windows.push((Axis::Col, 0, 9, 20));
        model.edges.insert((Axis::Col, 1, 1), vec![(1, 9, 20)]);
        model.edges.insert((Axis::Col, 0, 9), vec![(1, 2, 20)]);
        let h = 51 * 200 + 52;
        let old = vec![(h - 1, 1), (h, 3), (h + 1, 2)];
        let plan = opening_at(&model, &old, h, true).unwrap();
        assert_eq!(plan.walls, vec![(h - 1, 1), (h, 9), (h + 1, 2)]);
        assert_eq!(plan.windows, 1);
    }

    #[test]
    fn joining_walls_requires_a_corner_compatible_with_both_axes() {
        let h = 100 * 200 + 50;
        let mut model = StyleModel::default();
        model.corner_choices.insert((3, 0), vec![(10, 9)]);
        model.edges.insert((Axis::Col, 0, 9), vec![(1, 1, 10)]);
        let mut walls = vec![(h, 3), (h + 1, 1), (h + 200, 2)];
        join_wall_corners(&model, &mut walls, &[h]);
        assert_eq!(walls[0].1, 3);
        model.edges.insert((Axis::Row, 0, 9), vec![(1, 2, 10)]);
        join_wall_corners(&model, &mut walls, &[h]);
        assert_eq!(walls[0].1, 9);
    }

    fn put(t: &mut HashMap<Key, u32>, step: u8, par: u8, a: u32, b: u32, n: u32) {
        *t.entry((step, par, a, b)).or_default() += n;
    }

    /// Statistiques synthétiques : le long des colonnes A↔B alternent à 1 hexagone (A sur parité 0) ; le long des lignes
    /// C↔D alternent aussi, mais le coin A est suivi d'un C.
    fn stats() -> WallStats {
        let mut s = WallStats::default();
        put(&mut s.col, 1, 0, 0xA, 0xB, 5);
        put(&mut s.col, 1, 1, 0xB, 0xA, 5);
        // Le long des lignes, le coin A (ligne paire) est suivi de C (ligne impaire), puis C↔D alternent.
        put(&mut s.row, 1, 1, 0xC, 0xD, 5);
        put(&mut s.row, 1, 0, 0xD, 0xC, 5);
        put(&mut s.row, 1, 0, 0xA, 0xC, 5);
        // Bruit isolé, sous le seuil.
        put(&mut s.col, 1, 0, 0xA, 0xE, 1);
        for f in [0xA, 0xB, 0xC, 0xD, 0xE] {
            s.total.insert(f, 10);
            s.pids.insert(f, 0x0300_0000 + f);
        }
        s
    }

    fn fids(p: &[Piece]) -> Vec<u32> {
        p.iter().map(|x| x.1).collect()
    }

    #[test]
    fn style_prefix_is_the_leading_letters() {
        assert_eq!(style_of("FEN7000.FRM"), "fen");
        assert_eq!(style_of("ybk1011.frm"), "ybk");
        assert_eq!(style_of("7up.frm"), "");
    }

    #[test]
    fn vault_axes_corners_and_door_frames_are_one_wall_family() {
        for name in [
            "VA1000.FRM",
            "vb4000.frm",
            "vcn1000.frm",
            "vt1000.frm",
            "vd1000.frm",
        ] {
            assert_eq!(wall_family(name), wall_family("va5001.frm"));
        }
        assert_ne!(wall_family("va5001.frm"), wall_family("VWLA000.FRM"));
        assert_ne!(wall_family("va5001.frm"), wall_family("velvdr01.frm"));
    }

    #[test]
    fn chains_alternate_with_the_parity() {
        let m = stats().model(&|_| true);
        assert!(m.is_usable());
        let (c, short) = m.chain(Axis::Col, 0, 5);
        assert_eq!(fids(&c), vec![0xA, 0xB, 0xA, 0xB, 0xA]);
        assert!(!short);
        assert_eq!(
            c.iter().map(|p| p.0).collect::<Vec<_>>(),
            vec![0, 1, 2, 3, 4]
        );
        assert_eq!(fids(&m.chain(Axis::Col, 1, 3).0), vec![0xB, 0xA, 0xB]);
        assert_eq!(m.pid_of(0xA), Some(0x0300_000A));
    }

    #[test]
    fn two_hex_steps_are_followed() {
        let mut s = WallStats::default();
        put(&mut s.col, 2, 0, 0x1, 0x2, 4);
        put(&mut s.col, 2, 0, 0x2, 0x1, 4);
        put(&mut s.row, 1, 0, 0x3, 0x3, 4);
        put(&mut s.row, 1, 1, 0x3, 0x3, 4);
        for f in [0x1, 0x2, 0x3] {
            s.total.insert(f, 9);
            s.pids.insert(f, f);
        }
        let m = s.model(&|_| true);
        let (c, short) = m.chain(Axis::Col, 0, 8);
        assert!(!short);
        assert_eq!(
            c,
            vec![(0, 0x1), (2, 0x2), (4, 0x1), (6, 0x2)],
            "une pièce tous les 2 hexagones"
        );
    }

    #[test]
    fn a_continuous_wall_keeps_the_one_hex_step() {
        let mut s = WallStats::default();
        // Mur continu A,B,A,B… : les couples à 2 hexagones (A→A) sont aussi nombreux que ceux à 1 (A→B).
        put(&mut s.col, 1, 0, 0xA, 0xB, 9);
        put(&mut s.col, 1, 1, 0xB, 0xA, 9);
        put(&mut s.col, 2, 0, 0xA, 0xA, 10);
        put(&mut s.col, 2, 1, 0xB, 0xB, 10);
        put(&mut s.row, 1, 0, 0xA, 0xA, 9);
        put(&mut s.row, 1, 1, 0xA, 0xA, 9);
        for f in [0xA, 0xB] {
            s.total.insert(f, 30);
        }
        let m = s.model(&|_| true);
        assert_eq!(
            m.chain(Axis::Col, 0, 4).0,
            vec![(0, 0xA), (1, 0xB), (2, 0xA), (3, 0xB)]
        );
    }

    #[test]
    fn a_chain_without_data_is_reported_short() {
        let mut s = stats();
        s.col.retain(|k, _| k.2 != 0xB);
        let m = s.model(&|_| true);
        let (c, short) = m.chain(Axis::Col, 0, 6);
        assert!(short);
        assert_eq!(fids(&c), vec![0xA, 0xB]);
    }

    #[test]
    fn style_filter_excludes_other_pieces() {
        let m = stats().model(&|f| f == 0xA || f == 0xB);
        assert!(!m.is_usable(), "aucun enchaînement de lignes dans ce style");
        assert!(m.pid_of(0xC).is_none());
    }

    #[test]
    fn room_plan_makes_an_l_of_walls_from_the_corner_and_a_floor_rectangle() {
        let m = stats().model(&|_| true);
        let corner = 100 * 200 + 50; // ligne 100, colonne 50 (colonne paire, ligne paire)
        let plan = plan_room(&m, corner, 3, 4);
        assert!(!plan.short);
        // 4 pièces à gauche (dont le coin A) puis les pièces du mur de droite, qui part du voisin du coin : C.
        assert_eq!(plan.walls[0], (corner, 0xA));
        assert_eq!(plan.walls[4], (corner + 200, 0xC));
        let mut hexes: Vec<u32> = plan.walls.iter().map(|w| w.0).collect();
        hexes.sort_unstable();
        hexes.dedup();
        assert_eq!(hexes.len(), plan.walls.len(), "pas de doublon");
        assert_eq!(plan.hexes.len(), 4 * 4);
        assert!(plan.walls.iter().all(|(h, _)| plan.hexes.contains(h)));
    }

    #[test]
    fn sets_group_touching_pieces_and_need_both_axes() {
        let names: Vec<String> = (0..0x30).map(|i| format!("nec{i:03}.frm")).collect();
        let mut s = stats();
        // Pièces d'une autre matière avec un seul axe : écartées.
        put(&mut s.col, 1, 0, 0x20, 0x21, 4);
        for f in [0x20, 0x21] {
            s.total.insert(f, 100);
        }
        let sets = s.sets(&names);
        assert!(sets.iter().all(|x| !x.members.contains(&0x20)));
        let set = sets
            .iter()
            .find(|x| x.members.contains(&0xA))
            .expect("A→C relie les colonnes et les lignes");
        assert!(
            set.members.contains(&0xB) && set.members.contains(&0xC) && set.members.contains(&0xD)
        );
        assert!(set.label.starts_with("nec"));
    }

    /// Statistiques avec du décor : un lit (0xB0) contre le mur de gauche (à 1 ligne, 1 colonne du mur) et une porte (0xD0) dans le
    /// mur de gauche (sur la ligne, 3 colonnes plus loin).
    fn stats_with_decor() -> WallStats {
        let mut s = stats();
        // Toutes les parités du mur A (0xA) : clé (mur, axe, parité, dr, dc, fid, orientation, porte).
        for par in 0..4u8 {
            s.decor.insert((0xA, 0, par, 1, 1, 0xB0, 2, false), 8);
            s.decor.insert((0xB, 0, par, 0, 3, 0xD0, 1, true), 8);
            s.decor.insert((0xC, 1, par, 2, 1, 0xB1, 3, false), 4);
        }
        for f in [0xB0, 0xB1, 0xD0] {
            s.decor_pids.insert(f, 0x0200_0000 + f);
        }
        for par in 0..2 {
            let side = if par == 0 { 0xB } else { 0xA };
            s.doorways.insert(
                Doorway {
                    axis: Axis::Col,
                    col_par: par,
                    fid: 0xD0,
                    orient: 1,
                    offset: (0, 0),
                    flags: 0,
                    walls: vec![(-1, side), (1, side)],
                    frame_walls: Vec::new(),
                },
                8,
            );
        }
        s
    }

    #[test]
    fn decor_is_aggregated_per_style_and_counted() {
        let m = stats_with_decor().model(&|_| true);
        assert_eq!(m.decor_counts(), (4, 8));
        assert_eq!(m.pid_of(0xB0), Some(0x0200_00B0));
        let none = stats_with_decor().model(&|f| f == 0xE);
        assert_eq!(
            none.decor_counts(),
            (0, 0),
            "aucun mur de ce style : pas de décor"
        );
    }

    #[test]
    fn furniture_and_a_door_stay_inside_the_room() {
        let m = stats_with_decor().model(&|_| true);
        let corner = 100 * 200 + 50;
        let opts = DecorOptions {
            door: true,
            furniture: 6,
            seed: 7,
            ..DecorOptions::default()
        };
        let plan = plan_room_with(&m, corner, 12, 12, &opts);
        assert!(!plan.furniture.is_empty(), "du mobilier est posé");
        let (c0, r0) = (50u32, 100u32);
        for p in &plan.furniture {
            let (c, r) = geom::hex_col_row(p.hex);
            assert!(
                c > c0 && c < c0 + 12 && r > r0 && r < r0 + 12,
                "{c},{r} est hors de l'intérieur"
            );
        }
        let mut hexes: Vec<u32> = plan
            .walls
            .iter()
            .map(|w| w.0)
            .chain(plan.doors.iter().map(|p| p.hex))
            .chain(plan.furniture.iter().map(|p| p.hex))
            .collect();
        let n = hexes.len();
        hexes.sort_unstable();
        hexes.dedup();
        assert_eq!(hexes.len(), n, "un seul objet par hexagone");
        assert_eq!(plan.doors.len(), 1);
        let door = plan.doors[0];
        assert!(
            plan.walls.iter().all(|w| w.0 != door.hex),
            "la porte remplace la pièce de mur"
        );
        assert_eq!(
            plan_room_with(&m, corner, 12, 12, &opts),
            plan,
            "même graine, même pièce"
        );
    }

    #[test]
    fn windows_replace_wall_pieces_in_a_solid_style_only() {
        let mut s = stats_with_decor();
        // Fenêtre 0xF0 : observée 6 fois sur les murs de gauche (parité 0), et utilisée 6 fois en tout.
        s.see_thru.insert((0xF0, 0, 0), 6);
        s.see_thru.insert((0xF0, 0, 1), 6);
        s.total.insert(0xF0, 12);
        s.pids.insert(0xF0, 0x0300_00F0);
        for (par, neighbor) in [(0, 0xA), (1, 0xB)] {
            put(&mut s.col, 1, par, neighbor, 0xF0, 2);
            put(&mut s.col, 1, 1 - par, 0xF0, neighbor, 2);
        }
        for f in [0xA, 0xB, 0xC, 0xD, 0xE] {
            s.total.insert(f, 200);
        }
        let m = s.model(&|_| true);
        assert!(m.window_count() > 0);
        let opts = DecorOptions {
            windows: 2,
            seed: 3,
            ..DecorOptions::default()
        };
        let plan = plan_room_with(&m, 100 * 200 + 50, 12, 14, &opts);
        assert_eq!(plan.windows, 2);
        assert_eq!(plan.walls.iter().filter(|w| w.1 == 0xF0).count(), 2);
        assert!(
            plan.walls.first().is_some_and(|w| w.1 != 0xF0),
            "pas de fenêtre dans le coin"
        );
        // Dans un style où presque tout laisse passer la lumière (clôture), il n'y a pas de fenêtre.
        let mut fence = s.clone();
        for f in [0xA, 0xB, 0xC, 0xD, 0xE] {
            fence.see_thru.insert((f, 0, 0), 200);
        }
        assert_eq!(fence.model(&|_| true).window_count(), 0);
    }

    #[test]
    fn room_kinds_group_furniture_that_appears_together() {
        let mut s = stats_with_decor();
        // Un lit (0xB0), une table de nuit (0xB1, déjà dans les statistiques) et une armoire (0xB2) vont ensemble ; 0xC0 est ailleurs.
        for par in 0..4u8 {
            s.decor.insert((0xA, 0, par, 1, 2, 0xB2, 1, false), 6);
            s.decor.insert((0xA, 0, par, 1, 3, 0xC0, 1, false), 6);
        }
        for f in [0xB2, 0xC0] {
            s.decor_pids.insert(f, 0x0200_0000 + f);
        }
        for (f, n) in [(0xB0, 30), (0xB1, 30), (0xB2, 30), (0xC0, 30), (0xD1, 400)] {
            s.furniture_count.insert(f, n);
        }
        s.furniture_total = 2000;
        s.pairs.insert((0xB0, 0xB1), 25);
        s.pairs.insert((0xB0, 0xB2), 22);
        s.pairs.insert((0xB1, 0xB2), 20);
        s.pairs.insert((0xB0, 0xC0), 1);
        // La table de nuit existe aussi près d'un meuble d'un autre ensemble,
        // mais ce dernier ne doit pas rejoindre le groupe du lit.
        s.pairs.insert((0xB1, 0xC0), 25);
        let m = s.model(&|_| true);
        let kind = m.kinds().first().expect("un type de pièce");
        assert_eq!(kind.seed, 0xB0);
        assert!(
            kind.members.contains(&0xB1)
                && kind.members.contains(&0xB2)
                && !kind.members.contains(&0xC0)
        );
        let opts = DecorOptions {
            furniture: 12,
            kind: Some(0),
            seed: 11,
            ..DecorOptions::default()
        };
        let plan = plan_room_with(&m, 100 * 200 + 50, 14, 14, &opts);
        assert!(!plan.furniture.is_empty());
        assert!(
            plan.furniture.iter().all(|p| kind.members.contains(&p.fid)),
            "mobilier du type seulement : {:?}",
            plan.furniture
        );
        let any = plan_room_with(
            &m,
            100 * 200 + 50,
            14,
            14,
            &DecorOptions {
                furniture: 30,
                seed: 11,
                ..DecorOptions::default()
            },
        );
        assert!(
            any.furniture.iter().all(|p| kind.members.contains(&p.fid)),
            "le choix automatique garde un ensemble cohérent"
        );
    }

    #[test]
    fn furniture_learning_ignores_hidden_props_loose_items_and_lamps() {
        use crate::map::{MapObject, flags, word};
        let object = |fid, ty, subtype, col, row, flags_value| {
            let mut words = [0; crate::map::OBJECT_WORDS];
            words[word::TILE] = row * 200 + col;
            words[word::FID] = fid;
            words[word::PID] = (ty << 24) | fid;
            words[word::FLAGS] = flags_value;
            MapObject {
                words,
                extra: Vec::new(),
                inventory: Vec::new(),
                subtype,
            }
        };
        let mut lamp = object(3, 2, 5, 14, 11, 0);
        lamp.words[word::LIGHT_DISTANCE] = 4;
        lamp.words[word::LIGHT_INTENSITY] = 65536;
        let props = vec![
            object(1, 2, 5, 11, 11, 0),
            object(2, 2, 5, 12, 11, flags::HIDDEN as i32),
            lamp,
            object(4, 0, crate::formats::item_kind::WEAPON, 13, 11, 0),
            object(5, 0, crate::formats::item_kind::CONTAINER, 15, 11, 0),
        ];
        let walls: HashMap<_, _> = (10..=17).map(|c| ((c, 10), vec![0xA])).collect();
        let mut stats = WallStats::default();
        stats.add_decor(&props, &walls);
        assert_eq!(
            stats.decor.keys().map(|k| k.5).collect::<HashSet<_>>(),
            HashSet::from([1, 5])
        );
    }

    #[test]
    fn furniture_pairs_do_not_cross_partitions_or_depend_on_object_order() {
        use crate::map::{MapObject, word};
        let object = |fid, col| {
            let mut words = [0; crate::map::OBJECT_WORDS];
            words[word::TILE] = 11 * 200 + col;
            words[word::FID] = fid;
            words[word::PID] = 0x02000000 | fid;
            MapObject {
                words,
                extra: Vec::new(),
                inventory: Vec::new(),
                subtype: 5,
            }
        };
        let mut walls: HashMap<_, _> = (8..=18).map(|c| ((c, 10), vec![0xA])).collect();
        let props = vec![object(2, 13), object(1, 11)]; // reverse order, separate spatial bins
        let mut stats = WallStats::default();
        stats.add_decor(&props, &walls);
        assert_eq!(stats.pairs.get(&(1, 2)), Some(&1));
        walls.insert((12, 12), vec![0xC]); // partition has a normal two-hex panel gap
        assert!(!decor_same_room((11, 11), (13, 11), &walls));
        let mut partitioned = WallStats::default();
        partitioned.add_decor(&props, &walls);
        assert!(partitioned.pairs.is_empty());
    }

    #[test]
    fn generated_furniture_leaves_door_thresholds_free() {
        let model = stats_with_decor().model(&|_| true);
        for seed in 1..=24 {
            let plan = plan_room_with(
                &model,
                20050,
                12,
                12,
                &DecorOptions {
                    door: true,
                    furniture: 20,
                    seed,
                    ..DecorOptions::default()
                },
            );
            assert!(!plan.doors.is_empty());
            assert!(plan.furniture.iter().all(|p| {
                plan.doors
                    .iter()
                    .all(|d| geom::hex_distance(p.hex, d.hex) > 1)
            }));
        }
    }

    #[test]
    fn a_building_shares_partitions_and_connects_its_rooms() {
        let m = stats_with_decor().model(&|_| true);
        let corner = 100 * 200 + 50;
        let (rows, cols) = (8, 8);
        let opts = DecorOptions {
            furniture: 3,
            lights: false,
            seed: 9,
            ..DecorOptions::default()
        };
        let b = plan_building(&m, corner, 3, 2, rows, cols, &opts);
        let single = plan_room_with(
            &m,
            corner,
            rows,
            cols,
            &DecorOptions {
                front: true,
                ..opts.clone()
            },
        );
        assert!(
            b.walls.len() > 4 * single.walls.len() / 2,
            "six pièces : bien plus de murs qu'une"
        );
        // Aucun hexagone n'est occupé deux fois (cloisons partagées, pas doublées).
        let mut hexes: Vec<u32> = b
            .walls
            .iter()
            .map(|w| w.0)
            .chain(b.doors.iter().map(|p| p.hex))
            .chain(b.furniture.iter().map(|p| p.hex))
            .collect();
        let n = hexes.len();
        hexes.sort_unstable();
        hexes.dedup();
        assert_eq!(hexes.len(), n, "un seul objet par hexagone");
        // Portes : une par frontière entre pièces (3 × 2 pièces : 2 verticales par rangée × 2 rangées + 3 horizontales = 7) plus l'entrée.
        assert!(
            b.doors.len() + b.openings >= 7,
            "{} portes, {} passages",
            b.doors.len(),
            b.openings
        );
        assert!(
            b.openings > 0,
            "ces statistiques n'ont pas de porte pour le mur des lignes : des passages sont ouverts"
        );
        // L'entrée est sur la façade (dernière ligne ou dernière colonne du bâtiment).
        let (c_end, r_end) = (50 + 3 * cols - 1, 100 + 2 * (rows + 1) - 1);
        assert!(
            b.doors
                .iter()
                .any(|d| d.hex / 200 == r_end || d.hex % 200 == c_end),
            "porte d'entrée sur la façade"
        );
        // Tout reste dans le rectangle du bâtiment.
        for h in b
            .walls
            .iter()
            .map(|w| w.0)
            .chain(b.furniture.iter().map(|p| p.hex))
        {
            let (c, r) = (h % 200, h / 200);
            assert!(
                (50..=c_end).contains(&c) && (100..=r_end + 1).contains(&r),
                "{c},{r} hors du bâtiment"
            );
        }
        assert_eq!(
            plan_building(&m, corner, 3, 2, rows, cols, &opts),
            b,
            "même graine, même bâtiment"
        );
        // Un bâtiment 1×1 est la pièce simple, fermée sur ses quatre côtés.
        assert_eq!(
            plan_building(&m, corner, 1, 1, rows, cols, &opts),
            plan_room_with(
                &m,
                corner,
                rows,
                cols,
                &DecorOptions {
                    front: true,
                    ..opts.clone()
                }
            )
        );
    }

    #[test]
    fn varied_room_sizes_keep_partitions_aligned_and_never_overlap() {
        let m = stats_with_decor().model(&|_| true);
        let corner = 100 * 200 + 50;
        let opts = DecorOptions {
            vary_sizes: true,
            furniture: 2,
            lights: false,
            seed: 4,
            ..DecorOptions::default()
        };
        let b = plan_building(&m, corner, 3, 3, 8, 8, &opts);
        let fixed = plan_building(
            &m,
            corner,
            3,
            3,
            8,
            8,
            &DecorOptions {
                vary_sizes: false,
                ..opts.clone()
            },
        );
        assert_ne!(b.hexes.len(), fixed.hexes.len(), "les tailles changent");
        let mut seen: Vec<u32> = b
            .walls
            .iter()
            .map(|w| w.0)
            .chain(b.doors.iter().map(|p| p.hex))
            .chain(b.furniture.iter().map(|p| p.hex))
            .collect();
        let n = seen.len();
        seen.sort_unstable();
        let dups: Vec<(u32, u32, &str, &str)> = seen
            .windows(2)
            .filter(|w| w[0] == w[1])
            .map(|w| {
                let kind = |h: u32| {
                    if b.walls.iter().any(|x| x.0 == h) {
                        "mur"
                    } else if b.doors.iter().any(|x| x.hex == h) {
                        "porte"
                    } else {
                        "meuble"
                    }
                };
                let n_wall = b.walls.iter().filter(|x| x.0 == w[0]).count();
                (
                    w[0] % 200,
                    w[0] / 200,
                    kind(w[0]),
                    if n_wall > 1 { "mur x2" } else { "-" },
                )
            })
            .collect();
        seen.dedup();
        assert_eq!(seen.len(), n, "un seul objet par hexagone : {dups:?}");
        // Les rangées d'une même colonne ont la même largeur : les murs de droite sont alignés sur quelques colonnes seulement.
        let (mut rng, mut rng2) = (
            Rng(opts.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
            Rng(1),
        );
        let (w, d) = room_sizes(&mut rng, 3, 3, 8, 8, true);
        assert!(w.iter().all(|&x| x >= 5) && d.iter().all(|&x| x >= 4));
        assert_eq!(
            room_sizes(&mut rng2, 3, 2, 8, 6, false),
            (vec![8, 8, 8], vec![6, 6])
        );
        assert_eq!(starts(&[5, 8, 6], 0), vec![0, 5, 13]);
        assert_eq!(starts(&[4, 4], 1), vec![0, 5]);
    }

    #[test]
    fn two_floors_share_their_footprint_with_a_shared_size_seed() {
        let m = stats_with_decor().model(&|_| true);
        let corner = 100 * 200 + 50;
        let lower = DecorOptions {
            vary_sizes: true,
            seed: 11,
            ..DecorOptions::default()
        };
        let upper = DecorOptions {
            vary_sizes: true,
            seed: 99,
            size_seed: Some(11),
            ..DecorOptions::default()
        };
        let (a, b) = (
            plan_building(&m, corner, 3, 2, 8, 8, &lower),
            plan_building(&m, corner, 3, 2, 8, 8, &upper),
        );
        let (mut ha, mut hb) = (a.hexes.clone(), b.hexes.clone());
        ha.sort_unstable();
        hb.sort_unstable();
        assert_eq!(ha, hb, "même empreinte");
        // Sans graine de tailles commune, la même graine de pièces donnerait une autre empreinte.
        let other = plan_building(
            &m,
            corner,
            3,
            2,
            8,
            8,
            &DecorOptions {
                size_seed: None,
                ..upper.clone()
            },
        );
        let mut ho = other.hexes.clone();
        ho.sort_unstable();
        assert_ne!(ho, ha, "l'empreinte dépend bien de la graine des tailles");
    }

    #[test]
    fn stair_destination_matches_the_game_encoding() {
        // denbus1 : l'escalier de l'élévation 0 mène à l'élévation 1, hexagone 17066 ; l'autre revient à l'élévation 0, hexagone 16661.
        assert_eq!(stair_destination(1, 17_066), 738_214_570);
        assert_eq!(stair_destination(0, 16_661), 201_343_253);
        assert_eq!(stair_destination(2, 13_669), 1_275_082_085);
    }

    #[test]
    fn stairs_go_on_a_free_interior_hex_of_both_floors() {
        let mut s = stats_with_decor();
        s.stairs.insert((true, 0x0200_0166, 0x0200_0164), 9);
        s.stairs.insert((false, 0x0200_015E, 0x0200_015C), 7);
        let m = s.model(&|_| true);
        let corner = 100 * 200 + 50;
        let opts = DecorOptions {
            furniture: 6,
            lights: true,
            seed: 3,
            ..DecorOptions::default()
        };
        let lower = plan_building(&m, corner, 2, 1, 8, 8, &opts);
        let upper = plan_building(
            &m,
            corner,
            2,
            1,
            8,
            8,
            &DecorOptions {
                seed: 77,
                ..opts.clone()
            },
        );
        let st = plan_stairs(&m, &lower, &upper, 5).expect("des escaliers");
        let all = |p: &RoomPlan| -> Vec<u32> {
            p.walls
                .iter()
                .map(|w| w.0)
                .chain(p.doors.iter().map(|d| d.hex))
                .chain(p.furniture.iter().map(|f| f.hex))
                .chain(p.lights.iter().map(|l| l.hex))
                .collect()
        };
        for plan in [&lower, &upper] {
            assert!(
                !all(plan).contains(&st.hex) && !all(plan).contains(&st.arrive_up),
                "cases libres sur les deux étages"
            );
        }
        assert!(lower.hexes.contains(&st.hex) && upper.hexes.contains(&st.hex));
        assert_eq!(st.arrive_up, st.hex + 1);
        assert_eq!(
            plan_stairs(&m, &lower, &upper, 5),
            Some(st),
            "reproductible"
        );
        // Sans escaliers appris : rien.
        assert!(plan_stairs(&stats_with_decor().model(&|_| true), &lower, &upper, 5).is_none());
        // Un étage sans case commune libre : rien.
        assert!(plan_stairs(&m, &lower, &RoomPlan::default(), 5).is_none());
    }

    #[test]
    fn stairs_are_learned_by_direction() {
        let mut s = stats();
        s.stairs.insert((true, 0x0200_0166, 0x0200_0164), 9);
        s.stairs.insert((true, 0x0200_0170, 0x0200_0170), 2);
        s.stairs.insert((false, 0x0200_015E, 0x0200_015C), 7);
        let m = s.model(&|_| true);
        assert_eq!(
            m.stairs(),
            Some(StairKinds {
                up_fid: 0x0200_0166,
                up_pid: 0x0200_0164,
                down_fid: 0x0200_015E,
                down_pid: 0x0200_015C
            })
        );
        assert_eq!(m.pid_of(0x0200_0166), Some(0x0200_0164));
        let mut only_up = stats();
        only_up.stairs.insert((true, 1, 1), 5);
        assert_eq!(
            only_up.model(&|_| true).stairs(),
            None,
            "il faut les deux sens"
        );
    }

    #[test]
    fn furniture_still_found_when_the_wall_parity_has_no_example() {
        let mut s = stats();
        // Un seul meuble appris, sur des murs de parité 3 seulement ; la pièce est posée sur un coin de parité 0.
        s.decor.insert((0xA, 0, 3, 1, 1, 0xB0, 2, false), 9);
        s.decor_pids.insert(0xB0, 0x0200_00B0);
        let m = s.model(&|_| true);
        let plan = plan_room_with(
            &m,
            100 * 200 + 50,
            12,
            12,
            &DecorOptions {
                furniture: 3,
                seed: 5,
                ..DecorOptions::default()
            },
        );
        assert!(
            !plan.furniture.is_empty(),
            "le repli sans parité pose quand même du mobilier"
        );
    }

    #[test]
    fn light_sources_are_learned_and_placed_on_a_grid() {
        let mut s = stats_with_decor();
        s.lights.insert(0x15, (500, 0x0200_0015));
        s.lights.insert(0x0C, (30, 0x0200_000C));
        s.light_gaps.insert(0x15, vec![100, 110, 120, 110, 140]); // médiane 110 px → 5 hexagones
        s.light_params.insert((0x15, 3, 65_536), 480);
        s.light_params.insert((0x15, 8, 65_536), 20);
        let m = s.model(&|_| true);
        assert_eq!(
            m.light(),
            Some(RoomLight {
                fid: 0x15,
                spacing: 5,
                distance: 3,
                intensity: 65_536
            })
        );
        assert_eq!(m.pid_of(0x15), Some(0x0200_0015));
        let opts = DecorOptions {
            lights: true,
            ..DecorOptions::default()
        };
        let plan = plan_room_with(&m, 100 * 200 + 50, 14, 14, &opts);
        assert!(
            plan.lights.len() >= 4,
            "plusieurs sources dans une grande pièce : {}",
            plan.lights.len()
        );
        let small = plan_room_with(&m, 100 * 200 + 50, 8, 8, &opts);
        assert!(
            !small.lights.is_empty(),
            "au moins une source dans une pièce de taille moyenne"
        );
        for p in &plan.lights {
            let (c, r) = geom::hex_col_row(p.hex);
            assert!(
                c > 50 && c < 63 && r > 100 && r < 114,
                "à l'intérieur : {c},{r}"
            );
        }
        let few = plan_room_with(&m, 100 * 200 + 50, 4, 4, &opts);
        assert!(
            few.lights.len() <= 1,
            "peu de sources dans une petite pièce"
        );
        // Trop peu de sources observées : pas de lumière automatique.
        let mut rare = stats_with_decor();
        rare.lights.insert(0x15, (3, 0x0200_0015));
        assert_eq!(rare.model(&|_| true).light(), None);
    }

    #[test]
    fn front_walls_close_the_other_two_sides() {
        let m = stats_with_decor().model(&|_| true);
        let corner = 100 * 200 + 50;
        let (c0, r0, cols, rows) = (50u32, 100u32, 10u32, 8u32);
        let back = plan_room_with(&m, corner, rows, cols, &DecorOptions::default());
        let opts = DecorOptions {
            front: true,
            door: true,
            seed: 5,
            ..DecorOptions::default()
        };
        let plan = plan_room_with(&m, corner, rows, cols, &opts);
        assert!(
            plan.walls.len() > back.walls.len(),
            "des pièces de devant s'ajoutent"
        );
        let on_front_right =
            |h: u32| h / 200 == r0 + rows && (c0 + 1..c0 + cols).contains(&(h % 200));
        let on_front_left =
            |h: u32| h % 200 == c0 + cols - 1 && (r0 + 1..r0 + rows).contains(&(h / 200));
        assert!(plan.walls.iter().any(|w| on_front_right(w.0)));
        assert!(plan.walls.iter().any(|w| on_front_left(w.0)));
        let mut hexes: Vec<u32> = plan
            .walls
            .iter()
            .map(|w| w.0)
            .chain(plan.doors.iter().map(|p| p.hex))
            .collect();
        let n = hexes.len();
        hexes.sort_unstable();
        hexes.dedup();
        assert_eq!(hexes.len(), n, "un seul objet par hexagone");
        let door = plan.doors[0];
        assert!(
            on_front_right(door.hex) || on_front_left(door.hex),
            "avec des murs de devant, la porte est sur l'un d'eux : {}",
            door.hex
        );
        assert_eq!(plan_room_with(&m, corner, rows, cols, &opts), plan);
    }

    #[test]
    fn room_at_the_map_edge_is_clipped() {
        let m = stats().model(&|_| true);
        let plan = plan_room(&m, 199, 2, 5);
        assert!(plan.walls.iter().all(|(h, _)| *h < geom::HEX_COUNT));
        assert!(plan.walls.iter().all(|(h, _)| h % 200 == 199 || *h >= 199));
    }

    #[test]
    fn blockers_do_not_turn_a_corner_into_a_junction_or_skip_a_piece() {
        use crate::map::{MapObject, OBJECT_WORDS, flags, word};
        let wall = |c, r, fid, flags| {
            let mut o = MapObject {
                words: [0; OBJECT_WORDS],
                extra: Vec::new(),
                inventory: Vec::new(),
                subtype: -1,
            };
            o.words[word::PID] = 0x0300_0001;
            o.words[word::FID] = fid;
            o.words[word::TILE] = r * 200 + c;
            o.words[word::FLAGS] = flags;
            o
        };
        let mut map = Map::new_empty("walls", 1);
        map.objects[0] = vec![
            wall(50, 50, 1, 0),
            wall(51, 50, 2, 0),
            wall(52, 50, 3, 0),
            wall(50, 52, 4, 0),
            wall(50, 49, 5, flags::FLAT as i32),
            wall(49, 50, 6, flags::HIDDEN as i32),
        ];
        let mut stats = WallStats::default();
        stats.add_map(&map);
        assert_eq!(stats.corners.get(&(3, 0, 1)), Some(&1));
        assert!(!stats.total.contains_key(&5) && !stats.total.contains_key(&6));
        assert!(stats.col.contains_key(&(1, 0, 1, 2)));
        assert!(
            !stats.col.contains_key(&(2, 0, 1, 3)),
            "le voisin à deux cases n'est pas un raccord direct"
        );
        assert_eq!(
            stats.row.get(&(2, 0, 1, 4)),
            stats.row.get(&(2, 1, 1, 4)),
            "une translation en ligne préserve le raccord"
        );
    }

    #[test]
    fn wall_search_keeps_an_alternative_that_reaches_the_end_corner() {
        let mut m = StyleModel::default();
        m.edges
            .insert((Axis::Col, 0, 1), vec![(1, 2, 20), (1, 3, 5)]);
        m.edges.insert((Axis::Col, 1, 2), vec![(1, 5, 20)]);
        m.edges.insert((Axis::Col, 1, 3), vec![(1, 4, 5)]);
        assert_eq!(
            wall_between(&m, Axis::Col, 0, 1, 4, 2).unwrap().1,
            vec![(0, 1), (1, 3), (2, 4)]
        );
        assert!(
            wall_between(&m, Axis::Col, 0, 1, 4, 3).is_none(),
            "pas d'angle imposé à une distance non observée"
        );
    }

    #[test]
    fn a_broken_chain_after_a_corner_is_reported_short() {
        let mut m = stats().model(&|_| true);
        m.corners.insert((3, 0), 0xF);
        m.corner_next.insert((Axis::Col, 0, 0xF), (1, 0xE));
        m.corner_next.insert((Axis::Row, 0, 0xF), (1, 0xE));
        assert!(plan_room(&m, 20_050, 8, 8).short);
    }

    #[test]
    fn light_through_door_jamb_is_not_a_single_panel_window() {
        let mut s = stats();
        s.see_thru.insert((0xF0, 0, 0), 10);
        s.total.insert(0xF0, 10);
        s.pids.insert(0xF0, 0x0300_00F0);
        for fid in [0xA, 0xB, 0xC, 0xD] {
            s.total.insert(fid, 200);
        }
        let m = s.model(&|_| true);
        assert!(m.window_count() > 0);
        let plan = plan_room_with(
            &m,
            20_050,
            12,
            14,
            &DecorOptions {
                windows: 2,
                ..Default::default()
            },
        );
        assert_eq!(
            plan.windows, 0,
            "un jambage sans raccords des deux côtés ne doit pas trouer un mur"
        );
    }

    #[test]
    fn a_door_keeps_its_frame_even_when_the_frame_is_from_another_art_family() {
        let mut s = stats_with_decor();
        s.doorways.clear();
        s.pids.insert(0xF1, 0x0300_00F1);
        s.total.insert(0xF1, 8);
        s.doorways.insert(
            Doorway {
                axis: Axis::Col,
                col_par: 0,
                fid: 0xD0,
                orient: 1,
                offset: (3, -2),
                flags: 0,
                walls: vec![(-1, 0xB), (1, 0xB)],
                frame_walls: vec![(0, 1, 0xF1)],
            },
            8,
        );
        let m = s.model(&|fid| fid != 0xF1);
        assert_eq!(m.pid_of(0xF1), Some(0x0300_00F1));
        let plan = plan_room_with(
            &m,
            20_050,
            12,
            12,
            &DecorOptions {
                front: true,
                door: true,
                ..Default::default()
            },
        );
        let door = plan
            .doors
            .first()
            .expect("porte avec un segment raccordable");
        assert_eq!(door.offset, (3, -2));
        assert!(plan.walls.contains(&(door.hex + 200, 0xF1)));
        assert!(!plan.walls.iter().any(|p| p.0 == door.hex));
    }
