use super::*;
use fo_core::map::word;

pub(super) fn push_save_and_maps(steps: &mut Vec<Step>) {
    // 5. Enregistrement dans data/maps/, puis relecture.
    steps.push(run(|app| {
        let saved = app.save_current();
        check("Ctrl+S / enregistrer", saved, app.status.clone());
        let (Some(cur), Some(g)) = (&app.current, &app.game) else {
            return Vec::new();
        };
        let path = g
            .data
            .root
            .join("data")
            .join("maps")
            .join(format!("{}.map", cur.file));
        match std::fs::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|b| fo_core::read_map(&b, &*g.data).map_err(|e| e.to_string()))
        {
            Ok(mut back) => {
                back.edge = cur.map.edge.clone(); // le .edg est un fichier à part
                check(
                    "le fichier enregistré se relit à l'identique",
                    back == *cur.map,
                    path.display(),
                );
            }
            Err(e) => check("le fichier enregistré se relit", false, e),
        }
        check(
            "plus de marque « modifiée » après l'enregistrement",
            !app.edit.dirty,
            "",
        );
        check(
            "le .edg est enregistré à côté de la carte et se relit",
            g.data.read_edge(&cur.file) == cur.map.edge && cur.map.edge.is_some(),
            "",
        );
        let _ = word::TILE;
        Vec::new()
    }));
    // 6. Nouvelle carte, maps.txt, carte du monde, miniatures, fermeture.
    steps.push(run(move |app| {
        let Some(ctx) = app.ctx_handle.clone() else {
            check("contexte egui disponible", false, "absent");
            return Vec::new();
        };
        app.edit.dirty = false;
        app.create_new_map("zznewmap", 2);
        let cur = app.current.as_ref().unwrap();
        check(
            "Nouvelle carte : vide, 2 élévations, non enregistrée",
            cur.file == "zznewmap"
                && cur.map.header.has_elevation(1)
                && !cur.map.header.has_elevation(2)
                && cur.map.object_count() == 0
                && app.edit.dirty
                && cur.scenes[0].is_some()
                && cur.scenes[1].is_some(),
            cur.file.to_string(),
        );
        // Un objet, puis enregistrement et relecture.
        let proto = app.game.as_ref().and_then(|g| {
            g.data
                .proto_catalog(fo_core::ObjectType::Scenery)
                .into_iter()
                .next()
        });
        if let Some(p) = proto {
            app.mutate(None, |m, _| {
                let id = m.max_object_id() + 1;
                if let Some(o) = fo_core::MapObject::from_proto(&p.info, 20_100, id) {
                    m.add_object(0, o);
                }
                true
            });
        }
        let saved = app.save_current();
        let (Some(cur), Some(g)) = (&app.current, &app.game) else {
            return Vec::new();
        };
        let path = g.data.root.join("data").join("maps").join("zznewmap.map");
        let back = std::fs::read(&path)
            .ok()
            .and_then(|b| fo_core::read_map(&b, &*g.data).ok());
        check(
            "la nouvelle carte s'enregistre et se relit",
            saved && back.is_some_and(|b| b.object_count() == cur.map.object_count()),
            path.display(),
        );

        // maps.txt : ajout d'une entrée pour la nouvelle carte, enregistrement, liste des cartes mise à jour.
        app.open_maps_txt();
        let had = app.world.maps_txt.is_some();
        app.maps_txt_add_for_test("zznewmap", "Carte de test");
        app.save_maps_txt();
        let in_list = app.game.as_ref().is_some_and(|g| {
            g.maps.iter().any(|m| {
                m.file == "zznewmap"
                    && m.number.is_some()
                    && m.display.as_deref() == Some("Carte de test")
            })
        });
        let written = app
            .game
            .as_ref()
            .map(|g| {
                g.data
                    .root
                    .join("data")
                    .join("data")
                    .join("maps.txt")
                    .exists()
            })
            .unwrap_or(false);
        check(
            "maps.txt : l'entrée ajoutée est enregistrée et la carte apparaît dans la liste",
            had && written && in_list,
            format!("fenêtre {had}, fichier {written}, liste {in_list}"),
        );
        app.world.maps_txt = None;

        // Carte du monde.
        app.open_world_map(&ctx);
        let (areas, bg) = app.world_summary();
        check(
            "la carte du monde charge les zones et le fond",
            areas > 30 && bg,
            format!("{areas} zones, fond {bg}"),
        );
        app.world.world = None;

        // Miniatures : attendre quelques-unes.
        app.toggle_thumbnails(&ctx);
        thumbs_wait(0)
    }));
    steps.push(run(|app| {
        check(
            "fermer la carte",
            {
                app.edit.dirty = false;
                // Avec les onglets, fermer la carte affiche la voisine : on les ferme toutes.
                for _ in 0..8 {
                    if app.current.is_some() {
                        app.close_map();
                    }
                }
                app.current.is_none()
            },
            "",
        );
        Vec::new()
    }));

}
