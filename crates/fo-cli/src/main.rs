use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use fo_core::map::{SCRIPT_TYPE_NAMES, read_map};
use fo_core::{ArtLibrary, GameData};
use fo_scene::{LayerSet, build_scene, render};
use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;
use std::sync::Arc;

mod mcp;
mod tools;

#[derive(Parser)]
#[command(name = "fomap", version, about = "Outils pour les cartes de Fallout 2")]
struct Cli {
    /// Dossier d'installation du jeu (celui qui contient master.dat / fallout2.cfg).
    #[arg(short, long, env = "FO2_GAME_DIR", global = true)]
    game: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Liste les cartes de l'installation.
    List,
    /// Affiche l'en-tête et le contenu d'une carte.
    Info { map: String },
    /// Affiche le pseudo-source (ou le listing avec --asm) d'un script compilé.
    Script {
        /// Nom du script, avec ou sans `.int`.
        name: String,
        /// Procédure à afficher (toutes par défaut).
        #[arg(short, long)]
        procedure: Option<String>,
        /// Listing brut des opcodes.
        #[arg(long)]
        asm: bool,
    },
    /// Analyse une source SSL (sans la compiler) : procédures, appels, variables, messages, objets créés.
    Ssl {
        /// Fichier `.ssl`.
        file: PathBuf,
        /// Dossier d'inclusion (répétable) ; celui du fichier est toujours cherché.
        #[arg(short = 'I', long = "include")]
        include: Vec<PathBuf>,
        /// Affiche seulement cette procédure, avec ses appelants.
        #[arg(short, long)]
        procedure: Option<String>,
        /// Cherche qui lit ou écrit cette variable globale.
        #[arg(long)]
        gvar: Option<i64>,
    },
    /// Statistiques d'une carte : objets par type, décors et sols fréquents, sorties, scripts.
    Analyze {
        map: String,
        /// Sortie JSON.
        #[arg(long)]
        json: bool,
    },
    /// Graphe des liens entre cartes (sorties) : texte, JSON ou DOT (Graphviz).
    Graph {
        #[arg(long)]
        dot: bool,
        #[arg(long)]
        json: bool,
    },
    /// Sorties et portes atteignables à pied depuis le point de départ.
    Reach {
        map: String,
        #[arg(short, long, default_value_t = 0)]
        elevation: usize,
        #[arg(long)]
        json: bool,
    },
    /// Contrôle d'une carte (objets hors grille, prototypes inconnus, sorties cassées…).
    Check {
        map: String,
        #[arg(long)]
        json: bool,
    },
    /// Inspecte un FRM : cadence, directions, images (`scenery/fan.frm` ou `art/scenery/fan.frm`).
    Frm {
        path: String,
        #[arg(long)]
        json: bool,
    },
    /// Envoie une commande au jeu en cours (canal de contrôle) : ping, state, load_map <carte>, goto <hex>, run_script <nom>, get_gvar <n>, set_gvar <n> <v>.
    Game {
        /// Port du canal ; par défaut `control_port` de `fallout2.cfg` du dossier du jeu.
        #[arg(long)]
        port: Option<u16>,
        /// La commande et ses arguments.
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// Variables globales du jeu (vault13.gam), avec filtre sur le nom ou le commentaire.
    Gvars {
        filter: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Liste ou exporte les prototypes (.pro) d'une famille (item, critter, scenery, wall, tile, misc).
    Protos {
        kind: String,
        filter: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Références croisées GVAR/MVAR sur tout un dossier de scripts SSL (ne demande pas le jeu).
    SslXref {
        /// Dossier contenant des fichiers `.ssl`.
        dir: PathBuf,
        /// Dossier d'inclusion (répétable).
        #[arg(short = 'I', long = "include")]
        include: Vec<PathBuf>,
        /// Filtre sur une variable globale précise.
        #[arg(long)]
        gvar: Option<i64>,
        /// Filtre sur une variable de carte précise.
        #[arg(long)]
        mvar: Option<i64>,
        #[arg(long)]
        json: bool,
    },
    /// Retire toutes les grilles de sortie d'une carte et écrit le résultat dans un fichier `.map`.
    StripExitGrids {
        map: String,
        #[arg(short, long)]
        output: PathBuf,
    },
    /// Recherche toutes les occurrences d'un PID (hex ou décimal) dans toutes les cartes du jeu.
    FindPid {
        pid: String,
        #[arg(short, long, default_value_t = 50)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Lance un serveur MCP (JSON-RPC 2.0 sur stdin/stdout) exposant les outils d'analyse aux assistants IA.
    Mcp,
    /// Convertit une image PNG en sprite FRM quantifié sur `color.pal` (sans jeu : niveaux de gris).
    Img2Frm {
        /// Image PNG source.
        input: PathBuf,
        /// Fichier `.frm` de sortie.
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, default_value_t = 0)]
        shift_x: i16,
        #[arg(long, default_value_t = 0)]
        shift_y: i16,
        /// Désactive le tramage Floyd-Steinberg.
        #[arg(long)]
        no_dither: bool,
    },
    /// Découpe et projette une image PNG en tuiles isométriques Fallout 2 (80×36 `.frm`).
    Img2Tiles {
        /// Image PNG source (vue de dessus).
        input: PathBuf,
        /// Dossier de sortie pour les fichiers `<prefix>_rXX_cYY.frm`.
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, default_value_t = 2)]
        cols: u16,
        #[arg(long, default_value_t = 2)]
        rows: u16,
        /// Rotation en degrés avant projection isométrique.
        #[arg(long, default_value_t = 0.0)]
        angle: f32,
        /// Préfixe des fichiers `.frm` générés.
        #[arg(long, default_value = "tile")]
        prefix: String,
        /// Désactive le tramage Floyd-Steinberg.
        #[arg(long)]
        no_dither: bool,
    },
    /// Linter statique d'un script (`.ssl` sur disque ou `.int` compilé du jeu).
    LintScript {
        /// Chemin d'un fichier `.ssl`/`.int`, ou nom d'un script du jeu.
        target: String,
        #[arg(short = 'I', long = "include")]
        include: Vec<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Quêtes du jeu (`data/quests.txt` + `quests.msg`).
    Quests {
        filter: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Tables de rencontres aléatoires (`data/worldmap.txt`).
    Encounters {
        filter: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Membres du groupe (`data/party.txt`).
    Party {
        #[arg(long)]
        json: bool,
    },
    /// Fins du jeu (`data/endgame.txt`) et écrans de mort (`data/enddeath.txt`).
    Endings {
        #[arg(long)]
        json: bool,
    },
    /// Holodisques du Pip-Boy (`data/holodisk.txt` + `pipboy.msg`).
    Holodisks {
        filter: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Titres de karma (`game/editor.msg`) et réputations (`data/karmavar.txt`).
    Karma {
        #[arg(long)]
        json: bool,
    },
    /// Inspecte une sauvegarde (`SAVE.DAT` ou dossier de slot) sans nécessiter le dossier du jeu.
    Save {
        path: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Inspecte un fichier audio Interplay `.acm` (sur disque ou dans le jeu) et l'exporte en `.wav`.
    Acm {
        /// Chemin d'un fichier `.acm` sur disque, ou nom de piste dans le jeu (ex: `01hub`).
        target: String,
        /// Fichier `.wav` de sortie (optionnel).
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Modifie chirurgicalement un prototype `.pro` dans `data/proto/` (avec copie `.bak`).
    ProtoEdit {
        /// PID hexadécimal (ex: 02000001) ou décimal.
        pid: String,
        #[arg(long)]
        fid: Option<String>,
        #[arg(long)]
        light_dist: Option<i32>,
        #[arg(long)]
        light_int: Option<i32>,
        #[arg(long)]
        flags: Option<String>,
        #[arg(long)]
        script: Option<i32>,
        #[arg(long)]
        msg_id: Option<i32>,
    },
    /// Rend une élévation d'une carte en PNG.
    Render {
        map: String,
        /// Fichier PNG de sortie.
        #[arg(short, long, default_value = "map.png")]
        output: PathBuf,
        #[arg(short, long, default_value_t = 0)]
        elevation: usize,
        /// Réduction de l'image (2 = moitié de la taille).
        #[arg(short, long, default_value_t = 2)]
        downscale: u32,
        /// Zone du monde à rendre : x,y,largeur,hauteur (par défaut tout le contenu).
        #[arg(long, value_delimiter = ',')]
        crop: Option<Vec<i32>>,
        /// Instant (ms) de l'animation de palette à figer ; sans cette option, palette au repos.
        #[arg(long)]
        anim_ms: Option<u64>,
        /// Ne dessine que cette couche : floor, roof, item, critter, scenery, wall.
        #[arg(long)]
        only: Option<String>,
        /// Ne dessine pas les toits.
        #[arg(long)]
        no_roofs: bool,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    if let Command::Ssl {
        file,
        include,
        procedure,
        gvar,
    } = &cli.command
    {
        return ssl(file, include, procedure.as_deref(), *gvar);
    }
    if let Command::SslXref {
        dir,
        include,
        gvar,
        mvar,
        json,
    } = &cli.command
    {
        return tools::ssl_xref(dir, include, *gvar, *mvar, *json);
    }
    if let Command::Mcp = &cli.command {
        let game = match &cli.game {
            Some(dir) => Some(Arc::new(
                GameData::open(dir).with_context(|| format!("ouverture de {}", dir.display()))?,
            )),
            None => None,
        };
        return mcp::serve(game);
    }
    if let Command::Img2Frm {
        input,
        output,
        shift_x,
        shift_y,
        no_dither,
    } = &cli.command
    {
        let game = match &cli.game {
            Some(dir) => Some(Arc::new(
                GameData::open(dir).with_context(|| format!("ouverture de {}", dir.display()))?,
            )),
            None => None,
        };
        return tools::img2frm(
            game.as_ref(),
            input,
            output,
            *shift_x,
            *shift_y,
            !*no_dither,
        );
    }
    if let Command::Img2Tiles {
        input,
        output,
        cols,
        rows,
        angle,
        prefix,
        no_dither,
    } = &cli.command
    {
        let game = match &cli.game {
            Some(dir) => Some(Arc::new(
                GameData::open(dir).with_context(|| format!("ouverture de {}", dir.display()))?,
            )),
            None => None,
        };
        return tools::img2tiles(
            game.as_ref(),
            input,
            output,
            *cols,
            *rows,
            *angle,
            prefix,
            !*no_dither,
        );
    }
    if let Command::LintScript {
        target,
        include,
        json,
    } = &cli.command
    {
        let game = match &cli.game {
            Some(dir) => Some(Arc::new(
                GameData::open(dir).with_context(|| format!("ouverture de {}", dir.display()))?,
            )),
            None => None,
        };
        return tools::lint_script(game.as_ref(), target, include, *json);
    }
    if let Command::Save { path, json } = &cli.command {
        return tools::inspect_save(path, *json);
    }
    if let Command::Acm {
        target,
        output,
        json,
    } = &cli.command
    {
        let game = match &cli.game {
            Some(dir) => Some(Arc::new(
                GameData::open(dir).with_context(|| format!("ouverture de {}", dir.display()))?,
            )),
            None => None,
        };
        return tools::acm(game.as_ref(), target, output.as_deref(), *json);
    }
    let dir = cli
        .game
        .context("indiquez l'installation du jeu avec --game ou FO2_GAME_DIR")?;
    let game =
        Arc::new(GameData::open(&dir).with_context(|| format!("ouverture de {}", dir.display()))?);

    match cli.command {
        Command::List => {
            for m in game.list_maps() {
                println!(
                    "{:>4}  {:<10} {}",
                    m.number.map_or("-".to_string(), |n| n.to_string()),
                    m.file,
                    m.display.unwrap_or_default()
                );
            }
        }
        Command::Ssl { .. }
        | Command::SslXref { .. }
        | Command::Mcp
        | Command::Img2Frm { .. }
        | Command::Img2Tiles { .. }
        | Command::LintScript { .. }
        | Command::Save { .. }
        | Command::Acm { .. } => {
            unreachable!("traité avant l'ouverture du jeu")
        }
        Command::Analyze { map, json } => tools::analyze(&game, &map, json)?,
        Command::Graph { dot, json } => tools::graph(&game, dot, json)?,
        Command::Reach {
            map,
            elevation,
            json,
        } => tools::reach(&game, &map, elevation, json)?,
        Command::Check { map, json } => tools::check(&game, &map, json)?,
        Command::Frm { path, json } => tools::frm(&game, &path, json)?,
        Command::Game { port, command } => {
            let settings = fo_core::game_link::link_settings(&game.root);
            let port = port
                .or(settings.as_ref().map(|s| s.0))
                .context("aucun port : donnez --port ou réglez control_port dans fallout2.cfg")?;
            let token = settings.and_then(|s| s.1);
            let mut link = fo_core::game_link::GameLink::connect(port, token.as_deref())?;
            println!("{}", link.command(&command.join(" "))?);
        }
        Command::Gvars { filter, json } => tools::gvars(&game, filter.as_deref(), json)?,
        Command::Protos { kind, filter, json } => {
            tools::protos(&game, &kind, filter.as_deref(), json)?
        }
        Command::StripExitGrids { map, output } => tools::strip_exit_grids(&game, &map, &output)?,
        Command::FindPid { pid, limit, json } => tools::find_pid(&game, &pid, limit, json)?,
        Command::Quests { filter, json } => tools::quests(&game, filter.as_deref(), json)?,
        Command::Encounters { filter, json } => tools::encounters(&game, filter.as_deref(), json)?,
        Command::Party { json } => tools::party(&game, json)?,
        Command::Endings { json } => tools::endings(&game, json)?,
        Command::Holodisks { filter, json } => tools::holodisks(&game, filter.as_deref(), json)?,
        Command::Karma { json } => tools::karma(&game, json)?,
        Command::ProtoEdit {
            pid,
            fid,
            light_dist,
            light_int,
            flags,
            script,
            msg_id,
        } => {
            let patch = fo_core::formats::ProtoPatch {
                msg_id,
                fid: fid.as_deref().map(tools::parse_pid).transpose()?,
                light_distance: light_dist,
                light_intensity: light_int,
                flags: flags.as_deref().map(tools::parse_pid).transpose()?,
                script_id: script,
            };
            tools::proto_edit(&game, &pid, &patch)?;
        }
        Command::Info { map } => info(&game, &map)?,
        Command::Script {
            name,
            procedure,
            asm,
        } => {
            let file = format!("scripts/{}.int", name.trim_end_matches(".int"));
            let program = fo_script::Program::parse(&game.read(&file)?)?;
            let msgs = fo_script::GameMessages::new(&game, file.trim_start_matches("scripts/"));
            match &procedure {
                None if !asm => print!("{}", program.pseudo_source_with(&msgs)),
                _ => {
                    let indexes: Vec<usize> = match &procedure {
                        Some(p) => vec![
                            program
                                .procedure_by_name(p)
                                .with_context(|| format!("procédure {p} introuvable"))?,
                        ],
                        None => (0..program.procedures.len()).collect(),
                    };
                    for i in indexes {
                        if asm {
                            println!(
                                "; {}
{}",
                                program.procedures[i].name,
                                program.disassemble(i)
                            );
                        } else {
                            println!("{}", program.procedure_source_with(i, &msgs));
                        }
                    }
                }
            }
        }
        Command::Render {
            map,
            output,
            elevation,
            downscale,
            crop,
            only,
            anim_ms,
            no_roofs,
        } => {
            let art = ArtLibrary::new(game.clone());
            let bytes = game.read_map_bytes(&map)?;
            let parsed = read_map(&bytes, &*game)?;
            if elevation >= 3 || !parsed.header.has_elevation(elevation) {
                bail!("la carte n'a pas d'élévation {elevation}");
            }
            let scene = build_scene(&parsed, elevation, &art);
            let mut layers = LayerSet::all();
            if let Some(name) = &only {
                let layer = match name.as_str() {
                    "floor" => fo_scene::Layer::Floor,
                    "roof" => fo_scene::Layer::Roof,
                    "item" => fo_scene::Layer::Item,
                    "critter" => fo_scene::Layer::Critter,
                    "scenery" => fo_scene::Layer::Scenery,
                    "wall" => fo_scene::Layer::Wall,
                    other => bail!("couche inconnue : {other}"),
                };
                layers = LayerSet::from_bits(0);
                layers.set(layer, true);
            }
            if no_roofs {
                layers.set(fo_scene::Layer::Roof, false);
            }
            let region = match crop.as_deref() {
                Some(&[x, y, w, h]) => (x, y, w, h),
                _ => scene.bounds,
            };
            let cycle = fo_core::PaletteAnim {
                speed_factor: game.config.cycle_speed_factor,
            };
            let palette = game.palette();
            let img = render(
                &scene,
                layers,
                region,
                downscale,
                anim_ms.map(|t| (&cycle, &*palette, t)),
            );
            let file = File::create(&output).with_context(|| output.display().to_string())?;
            let mut enc = png::Encoder::new(BufWriter::new(file), img.width, img.height);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header()?.write_image_data(&img.data)?;
            println!(
                "{} : {}×{} px, {} sprites, {} repères",
                output.display(),
                img.width,
                img.height,
                scene.items.len(),
                scene.markers.len()
            );
            for (fid, n) in scene.missing_art.iter().take(10) {
                println!("art introuvable : fid {fid:08X} (×{n})");
            }
        }
    }
    Ok(())
}

fn info(game: &GameData, name: &str) -> Result<()> {
    let bytes = game.read_map_bytes(name)?;
    let map = read_map(&bytes, game)?;
    let h = &map.header;
    println!("Carte {} (fichier {})", h.name(), name);
    println!(
        "  version {}  numéro {}  obscurité {}  script {}",
        h.version, h.map_number, h.darkness, h.script_id
    );
    println!(
        "  départ : hex {} élév. {} orientation {}",
        h.player_tile, h.player_elevation, h.player_orientation
    );
    println!(
        "  variables : {} globales, {} locales",
        map.globals.len(),
        map.locals.len()
    );
    for e in 0..3 {
        match &map.tiles[e] {
            Some(t) => {
                let floors = t.iter().filter(|t| t.floor != 1).count();
                let roofs = t.iter().filter(|t| t.roof != 1).count();
                println!(
                    "  élévation {e} : {floors} sols, {roofs} toits, {} objets",
                    map.objects[e].len()
                );
            }
            None => println!("  élévation {e} : absente"),
        }
    }
    for (name, list) in SCRIPT_TYPE_NAMES.iter().zip(&map.scripts) {
        println!("  scripts {name} : {}", list.count);
    }
    let exits = map
        .objects
        .iter()
        .flatten()
        .filter_map(|o| o.exit_destination())
        .count();
    println!(
        "  sorties de carte : {exits}  objets (inventaires inclus) : {}",
        map.total_object_count()
    );
    Ok(())
}

fn ssl(
    file: &std::path::Path,
    include: &[PathBuf],
    procedure: Option<&str>,
    gvar: Option<i64>,
) -> Result<()> {
    use fo_script::ssl::{DirProvider, analyze};
    let bytes = std::fs::read(file).with_context(|| format!("lecture de {}", file.display()))?;
    let text: String = bytes.iter().map(|&b| b as char).collect();
    let mut dirs: Vec<PathBuf> = file.parent().map(|p| p.to_path_buf()).into_iter().collect();
    dirs.extend(include.iter().cloned());
    let facts = analyze(&text, &DirProvider { dirs });
    let list = |v: &std::collections::BTreeSet<i64>| {
        v.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
    };
    if !facts.missing_includes.is_empty() {
        eprintln!(
            "inclusions introuvables : {}",
            facts.missing_includes.join(", ")
        );
    }
    if let Some(n) = gvar {
        for (name, write) in facts.users_of_gvar(n) {
            println!("{name}  {}", if write { "écrit" } else { "lit" });
        }
        return Ok(());
    }
    for p in facts
        .procedures
        .iter()
        .filter(|p| procedure.is_none_or(|n| n == p.name))
    {
        println!(
            "{} ({} arg) lignes {}-{}",
            p.name, p.arg_count, p.line, p.end_line
        );
        let callers = facts.callers_of(&p.name);
        if !callers.is_empty() {
            println!("  appelée par : {}", callers.join(", "));
        }
        if !p.calls.is_empty() {
            println!(
                "  appelle     : {}",
                p.calls.iter().cloned().collect::<Vec<_>>().join(", ")
            );
        }
        for (label, set) in [
            ("gvar lit", &p.gvar_read),
            ("gvar écrit", &p.gvar_write),
            ("mvar lit", &p.mvar_read),
            ("mvar écrit", &p.mvar_write),
            ("lvar lit", &p.lvar_read),
            ("lvar écrit", &p.lvar_write),
            ("messages", &p.messages),
            ("crée (pid)", &p.created),
        ] {
            if !set.is_empty() {
                println!("  {label:<11} : {}", list(set));
            }
        }
        if p.dynamic > 0 {
            println!("  références non littérales : {}", p.dynamic);
        }
    }
    if procedure.is_none() {
        let unused = facts.unused();
        if !unused.is_empty() {
            println!(
                "
procédures jamais appelées : {}",
                unused.join(", ")
            );
        }
        if !facts.undefined.is_empty() {
            println!("déclarées sans corps : {}", facts.undefined.join(", "));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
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
}
