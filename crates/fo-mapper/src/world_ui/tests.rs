    use super::*;

    #[test]
    fn latin1_encoding_keeps_accents_and_replaces_the_rest() {
        assert_eq!(to_latin1("é"), vec![0xE9]);
        assert_eq!(to_latin1("a€"), vec![b'a', b'?']);
    }

    #[test]
    fn world_entrances_resolve_lookup_names_and_map_files() {
        let maps = vec![
            ("Arroyo Village".into(), "arvillag".into()),
            ("Temple".into(), "artemple".into()),
        ];
        for name in [
            "Arroyo Village",
            "ARROYO VILLAGE",
            "arvillag",
            "ARVILLAG.MAP",
            "Arvillag.Map",
        ] {
            assert_eq!(
                resolve_entrance_map(name, &maps).map(|m| m.1.as_str()),
                Some("arvillag")
            );
        }
        assert!(resolve_entrance_map("unknown", &maps).is_none());
    }

    #[test]
    fn world_navigation_uses_lookup_names_instead_of_translated_titles() {
        let defs = vec![fo_core::formats::MapDef {
            number: 0,
            file: "arvillag".into(),
            display: Some("ArroyoVillage".into()),
        }];
        let maps = vec![
            fo_core::game::MapEntry {
                file: "arvillag".into(),
                number: Some(0),
                display: Some("Arroyo — Village".into()),
                group: None,
                group_name: None,
                place: None,
            },
            fo_core::game::MapEntry {
                file: "custom".into(),
                number: None,
                display: None,
                group: None,
                group_name: None,
                place: None,
            },
        ];
        let choices = world_map_choices(&defs, &maps);
        assert_eq!(
            resolve_entrance_map("ArroyoVillage", &choices).unwrap().1,
            "arvillag"
        );
        assert_eq!(
            resolve_entrance_map("custom", &choices).unwrap().1,
            "custom"
        );
        assert!(
            resolve_entrance_map("Arroyo — Village", &choices).is_none(),
            "le titre traduit ne doit pas être enregistré dans city.txt"
        );
    }

    #[test]
    fn a_place_lists_each_map_once_including_hidden_entrances() {
        let maps = vec![
            ("Village".into(), "arvillag".into()),
            ("Temple".into(), "artemple".into()),
        ];
        let entrances = ["Village", "ARVILLAG", "Temple", "missing"]
            .iter()
            .enumerate()
            .map(|(i, name)| Entrance {
                key: format!("entrance_{i}"),
                on: false,
                x: -1,
                y: -1,
                map: (*name).into(),
                elevation: 0,
                tile: 1,
                orientation: 0,
            })
            .collect();
        let area = Area {
            section: "Area 00".into(),
            name: "Arroyo".into(),
            world_pos: (100, 100),
            start_on: true,
            size: "Small".into(),
            entrances,
        };
        assert_eq!(area_maps(&area, &maps), maps);
    }
