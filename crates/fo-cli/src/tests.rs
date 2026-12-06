use super::*;
use clap::Parser;
use fo_core::map::{Map, write_map};
use std::path::Path;

fn temp_dir(label: &str) -> PathBuf {
    let id = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("fomap_{label}_{}_{id}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_scratch_game(root: &Path) -> Arc<GameData> {
    let data = root.join("data");
    std::fs::create_dir_all(data.join("maps")).unwrap();
    std::fs::create_dir_all(data.join("data")).unwrap();
    let map = Map::new_empty("testmap", 1);
    let bytes = write_map(&map).unwrap();
    std::fs::write(data.join("maps/testmap.map"), bytes).unwrap();
    std::fs::write(
        data.join("data/vault13.gam"),
        b"GAME_GLOBAL_VARS:\r\nGVAR_TEST := 0; // variable d'essai\r\n",
    )
    .unwrap();
    Arc::new(GameData::open(root).unwrap())
}

#[test]
fn cli_parses_subcommands_and_flags() {
    let cli = Cli::try_parse_from(["fomap", "-g", "C:/game", "analyze", "arvillag", "--json"])
        .unwrap();
    assert_eq!(cli.game, Some(PathBuf::from("C:/game")));
    assert!(matches!(
        cli.command,
        Command::Analyze { ref map, json: true } if map == "arvillag"
    ));

    let cli = Cli::try_parse_from([
        "fomap",
        "ssl",
        "script.ssl",
        "-I",
        "inc",
        "-p",
        "start",
        "--gvar",
        "42",
    ])
    .unwrap();
    assert!(matches!(
        cli.command,
        Command::Ssl {
            ref file,
            ref include,
            ref procedure,
            gvar: Some(42)
        } if file == Path::new("script.ssl")
            && include == &[PathBuf::from("inc")]
            && procedure.as_deref() == Some("start")
    ));

    let cli = Cli::try_parse_from(["fomap", "graph", "--dot"]).unwrap();
    assert!(matches!(cli.command, Command::Graph { dot: true, json: false }));

    let cli = Cli::try_parse_from(["fomap", "reach", "arvillag", "-e", "1", "--json"]).unwrap();
    assert!(matches!(
        cli.command,
        Command::Reach { ref map, elevation: 1, json: true } if map == "arvillag"
    ));
}

#[test]
fn ssl_command_analyzes_a_source_file() {
    let dir = temp_dir("ssl");
    let file = dir.join("sample.ssl");
    std::fs::write(
        &file,
        "procedure start;\nprocedure helper;\nprocedure start begin\n  call helper;\n  set_global_var(7, 1);\nend\nprocedure helper begin\nend\n",
    )
    .unwrap();
    ssl(&file, &[], None, None).unwrap();
    ssl(&file, &[], Some("helper"), None).unwrap();
    ssl(&file, &[], None, Some(7)).unwrap();
    ssl(&file, &[], Some("missing"), None).unwrap();
    assert!(ssl(&dir.join("nonexistent.ssl"), &[], None, None).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tools_run_on_a_minimal_game_directory() {
    let dir = temp_dir("tools");
    let game = make_scratch_game(&dir);
    tools::analyze(&game, "testmap", false).unwrap();
    tools::analyze(&game, "testmap", true).unwrap();
    tools::check(&game, "testmap", false).unwrap();
    tools::check(&game, "testmap", true).unwrap();
    tools::graph(&game, false, false).unwrap();
    tools::graph(&game, true, false).unwrap();
    tools::graph(&game, false, true).unwrap();
    tools::reach(&game, "testmap", 0, false).unwrap();
    tools::reach(&game, "testmap", 0, true).unwrap();
    tools::gvars(&game, None, false).unwrap();
    tools::gvars(&game, Some("TEST"), true).unwrap();
    tools::protos(&game, "scenery", None, true).unwrap();
    assert!(tools::protos(&game, "unknown", None, false).is_err());
    let out_map = dir.join("stripped.map");
    tools::strip_exit_grids(&game, "testmap", &out_map).unwrap();
    assert!(out_map.is_file());
    tools::find_pid(&game, "0x02000001", 10, true).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ssl_xref_scans_multiple_scripts() {
    let dir = temp_dir("ssl_xref");
    std::fs::write(
        dir.join("a.ssl"),
        "procedure start begin\n  set_global_var(42, 1);\n  set_map_var(3, 2);\nend\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("b.ssl"),
        "procedure use_p_proc begin\n  if (global_var(42) == 1) then display_msg(\"ok\");\nend\n",
    )
    .unwrap();
    tools::ssl_xref(&dir, &[], None, None, false).unwrap();
    tools::ssl_xref(&dir, &[], Some(42), None, true).unwrap();
    tools::ssl_xref(&dir, &[], None, Some(3), true).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn img2frm_converts_png_and_reads_back_valid_frm() {
    let dir = temp_dir("img2frm");
    let png_path = dir.join("in.png");
    let frm_path = dir.join("out.frm");
    {
        let f = File::create(&png_path).unwrap();
        let mut enc = png::Encoder::new(BufWriter::new(f), 2, 2);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(&[
            0, 0, 0, 0, 80, 80, 80, 255, 160, 160, 160, 255, 220, 220, 220, 255,
        ])
        .unwrap();
    }
    tools::img2frm(None, &png_path, &frm_path, 2, -3, false).unwrap();
    let bytes = std::fs::read(&frm_path).unwrap();
    let frm = fo_core::frm::Frm::parse(&bytes).unwrap();
    assert_eq!(frm.directions[0].frames[0].width, 2);
    assert_eq!(frm.directions[0].frames[0].height, 2);
    assert_eq!(frm.directions[0].frames[0].pixels, vec![0, 80, 160, 220]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lint_script_quests_and_encounters_work() {
    let dir = temp_dir("bloc4");
    let data = dir.join("data");
    std::fs::create_dir_all(data.join("data")).unwrap();
    std::fs::create_dir_all(data.join("text/english/game")).unwrap();
    std::fs::write(
        data.join("data/quests.txt"),
        "0, 100, 10, 1, 2 ; quête test\r\n",
    )
    .unwrap();
    std::fs::write(
        data.join("text/english/game/quests.msg"),
        "{100}{}{Trouver le JEK}\r\n",
    )
    .unwrap();
    std::fs::write(
        data.join("data/worldmap.txt"),
        "[Encounter Table 0]\r\nlookup_name=Arroyo\r\nmaps=Desert 1\r\nenc_00=Chance:50%, Enc:(1-3) Geckos, Msg:3001\r\nenc_01=Chance:50%, Enc:Merchant\r\n",
    )
    .unwrap();
    std::fs::write(
        data.join("text/english/game/worldmap.msg"),
        "{3001}{}{Meute de geckos}\r\n",
    )
    .unwrap();
    std::fs::write(
        data.join("data/holodisk.txt"),
        "[Holodisk 0]\r\nGVAR=150\r\nName=100\r\nDescription=101\r\n",
    )
    .unwrap();
    std::fs::write(
        data.join("text/english/game/pipboy.msg"),
        "{100}{}{Journal de l'Abri 13}\r\n{101}{}{Entrée du superviseur}\r\n",
    )
    .unwrap();
    std::fs::write(
        data.join("text/english/game/editor.msg"),
        "{6000}{}{Sauveur des damnés}\r\n{6004}{}{Voyageur}\r\n{7000}{}{Enfant des étoiles}\r\n",
    )
    .unwrap();
    std::fs::write(
        data.join("data/karmavar.txt"),
        "[Karma 0]\r\nGVAR=200\r\nName=7000\r\n",
    )
    .unwrap();
    std::fs::write(
        data.join("data/party.txt"),
        "[Party Member 0]\r\nparty_member_pid=16777217\r\nbest_weapon=melee\r\n",
    )
    .unwrap();
    std::fs::write(data.join("data/endgame.txt"), "10, 1, 200, narr_a\r\n").unwrap();
    std::fs::write(data.join("data/enddeath.txt"), "11, 2, 201, death_a\r\n").unwrap();
    let ssl_path = dir.join("check.ssl");
    std::fs::write(
        &ssl_path,
        "procedure start;\nprocedure dead;\nprocedure start begin\nend\nprocedure dead begin\nend\n",
    )
    .unwrap();
    let game = Arc::new(GameData::open(&dir).unwrap());

    tools::quests(&game, None, false).unwrap();
    tools::quests(&game, Some("JEK"), true).unwrap();
    tools::encounters(&game, None, false).unwrap();
    tools::encounters(&game, Some("Gecko"), true).unwrap();
    let enc_v = tools::encounters_data(&game, None).unwrap();
    assert_eq!(enc_v["tables"][0]["total_chance"], 100);
    assert_eq!(enc_v["tables"][0]["rencontres"][0]["chance"], 50);
    assert_eq!(enc_v["tables"][0]["rencontres"][0]["probabilité_pct"], 50.0);
    assert_eq!(
        enc_v["tables"][0]["rencontres"][0]["texte"],
        "Meute de geckos"
    );
    tools::holodisks(&game, None, false).unwrap();
    tools::holodisks(&game, Some("Abri 13"), true).unwrap();
    tools::karma(&game, false).unwrap();
    tools::karma(&game, true).unwrap();
    tools::party(&game, true).unwrap();
    tools::endings(&game, true).unwrap();
    tools::lint_script(None, ssl_path.to_str().unwrap(), &[], true).unwrap();

    // Test img2tiles (PNG synthétique 8×8 → 2×2 tuiles .frm 80×36)
    let png_path = dir.join("src.png");
    {
        let f = std::fs::File::create(&png_path).unwrap();
        let mut enc = png::Encoder::new(f, 8, 8);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        let data = vec![160u8; 8 * 8 * 4];
        w.write_image_data(&data).unwrap();
    }
    let tiles_dir = dir.join("tiles_out");
    tools::img2tiles(None, &png_path, &tiles_dir, 2, 2, 15.0, "sol", false).unwrap();
    for r in 0..2 {
        for c in 0..2 {
            let p = tiles_dir.join(format!("sol_r{r:02}_c{c:02}.frm"));
            let bytes = std::fs::read(&p).unwrap();
            let parsed = fo_core::frm::Frm::parse(&bytes).unwrap();
            assert_eq!(
                (
                    parsed.directions[0].frames[0].width,
                    parsed.directions[0].frames[0].height
                ),
                (80, 36)
            );
        }
    }

    // Test proto-edit sur un prototype scenery synthétique.
    std::fs::create_dir_all(data.join("proto/scenery")).unwrap();
    std::fs::write(data.join("proto/scenery/scenery.lst"), b"00000001.pro\r\n").unwrap();
    let mut raw_pro = vec![0u8; 40];
    raw_pro[0..4].copy_from_slice(&0x0200_0001u32.to_be_bytes());
    std::fs::write(data.join("proto/scenery/00000001.pro"), &raw_pro).unwrap();
    game.forget_lists();
    tools::proto_edit(
        &game,
        "0x02000001",
        &fo_core::formats::ProtoPatch {
            light_distance: Some(6),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(game.proto_info(0x0200_0001).unwrap().light_distance, 6);
    assert!(data.join("proto/scenery/00000001.pro.bak").is_file());

    // Test save sur un SAVE.DAT synthétique.
    let slot = dir.join("SLOT01");
    std::fs::create_dir_all(&slot).unwrap();
    let mut save_bytes = vec![0u8; fo_core::save::SAVE_HEADER_SIZE];
    save_bytes[..fo_core::save::SAVE_SIGNATURE.len()]
        .copy_from_slice(fo_core::save::SAVE_SIGNATURE);
    save_bytes[29..35].copy_from_slice(b"Chosen");
    save_bytes[115..127].copy_from_slice(b"arvillag.map");
    std::fs::write(slot.join("SAVE.DAT"), &save_bytes).unwrap();
    tools::inspect_save(&slot, true).unwrap();

    // Test acm (inspection + export WAV sur un fichier ACM synthétique).
    let acm_path = dir.join("test.acm");
    let wav_path = dir.join("test.wav");
    let mut acm_bytes = Vec::new();
    acm_bytes.extend_from_slice(&fo_core::acm::ACM_SIGNATURE);
    acm_bytes.extend_from_slice(&8u32.to_le_bytes());
    acm_bytes.extend_from_slice(&1u16.to_le_bytes());
    acm_bytes.extend_from_slice(&22050u16.to_le_bytes());
    acm_bytes.extend_from_slice(&(1u16 | (4u16 << 4)).to_le_bytes());
    acm_bytes.extend_from_slice(&(1u32 | (100u32 << 4)).to_le_bytes());
    std::fs::write(&acm_path, &acm_bytes).unwrap();
    tools::acm(None, acm_path.to_str().unwrap(), Some(&wav_path), true).unwrap();
    let wav = std::fs::read(&wav_path).unwrap();
    assert_eq!(&wav[0..4], b"RIFF");
    assert_eq!(&wav[8..12], b"WAVE");
    assert_eq!(wav.len(), 44 + 8 * 2);

    let _ = std::fs::remove_dir_all(&dir);
}
