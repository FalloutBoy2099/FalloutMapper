use super::*;
use crate::edit_ui::Tool;
use eframe::egui::{Key, Vec2};
use fo_core::geom;
use fo_core::map::word;
use fo_scene::Layer;

pub(super) fn push_tiles_and_scripts(steps: &mut Vec<Step>, e: usize) {
    // 4. Peinture d'un sol.
    steps.push(run(move |app| {
        let rect = app.canvas_rect;
        // Un point (et son voisin) sur un sol existant : le zoom de la vue varie d'une exécution à l'autre.
        let Some(p0) = find_point(app, Vec2::new(70.0, 25.0)) else {
            check("trouver un sol pour la peinture", false, "aucun");
            return Vec::new();
        };
        let p1 = p0 + Vec2::new(70.0, 25.0);
        let w = app.camera.screen_to_world(rect, p0);
        let square = geom::screen_to_square(w.x as i32, w.y as i32);
        let before = square
            .and_then(|s| app.current.as_ref().unwrap().map.tile(e, s as usize))
            .map(|t| t.floor);
        let brush = before.map_or(5, |f| if f == 5 { 6 } else { 5 });
        app.edit.tool = Tool::Floor;
        app.edit.brush_tile = brush;
        let mut v = drag(p0, p1);
        v.push(run(move |app| {
            let after = square
                .and_then(|s| app.current.as_ref().unwrap().map.tile(e, s as usize))
                .map(|t| t.floor);
            check(
                "peindre un sol",
                after == Some(brush),
                format!("case {square:?} : {before:?} → {after:?} (pinceau {brush})"),
            );
            Vec::new()
        }));
        v
    }));

    // 4 bis. Sorties de carte, bloqueurs de défilement, limites de défilement.
    steps.push(run(move |app| {
        use crate::exit_ui::{DestKind, ExitMode};
        let rect = app.canvas_rect;
        app.edit.tool = Tool::Exit;
        app.edit.exit.mode = ExitMode::Single;
        app.edit.exit.dir = fo_core::map::exit::DIR_BOTTOM;
        app.edit.exit.kind = DestKind::World;
        // Un hexagone de la carte qui ne porte pas déjà de sortie (certaines cartes en ont près du centre).
        let objects = &app.current.as_ref().unwrap().map.objects[e];
        let candidates = [
            (120.0, -60.0),
            (-120.0, 60.0),
            (60.0, 90.0),
            (-90.0, -90.0),
            (200.0, 20.0),
            (-200.0, -40.0),
        ];
        let p = candidates
            .iter()
            .map(|&(dx, dy)| rect.center() + Vec2::new(dx, dy))
            .find(|&p| {
                let w = app.camera.screen_to_world(rect, p);
                geom::screen_to_hex(w.x as i32, w.y as i32).is_some_and(|h| {
                    !objects
                        .iter()
                        .any(|o| o.tile() == h as i32 && o.is_exit_grid())
                })
            })
            .unwrap_or(rect.center());
        let w = app.camera.screen_to_world(rect, p);
        let hex = geom::screen_to_hex(w.x as i32, w.y as i32);
        let before = app.current.as_ref().unwrap().map.objects[e].len();
        let mut v = vec![Step::Wait(6)];
        v.extend(click(p));
        v.push(run(move |app| {
            let m = &app.current.as_ref().unwrap().map;
            let found = m.objects[e].iter().find(|o| {
                o.is_exit_grid()
                    && Some(o.tile() as u32) == hex
                    && o.pid() == fo_core::map::exit::exit_pid(fo_core::map::exit::DIR_BOTTOM)
            });
            check(
                "l'outil Sortie pose un marqueur sur l'hexagone cliqué",
                m.objects[e].len() == before + 1 && found.is_some(),
                format!(
                    "{before} → {} objets, hex {hex:?}, survol {:?}, outil {:?}, statut {}",
                    m.objects[e].len(),
                    app.hover_hex,
                    app.edit.tool,
                    app.status
                ),
            );
            check(
                "la sortie vers la carte du monde utilise l'image brune",
                found.is_some_and(|o| {
                    o.fid()
                        == fo_core::map::exit::exit_fid(
                            fo_core::map::exit::DIR_BOTTOM,
                            fo_core::map::exit::ExitFamily::World,
                        )
                        && o.exit_destination()
                            .is_some_and(|d| d.map == fo_core::map::exit::WORLD_MAP_EXIT)
                }),
                "",
            );
            Vec::new()
        }));
        v
    }));
    steps.push(run(move |app| {
        use crate::exit_ui::ExitMode;

        app.edit.tool = Tool::Exit;
        app.edit.exit.mode = ExitMode::Edge;
        app.edit.exit.points.clear();
        let Some(p1) = find_point(app, Vec2::new(120.0, 120.0)) else {
            check("trouver un point pour le tracé", false, "aucun");
            return Vec::new();
        };
        let p2 = p1 + Vec2::new(120.0, 120.0);
        let before = app.current.as_ref().unwrap().map.objects[e].len();
        let mut v = click(p1);
        v.extend(click(p2));
        v.extend(key(Key::Enter, false));
        v.push(Step::Wait(3));
        v.push(run(move |app| {
            let m = &app.current.as_ref().unwrap().map;
            let added = m.objects[e].len() - before;
            let dirs: std::collections::BTreeSet<u32> =
                m.objects[e][before..].iter().map(|o| o.pid()).collect();
            check(
                "le tracé d'un bord pose une ligne de marqueurs d'une même direction",
                added >= 3 && dirs.len() == 1,
                format!("{added} marqueur(s), {} direction(s)", dirs.len()),
            );
            Vec::new()
        }));
        v
    }));
    steps.push(run(move |app| {
        let rect = app.canvas_rect;
        app.edit.tool = Tool::Blocker;
        let p0 = rect.center() + Vec2::new(-250.0, -200.0);
        let p1 = p0 + Vec2::new(260.0, 150.0);
        let (w0, w1) = (
            app.camera.screen_to_world(rect, p0),
            app.camera.screen_to_world(rect, p1),
        );
        let wr = eframe::egui::Rect::from_two_pos(w0, w1);
        let border = geom::hexes_on_rect_border(wr.min.x, wr.min.y, wr.max.x, wr.max.y);
        let before = app.current.as_ref().unwrap().map.objects[e].len();
        // La carte a déjà des bloqueurs : ceux qui sont sur le contour ne sont pas doublés.
        let already = app.current.as_ref().unwrap().map.objects[e]
            .iter()
            .filter(|o| o.is_scroll_blocker() && border.contains(&(o.tile() as u32)))
            .map(|o| o.tile())
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        let mut v = drag(p0, p1);
        v.push(run(move |app| {
            let m = &app.current.as_ref().unwrap().map;
            let blockers: Vec<_> = m.objects[e]
                .iter()
                .filter(|o| o.is_scroll_blocker())
                .collect();
            let covered = border
                .iter()
                .filter(|&&h| blockers.iter().any(|o| o.tile() == h as i32))
                .count();
            let added = m.objects[e].len() - before;
            check(
                "le rectangle pose des bloqueurs sur son contour",
                !border.is_empty() && covered == border.len() && added == border.len() - already,
                format!(
                    "{added} posé(s), {already} déjà présent(s), contour de {} hexagone(s)",
                    border.len()
                ),
            );
            check(
                "les bloqueurs utilisent le prototype Scroll Blocker",
                blockers
                    .iter()
                    .all(|o| o.pid() == fo_core::map::exit::SCROLL_BLOCKER_PID),
                "",
            );
            Vec::new()
        }));
        v
    }));
    steps.push(run(move |app| {
        app.edit.tool = Tool::Select;
        let ok = app.mutate(Some("edge"), |m, _| {
            let mut edge = fo_core::edge::MapEdge::default();
            edge.elevations[0].zones = vec![fo_core::edge::EdgeRect {
                left: 100,
                top: 200,
                right: 300,
                bottom: 400,
            }];
            m.edge = Some(edge);
            true
        });
        check(
            "une zone de défilement s'ajoute à la carte",
            ok && app.current.as_ref().unwrap().map.edge.is_some(),
            "",
        );
        Vec::new()
    }));

    // 4 ter. Pipette et tampons.
    steps.push(run(move |app| {
        // La pipette prélève d'abord le toit sous le curseur : on masque les toits pour viser l'objet puis le sol.
        app.layers.set(Layer::Roof, false);
        let Some(scene) = app.scene().cloned() else {
            return Vec::new();
        };
        let rect = app.canvas_rect;
        // Un décor ou un mur bien visible sous le curseur.
        let mut found = None;
        for it in scene
            .items
            .iter()
            .filter(|i| i.layer == Layer::Scenery || i.layer == Layer::Wall)
        {
            let Some(r) = it.object else { continue };
            let (cx, cy) = (
                it.x + it.sprite.width as i32 / 2,
                it.y + it.sprite.height as i32 / 2,
            );
            let sp = world_to_screen(app, cx as f32 + 0.5, cy as f32 + 0.5);
            if rect.shrink(140.0).contains(sp)
                && scene.pick(app.layers, cx, cy).and_then(|i| i.object) == Some(r)
            {
                found = Some((r, sp));
                break;
            }
        }
        let Some((r, sp)) = found else {
            check("trouver un objet pour la pipette", false, "aucun");
            return Vec::new();
        };
        let (pid, orientation) =
            object(app, r).map_or((0, 0), |o| (o.pid(), o.orientation().clamp(0, 5) as u32));
        app.edit.tool = Tool::Select;
        let mut v = vec![mv(sp), Step::Wait(3)];
        v.extend(key(Key::P, false));
        v.push(Step::Wait(3));
        v.push(run(move |app| {
            check(
                "P (pipette) sur un objet arme le placement de cet objet",
                app.edit.tool == Tool::Place
                    && app.edit.place.as_ref().is_some_and(|p| p.pid == pid)
                    && app.edit.place_orientation == orientation,
                format!(
                    "outil {:?}, proto {:?}",
                    app.edit.tool,
                    app.edit.place.as_ref().map(|p| p.pid)
                ),
            );
            Vec::new()
        }));
        v
    }));
    steps.push(run(move |app| {
        // Un point sans objet mais avec un sol, sans toit.
        let Some(scene) = app.scene().cloned() else {
            return Vec::new();
        };
        let rect = app.canvas_rect;
        let mut found = None;
        'search: for gy in 0..14 {
            for gx in 0..14 {
                let p = rect.min
                    + Vec2::new(
                        rect.width() * (0.08 + 0.065 * gx as f32),
                        rect.height() * (0.08 + 0.065 * gy as f32),
                    );
                let w = app.camera.screen_to_world(rect, p);
                let (x, y) = (w.x as i32, w.y as i32);
                let map = &app.current.as_ref().unwrap().map;
                let no_object = !scene
                    .items
                    .iter()
                    .any(|i| i.object.is_some() && i.sprite.alpha_at(x - i.x, y - i.y) > 16);
                let roof_free = geom::screen_to_square(x, y - geom::ROOF_OFFSET_Y)
                    .and_then(|s| map.tile(e, s as usize))
                    .is_none_or(|t| t.roof == fo_core::map::EMPTY_TILE);
                let floor = geom::screen_to_square(x, y)
                    .and_then(|s| map.tile(e, s as usize))
                    .filter(|t| t.floor != fo_core::map::EMPTY_TILE);
                if no_object
                    && roof_free
                    && let Some(t) = floor
                {
                    found = Some((p, t.floor));
                    break 'search;
                }
            }
        }
        let Some((p, floor)) = found else {
            check("trouver un sol nu pour la pipette", false, "aucun");
            return Vec::new();
        };
        app.edit.tool = Tool::Select;
        let mut v = vec![mv(p), Step::Wait(3)];
        v.extend(key(Key::P, false));
        v.push(Step::Wait(3));
        v.push(run(move |app| {
            check(
                "P (pipette) sur un sol arme la peinture avec cette tuile",
                app.edit.tool == Tool::Floor && app.edit.brush_tile == floor,
                format!(
                    "outil {:?}, tuile {} (attendu {floor})",
                    app.edit.tool, app.edit.brush_tile
                ),
            );
            Vec::new()
        }));
        v
    }));
    steps.push(run(move |app| {
        // Capture de décors voisins, puis pose du motif ailleurs.
        let (n_before, group): (usize, Vec<u32>) = {
            let m = &app.current.as_ref().unwrap().map;
            let mut group: Vec<u32> = Vec::new();
            for (i, o) in m.objects[e].iter().enumerate() {
                if o.object_type() == Some(fo_core::ObjectType::Scenery)
                    && (0..geom::HEX_COUNT as i32).contains(&o.tile())
                    && !o.has_flag(fo_core::map::flags::HIDDEN)
                {
                    if group.is_empty()
                        || geom::hex_distance(
                            m.objects[e][group[0] as usize].tile() as u32,
                            o.tile() as u32,
                        ) <= 6
                    {
                        group.push(i as u32);
                    }
                    if group.len() == 3 {
                        break;
                    }
                }
            }
            (m.objects[e].len(), group)
        };
        if group.len() < 2 {
            check(
                "trouver un groupe de décors pour le motif",
                false,
                "trop peu",
            );
            return Vec::new();
        }
        let refs: Vec<fo_scene::ObjectRef> = group
            .iter()
            .map(|&i| fo_scene::ObjectRef {
                elevation: e as u8,
                index: i,
            })
            .collect();
        app.selection.set_objects(refs);
        let captured = app.capture_named("essai auto");
        check(
            "la capture crée un motif et l'enregistre dans la bibliothèque",
            captured.is_ok(),
            format!("{captured:?}"),
        );
        let n = group.len();
        let originals: Vec<i32> = group
            .iter()
            .map(|&i| app.current.as_ref().unwrap().map.objects[e][i as usize].tile())
            .collect();
        let rect = app.canvas_rect;
        // Un point dont l'hexagone existe : le centre de la vue, légèrement décalé.
        let p = rect.center() + Vec2::new(120.0, -60.0);
        app.edit.tool = Tool::Stamp;
        let mut v = click(p);
        v.push(run(move |app| {
            let m = &app.current.as_ref().unwrap().map;
            let added = m.objects[e].len() - n_before;
            check(
                "un clic pose le motif (autant d'objets que capturés)",
                added == n,
                format!(
                    "{added} posé(s) pour {n} — état : {} ; outil {:?} ; survol {:?} ; motifs {}",
                    app.status,
                    app.edit.tool,
                    app.hover_hex,
                    app.edit.stamp.patterns.len()
                ),
            );
            // Mêmes décalages (colonne, ligne) entre les copies et entre les originaux.
            let rel = |a: i32, b: i32| ((b % 200) - (a % 200), (b / 200) - (a / 200));
            let copies: Vec<i32> = m.objects[e][n_before..].iter().map(|o| o.tile()).collect();
            let same_shape = copies.len() == originals.len()
                && (1..originals.len())
                    .all(|k| rel(copies[0], copies[k]) == rel(originals[0], originals[k]));
            check(
                "le motif posé garde la disposition des objets capturés",
                same_shape,
                format!("{originals:?} → {copies:?}"),
            );
            Vec::new()
        }));
        v
    }));

    // 4 quater. Créatures, scripts d'objet, inventaire.
    steps.push(run(move |app| {
        let Some(g) = app.game.as_ref() else {
            return Vec::new();
        };
        let entry = g
            .data
            .proto_catalog(fo_core::ObjectType::Critter)
            .into_iter()
            .find(|p| p.info.critter.as_ref().is_some_and(|c| c.hit_points > 0));
        let Some(entry) = entry else {
            check("trouver un prototype de créature", false, "aucun");
            return Vec::new();
        };
        let rect = app.canvas_rect;
        let p = rect.center() + Vec2::new(120.0, -60.0);
        let (pid, hp) = (
            entry.pid,
            entry.info.critter.as_ref().map_or(0, |c| c.hit_points),
        );
        app.edit.place = Some(entry);
        app.edit.place_orientation = 2;
        app.edit.tool = Tool::Place;
        let before = app.current.as_ref().unwrap().map.objects[e].len();
        let mut v = click(p);
        v.push(run(move |app| {
            let m = &app.current.as_ref().unwrap().map;
            let last = m.objects[e].last();
            check(
                "l'outil Placer crée une créature depuis son prototype",
                m.objects[e].len() > before
                    && last.is_some_and(|o| {
                        o.pid() == pid
                            && o.extra.len() == 10
                            && o.extra[7] == hp
                            && o.orientation() == 2
                    }),
                format!("{} → {} objets", before, m.objects[e].len()),
            );
            Vec::new()
        }));
        v
    }));
    steps.push(run(move |app| {
        // Inventaire de la créature qui vient d'être posée (dernier objet).
        let idx = app.current.as_ref().unwrap().map.objects[e].len() - 1;
        app.selection.set_object(Some(fo_scene::ObjectRef {
            elevation: e as u8,
            index: idx as u32,
        }));
        let weapon = app
            .game
            .as_ref()
            .and_then(|g| {
                g.data
                    .proto_catalog(fo_core::ObjectType::Item)
                    .into_iter()
                    .find(|p| p.info.subtype == 3)
            })
            .map(|p| p.pid);
        let Some(weapon) = weapon else {
            check("trouver une arme pour l'inventaire", false, "aucune");
            return Vec::new();
        };
        let added = app.add_inventory_item(weapon, 2);
        let count = app.current.as_ref().unwrap().map.objects[e][idx]
            .inventory
            .len();
        check(
            "ajouter un objet à l'inventaire",
            added
                && count == 1
                && app.current.as_ref().unwrap().map.objects[e][idx].words[word::INVENTORY_COUNT]
                    == 1,
            format!("{count} objet(s)"),
        );
        let mut v = key(Key::Z, true);
        v.push(Step::Wait(3));
        v.push(run(move |app| {
            let count = app.current.as_ref().unwrap().map.objects[e][idx]
                .inventory
                .len();
            check(
                "Ctrl+Z retire l'objet ajouté",
                count == 0,
                format!("{count} objet(s)"),
            );
            Vec::new()
        }));
        v
    }));
    steps.push(run(move |app| {
        // Script d'un décor : attacher, vérifier le lien, détacher, annuler.
        let idx = app.current.as_ref().unwrap().map.objects[e]
            .iter()
            .position(|o| {
                o.object_type() == Some(fo_core::ObjectType::Scenery) && o.script_id() == -1
            });
        let Some(idx) = idx else {
            check("trouver un décor sans script", false, "aucun");
            return Vec::new();
        };
        app.selection.set_object(Some(fo_scene::ObjectRef {
            elevation: e as u8,
            index: idx as u32,
        }));
        let before =
            app.current.as_ref().unwrap().map.scripts[fo_core::map::SCRIPT_TYPE_ITEM].count;
        let ok = app.attach_script_to_selected(216);
        let m = &app.current.as_ref().unwrap().map;
        let linked = m
            .find_script(m.objects[e][idx].script_id())
            .is_some_and(|s| s.list_index() == 216);
        check(
            "attacher un script à un objet",
            ok && linked && m.scripts[fo_core::map::SCRIPT_TYPE_ITEM].count == before + 1,
            format!(
                "{} → {}",
                before,
                m.scripts[fo_core::map::SCRIPT_TYPE_ITEM].count
            ),
        );
        let detached = app.detach_script_from_selected();
        let m = &app.current.as_ref().unwrap().map;
        check(
            "détacher le script",
            detached
                && m.objects[e][idx].script_id() == -1
                && m.scripts[fo_core::map::SCRIPT_TYPE_ITEM].count == before,
            "",
        );
        let mut v = key(Key::Z, true);
        v.push(Step::Wait(3));
        v.push(run(move |app| {
            let m = &app.current.as_ref().unwrap().map;
            check(
                "Ctrl+Z restitue le script détaché",
                m.objects[e][idx].script_id() != -1
                    && m.scripts[fo_core::map::SCRIPT_TYPE_ITEM].count == before + 1,
                "",
            );
            Vec::new()
        }));
        v
    }));

}
