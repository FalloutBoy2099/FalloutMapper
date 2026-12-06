use super::*;
use crate::app::MapperApp;
use eframe::egui::{Key, Vec2};
use fo_core::geom;
use fo_scene::Layer;

// ------------------------------------------------------------------ scénario

pub(super) fn setup(app: &mut MapperApp) -> Vec<Step> {
    let Some(scene) = app.scene().cloned() else {
        return Vec::new();
    };
    let rect = app.canvas_rect;
    let e = app.elevation;

    // Un décor bien visible, dont le centre désigne bien lui-même (pas un voisin devant lui).
    let mut found = None;
    for it in scene.items.iter().filter(|i| i.layer == Layer::Scenery) {
        let Some(r) = it.object else { continue };
        let (cx, cy) = (
            it.x + it.sprite.width as i32 / 2,
            it.y + it.sprite.height as i32 / 2,
        );
        let sp = world_to_screen(app, cx as f32, cy as f32);
        if rect.shrink(140.0).contains(sp)
            && scene.pick(app.layers, cx, cy).and_then(|i| i.object) == Some(r)
        {
            found = Some((r, sp));
            break;
        }
    }
    let Some((target, start)) = found else {
        check("trouver un décor visible", false, "aucun");
        return Vec::new();
    };
    let o0 = object(app, target).cloned().unwrap();
    let orig_tile = o0.tile();
    // Vers le centre de la vue, pour rester sur la carte quelle que soit la position de l'objet.
    let dest = start
        + Vec2::new(
            if start.x > rect.center().x {
                -90.0
            } else {
                90.0
            },
            if start.y > rect.center().y {
                -40.0
            } else {
                40.0
            },
        );
    let dest_world = app.camera.screen_to_world(rect, dest);
    let expected_hex = geom::screen_to_hex(dest_world.x as i32, dest_world.y as i32);
    let count0 = app.current.as_ref().unwrap().map.objects[e].len();
    log(format!(
        "cam0 {:?} {} rect {:?} screen {:?}",
        app.camera.center,
        app.camera.zoom,
        rect,
        app.ctx_handle.as_ref().map(|c| c.content_rect())
    ));
    log(format!(
        "cible : objet {} (hex {orig_tile}) en {:.0},{:.0} → {:.0},{:.0} (hex attendu {expected_hex:?})",
        target.index, start.x, start.y, dest.x, dest.y
    ));

    let mut steps = Vec::new();

    // 1. Glisser-déposer : l'objet va sur l'hexagone du relâchement.
    steps.extend(drag(start, dest));
    steps.push(run(move |app| {
        let t = object(app, target).map(|o| o.tile());
        check("glisser-déposer déplace l'objet", t.is_some() && t != Some(orig_tile) && t.map(|t| t as u32) == expected_hex, format!("hex {orig_tile} → {t:?}, attendu {expected_hex:?}; cam {:?} {} rect {:?} hover {:?} screen {:?}", app.camera.center, app.camera.zoom, app.canvas_rect, app.hover_hex, app.ctx_handle.as_ref().map(|c| c.content_rect())));
        check("la carte est marquée modifiée", app.edit.dirty, "");
        check("l'objet reste sélectionné", app.selection.primary() == Some(target), format!("{:?}", app.selection.primary()));
        Vec::new()
    }));

    // 2. Annuler / rétablir.
    steps.extend(key(Key::Z, true));
    steps.push(Step::Wait(3));
    steps.push(run(move |app| {
        let t = object(app, target).map(|o| o.tile());
        check(
            "Ctrl+Z annule le déplacement",
            t == Some(orig_tile),
            format!("{t:?}"),
        );
        Vec::new()
    }));
    steps.extend(key(Key::Y, true));
    steps.push(Step::Wait(3));
    steps.push(run(move |app| {
        let t = object(app, target).map(|o| o.tile());
        check(
            "Ctrl+Y rétablit le déplacement",
            t.map(|t| t as u32) == expected_hex,
            format!("{t:?}"),
        );
        Vec::new()
    }));

    // 3. Rotation, duplication, suppression (l'objet est maintenant sous `dest`).
    // Annuler / rétablir désélectionne : on clique sur un objet bien visible (n'importe lequel) pour en sélectionner un.
    steps.push(run(move |app| {
        let Some(scene) = app.scene().cloned() else {
            return Vec::new();
        };
        let rect = app.canvas_rect;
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
            if rect.shrink(100.0).contains(sp)
                && scene.pick(app.layers, cx, cy).and_then(|i| i.object) == Some(r)
            {
                let orientation = object(app, r).map_or(-1, |o| o.orientation());
                SELECTED_ORIENTATION.store(orientation, std::sync::atomic::Ordering::Relaxed);
                log(format!(
                    "clic de re-sélection sur l'objet {} en {:.0},{:.0}",
                    r.index, sp.x, sp.y
                ));
                return click(sp);
            }
        }
        log("aucun objet cliquable trouvé");
        Vec::new()
    }));
    steps.push(run(move |app| {
        check(
            "un clic sélectionne un objet",
            app.selection.primary().is_some(),
            format!("{:?}", app.selection.primary()),
        );
        Vec::new()
    }));
    steps.extend(key(Key::R, false));
    steps.push(Step::Wait(3));
    steps.push(run(move |app| {
        let before = SELECTED_ORIENTATION.load(std::sync::atomic::Ordering::Relaxed);
        let o = app
            .selection
            .primary()
            .and_then(|r| object(app, r))
            .map(|o| o.orientation());
        check(
            "R fait tourner l'objet",
            o == Some((before + 1).rem_euclid(6)),
            format!("{before} → {o:?}"),
        );
        Vec::new()
    }));
    steps.extend(key(Key::J, true));
    steps.push(Step::Wait(3));
    steps.push(run(move |app| {
        let n = app.current.as_ref().unwrap().map.objects[e].len();
        check(
            "Ctrl+J duplique l'objet",
            n == count0 + 1,
            format!("{count0} → {n} objets"),
        );
        Vec::new()
    }));
    steps.extend(key(Key::Delete, false));
    steps.push(Step::Wait(3));
    steps.push(run(move |app| {
        let n = app.current.as_ref().unwrap().map.objects[e].len();
        check(
            "Suppr supprime l'objet sélectionné",
            n == count0,
            format!("{n} objets"),
        );
        check(
            "plus de sélection après suppression",
            app.selection.primary().is_none(),
            format!("{:?}", app.selection.primary()),
        );
        Vec::new()
    }));

    // 3 bis. Sélection multiple.
    steps.extend(key(Key::D, true));
    steps.push(Step::Wait(2));
    steps.push(run(move |app| {
        check(
            "Ctrl+D désélectionne tout",
            app.selection.is_empty(),
            format!("{} objet(s)", app.selection.objects().len()),
        );
        // Un point vide pour commencer le rectangle.
        let rect = app.canvas_rect;
        let Some(scene) = app.scene().cloned() else {
            return Vec::new();
        };
        let mut start = None;
        'search: for gy in 0..12 {
            for gx in 0..12 {
                let p = rect.min
                    + Vec2::new(
                        rect.width() * (0.1 + 0.07 * gx as f32),
                        rect.height() * (0.1 + 0.07 * gy as f32),
                    );
                let w = app.camera.screen_to_world(rect, p);
                if scene.pick(app.layers, w.x as i32, w.y as i32).is_none() {
                    start = Some(p);
                    break 'search;
                }
            }
        }
        let Some(start) = start else {
            check("trouver un point vide pour la zone", false, "aucun");
            return Vec::new();
        };
        let end = start + Vec2::new(300.0, 220.0);
        // Résultat attendu, calculé indépendamment : objets dont l'hexagone tombe dans le rectangle.
        let (w0, w1) = (
            app.camera.screen_to_world(rect, start),
            app.camera.screen_to_world(rect, end),
        );
        let wrect = crate::select_ops::IsoRect::new(w0, w1);
        let expected: Vec<usize> = app.current.as_ref().unwrap().map.objects[e]
            .iter()
            .enumerate()
            .filter(|(_, o)| {
                fo_scene::object_layer(o).is_some()
                    && (0..geom::HEX_COUNT as i32).contains(&o.tile())
                    && wrect.contains({
                        let (x, y) = geom::hex_to_screen(o.tile() as u32);
                        Pos2::new(x as f32, y as f32)
                    })
            })
            .map(|(i, _)| i)
            .collect();
        log(format!(
            "zone {:.0},{:.0} → {:.0},{:.0} : {} objet(s) attendu(s)",
            start.x,
            start.y,
            end.x,
            end.y,
            expected.len()
        ));
        let mut v = drag(start, end);
        v.push(run(move |app| {
            let got = app.selection.object_indices(e);
            check(
                "la zone sélectionne les objets qu'elle couvre",
                !expected.is_empty() && got == expected,
                format!(
                    "{} sélectionné(s), {} attendu(s)",
                    got.len(),
                    expected.len()
                ),
            );
            Vec::new()
        }));
        v
    }));

    // Tout sélectionner, puis supprimer le groupe et annuler.
    steps.extend(key(Key::A, true));
    steps.push(Step::Wait(2));
    steps.push(run(move |app| {
        let layered = app.current.as_ref().unwrap().map.objects[e]
            .iter()
            .filter(|o| fo_scene::object_layer(o).is_some())
            .count();
        let n = app.selection.object_indices(e).len();
        check(
            "Ctrl+A sélectionne tous les objets visibles",
            n == layered && n > 0,
            format!("{n} / {layered}"),
        );
        Vec::new()
    }));
    steps.extend(key(Key::Delete, false));
    steps.push(Step::Wait(3));
    steps.push(run(move |app| {
        let n = app.current.as_ref().unwrap().map.objects[e].len();
        check(
            "Suppr supprime tout le groupe",
            n < count0,
            format!("{n} objets restants sur {count0}"),
        );
        Vec::new()
    }));
    steps.extend(key(Key::Z, true));
    steps.push(Step::Wait(3));
    steps.push(run(move |app| {
        let n = app.current.as_ref().unwrap().map.objects[e].len();
        check(
            "Ctrl+Z restitue le groupe supprimé",
            n == count0,
            format!("{n} objets"),
        );
        Vec::new()
    }));


    tiles::push_tiles_and_scripts(&mut steps, e);
    maps::push_save_and_maps(&mut steps);

    steps
}
