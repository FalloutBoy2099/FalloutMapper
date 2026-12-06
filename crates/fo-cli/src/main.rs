use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use fo_core::map::read_map;
use fo_core::{ArtLibrary, GameData};
use fo_scene::{LayerSet, build_scene, render};
use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;
use std::sync::Arc;

mod commands;
mod mcp;
mod tools;

use commands::ssl;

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
        Command::Info { map } => commands::info(&game, &map)?,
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

#[cfg(test)]
mod tests;
