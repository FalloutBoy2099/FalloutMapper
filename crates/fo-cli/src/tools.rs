//! Outils d'analyse en ligne de commande : statistiques d'une carte, graphe des liens entre cartes, accessibilité, contrôle, inspection
//! d'un FRM, variables globales du jeu. Chaque outil a une sortie texte lisible et, avec `--json`, une sortie structurée pour les scripts.

use anyhow::{Context, Result, bail};
use fo_core::map::{Map, read_map};
use fo_core::{ArtLibrary, GameData, ObjectType};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

fn load(game: &GameData, name: &str) -> Result<Map> {
    let bytes = game
        .read_map_bytes(name)
        .with_context(|| format!("carte {name}"))?;
    Ok(read_map(&bytes, game)?)
}

fn type_name(t: Option<ObjectType>) -> &'static str {
    match t {
        Some(ObjectType::Item) => "objets",
        Some(ObjectType::Critter) => "créatures",
        Some(ObjectType::Scenery) => "décors",
        Some(ObjectType::Wall) => "murs",
        Some(ObjectType::Tile) => "tuiles",
        Some(ObjectType::Misc) => "divers",
        None => "inconnu",
    }
}

/// Numéro de carte → nom de fichier.
fn numbers(game: &GameData) -> HashMap<i32, String> {
    game.list_maps()
        .into_iter()
        .filter_map(|m| m.number.map(|n| (n as i32, m.file)))
        .collect()
}

fn print(value: &Value, json: bool, text: impl FnOnce()) -> Result<()> {
    if json {
        println!("{}", serde_json::to_string_pretty(value)?);
    } else {
        text();
    }
    Ok(())
}

/// Statistiques d'une carte : objets par type, décors les plus fréquents, sols les plus utilisés, sorties, scripts.
pub fn analyze(game: &Arc<GameData>, name: &str, as_json: bool) -> Result<()> {
    let map = load(game, name)?;
    let by_number = numbers(game);
    let tile_names = game.list("art/tiles/tiles.lst");
    let mut types: BTreeMap<&str, usize> = BTreeMap::new();
    let mut scenery: HashMap<u32, usize> = HashMap::new();
    let mut exits: Vec<Value> = Vec::new();
    for e in 0..3 {
        for o in &map.objects[e] {
            *types.entry(type_name(o.object_type())).or_default() += 1;
            if o.object_type() == Some(ObjectType::Scenery) {
                *scenery.entry(o.pid()).or_default() += 1;
            }
            if let Some(d) = o.exit_destination() {
                let dest = match d.map {
                    -2 => "carte du monde".to_string(),
                    -1 => "même carte".to_string(),
                    n => by_number
                        .get(&n)
                        .cloned()
                        .unwrap_or_else(|| format!("#{n}")),
                };
                exits.push(json!({"élévation": e, "hex": o.tile(), "destination": dest, "hex_arrivée": d.tile, "élévation_arrivée": d.elevation}));
            }
        }
    }
    let mut top: Vec<(u32, usize)> = scenery.into_iter().collect();
    top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let top: Vec<Value> = top.into_iter().take(15).map(|(pid, n)| json!({"pid": format!("{pid:08X}"), "nom": game.proto_entry(pid).map(|p| if p.name.is_empty() { p.file } else { p.name }).unwrap_or_default(), "nombre": n})).collect();
    let mut floors: HashMap<u16, usize> = HashMap::new();
    let mut roofs = 0usize;
    for t in map.tiles.iter().flatten().flatten() {
        if t.floor > 1 {
            *floors.entry(t.floor).or_default() += 1;
        }
        if t.roof > 1 {
            roofs += 1;
        }
    }
    let mut fl: Vec<(u16, usize)> = floors.into_iter().collect();
    fl.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let fl: Vec<Value> = fl.into_iter().take(10).map(|(id, n)| json!({"tuile": id, "nom": tile_names.get(id as usize).cloned().unwrap_or_default(), "cases": n})).collect();
    let scripts: Vec<Value> = fo_core::map::SCRIPT_TYPE_NAMES
        .iter()
        .zip(&map.scripts)
        .map(|(n, l)| json!({"type": n, "nombre": l.count}))
        .collect();
    let v = json!({
        "carte": name,
        "nom": map.header.name(),
        "numéro": map.header.map_number,
        "départ": {"hex": map.header.player_tile, "élévation": map.header.player_elevation},
        "objets_par_type": types,
        "décors_fréquents": top,
        "sols_fréquents": fl,
        "cases_de_toit": roofs,
        "sorties": exits,
        "scripts": scripts,
    });
    print(&v, as_json, || {
        println!(
            "Carte {name} — {} (n° {})",
            map.header.name(),
            map.header.map_number
        );
        println!(
            "départ : hex {} élévation {}",
            map.header.player_tile, map.header.player_elevation
        );
        println!(
            "objets : {}",
            types
                .iter()
                .map(|(k, n)| format!("{n} {k}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        println!("décors les plus fréquents :");
        for t in v["décors_fréquents"].as_array().into_iter().flatten() {
            println!(
                "  {:>4} × {} ({})",
                t["nombre"],
                t["nom"].as_str().unwrap_or(""),
                t["pid"].as_str().unwrap_or("")
            );
        }
        println!("sols les plus utilisés (+ {roofs} cases de toit) :");
        for t in v["sols_fréquents"].as_array().into_iter().flatten() {
            println!(
                "  {:>5} cases  {}",
                t["cases"],
                t["nom"].as_str().unwrap_or("")
            );
        }
        println!("sorties : {}", exits.len());
        for e in &exits {
            println!(
                "  hex {} → {}",
                e["hex"],
                e["destination"].as_str().unwrap_or("")
            );
        }
    })
}

/// Extrait les destinations de `load_map(...)` (opcode `0x80E4`) dans un script compilé `.int`.
fn script_load_map_targets(prog: &fo_script::Program, by_number: &HashMap<i32, String>) -> Vec<String> {
    const O_LOAD_MAP: u16 = 0x80E4;
    let mut out = Vec::new();
    for body in &prog.bodies {
        for (i, ins) in body.iter().enumerate() {
            if ins.code != O_LOAD_MAP {
                continue;
            }
            // Les 2 arguments sont empilés juste avant `load_map` : le premier est le nom ou le numéro de la carte.
            let window_start = i.saturating_sub(3);
            let mut target = None;
            for prev in &body[window_start..i] {
                if prev.code == fo_script::opcode::O_STRINGOP {
                    if let Some(s) = prog.string_arg(prev.arg) {
                        let clean = s.trim().to_ascii_lowercase();
                        let stem = clean.strip_suffix(".map").unwrap_or(&clean);
                        if !stem.is_empty() {
                            target = Some(stem.to_string());
                            break;
                        }
                    }
                } else if prev.code == fo_script::opcode::O_INTOP && target.is_none() {
                    let n = prev.arg as i32;
                    if let Some(name) = by_number.get(&n) {
                        target = Some(name.clone());
                    }
                }
            }
            if let Some(t) = target
                && !out.contains(&t)
            {
                out.push(t);
            }
        }
    }
    out
}

/// Graphe des liens entre cartes (sorties et appels `load_map` des scripts) : texte, JSON ou DOT.
pub fn graph(game: &Arc<GameData>, dot: bool, as_json: bool) -> Result<()> {
    let by_number = numbers(game);
    let mut edges: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut script_edges: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut script_cache: HashMap<usize, Vec<String>> = HashMap::new();
    for entry in game.list_maps() {
        let Ok(map) = load(game, &entry.file) else {
            continue;
        };
        let mut to: Vec<String> = Vec::new();
        for o in map.objects.iter().flatten() {
            if let Some(d) = o.exit_destination() {
                let dest = match d.map {
                    -2 => "carte du monde".to_string(),
                    -1 => continue,
                    n => by_number
                        .get(&n)
                        .cloned()
                        .unwrap_or_else(|| format!("#{n}")),
                };
                if !to.contains(&dest) {
                    to.push(dest);
                }
            }
        }
        let mut via_script: Vec<String> = Vec::new();
        for list in &map.scripts {
            for s in list.iter() {
                let idx = s.list_index();
                if idx < 0 {
                    continue;
                }
                let targets = script_cache.entry(idx as usize).or_insert_with(|| {
                    let Some(file) = game.script_file(idx as usize) else {
                        return Vec::new();
                    };
                    let Ok(bytes) = game.read(&format!("scripts/{file}")) else {
                        return Vec::new();
                    };
                    let Ok(prog) = fo_script::Program::parse(&bytes) else {
                        return Vec::new();
                    };
                    script_load_map_targets(&prog, &by_number)
                });
                for t in targets {
                    if t != &entry.file && !via_script.contains(t) {
                        via_script.push(t.clone());
                    }
                }
            }
        }
        to.sort();
        via_script.sort();
        edges.insert(entry.file.clone(), to);
        if !via_script.is_empty() {
            script_edges.insert(entry.file, via_script);
        }
    }
    if dot {
        println!("digraph cartes {{");
        for (from, tos) in &edges {
            for t in tos {
                println!("  \"{from}\" -> \"{t}\";");
            }
        }
        for (from, tos) in &script_edges {
            for t in tos {
                println!("  \"{from}\" -> \"{t}\" [style=dashed, label=\"script\"];");
            }
        }
        println!("}}");
        return Ok(());
    }
    let v = if script_edges.is_empty() {
        json!(edges)
    } else {
        json!({"sorties": edges, "scripts": script_edges})
    };
    print(&v, as_json, || {
        for (from, tos) in &edges {
            let mut parts: Vec<String> = tos.clone();
            if let Some(sc) = script_edges.get(from) {
                for t in sc {
                    if !parts.contains(t) {
                        parts.push(format!("{t} (script)"));
                    }
                }
            }
            println!(
                "{from:<12} → {}",
                if parts.is_empty() {
                    "—".to_string()
                } else {
                    parts.join(", ")
                }
            );
        }
    })
}

/// Qui peut atteindre quoi à pied depuis le point de départ : sorties et portes d'une élévation.
pub fn reach(game: &Arc<GameData>, name: &str, elevation: usize, as_json: bool) -> Result<()> {
    let map = load(game, name)?;
    let start = map.header.player_tile;
    if start < 0 {
        bail!("la carte n'a pas de point de départ");
    }
    let walk = fo_core::reach::walk_map(&map, elevation, game);
    let seen = fo_core::reach::reachable(&walk.blocked, start as u32);
    let reachable_hexes = seen.iter().filter(|&&b| b).count();
    let mut exits = Vec::new();
    let mut doors = Vec::new();
    for o in &map.objects[elevation] {
        if o.tile() < 0 {
            continue;
        }
        let ok = fo_core::reach::touched(&seen, o.tile() as u32);
        if o.exit_destination().is_some() {
            exits.push(json!({"hex": o.tile(), "atteignable": ok}));
        } else if o.object_type() == Some(ObjectType::Scenery)
            && game.proto_subtype(o.pid()) == Some(fo_core::formats::scenery_kind::DOOR)
        {
            doors.push(json!({"hex": o.tile(), "atteignable": ok}));
        }
    }
    let count = |l: &[Value]| l.iter().filter(|v| v["atteignable"] == true).count();
    let v = json!({"carte": name, "élévation": elevation, "hexagones_atteignables": reachable_hexes, "sorties": exits, "portes": doors});
    print(&v, as_json, || {
        println!(
            "{name} élévation {elevation} : {reachable_hexes} hexagones atteignables depuis le départ (hex {start})"
        );
        println!(
            "sorties : {} sur {} atteignables",
            count(&exits),
            exits.len()
        );
        println!(
            "portes  : {} sur {} atteignables",
            count(&doors),
            doors.len()
        );
        for e in exits
            .iter()
            .chain(&doors)
            .filter(|v| v["atteignable"] == false)
        {
            println!("  inatteignable : hex {}", e["hex"]);
        }
    })
}

/// Contrôle d'une carte (le même que « Vérifier la carte » de l'application).
pub fn check(game: &Arc<GameData>, name: &str, as_json: bool) -> Result<()> {
    let map = load(game, name)?;
    let art = ArtLibrary::new(game.clone());
    let issues = fo_core::check::check_map(&map, game, &art);
    let list: Vec<Value> = issues.iter().map(|i| json!({"type": i.kind.label(), "élévation": i.elevation, "hex": i.hex, "détail": i.detail})).collect();
    print(&json!({"carte": name, "problèmes": list}), as_json, || {
        if issues.is_empty() {
            println!("{name} : aucun problème.");
        }
        for (kind, n) in fo_core::check::count_by_kind(&issues) {
            println!("{n:>5}  {}", kind.label());
        }
        for i in issues.iter().take(30) {
            println!(
                "  {} — hex {} {}",
                i.kind.label(),
                i.hex.map_or("-".to_string(), |h| h.to_string()),
                i.detail
            );
        }
        if issues.len() > 30 {
            println!(
                "  … et {} autres (utilisez --json pour tout voir)",
                issues.len() - 30
            );
        }
    })
}

/// Inspection d'un fichier FRM : cadence, directions, images et leur taille.
pub fn frm(game: &Arc<GameData>, path: &str, as_json: bool) -> Result<()> {
    let full = if path.starts_with("art/") {
        path.to_string()
    } else {
        format!("art/{path}")
    };
    let art = ArtLibrary::new(game.clone());
    let frm = art
        .frm(&full)
        .with_context(|| format!("FRM introuvable : {full}"))?;
    let dirs: Vec<Value> = frm.directions.iter().enumerate().map(|(i, d)| json!({"direction": i, "décalage": [d.shift_x, d.shift_y], "images": d.frames.iter().map(|f| json!({"largeur": f.width, "hauteur": f.height, "dx": f.dx, "dy": f.dy})).collect::<Vec<_>>()})).collect();
    let v = json!({"fichier": full, "version": frm.version, "images_par_seconde": frm.fps, "image_d_action": frm.action_frame, "directions": dirs});
    print(&v, as_json, || {
        println!(
            "{full} : version {}, {} images/s, image d'action {}, {} direction(s)",
            frm.version,
            frm.fps,
            frm.action_frame,
            frm.directions.len()
        );
        for (i, d) in frm.directions.iter().enumerate() {
            let sizes: Vec<String> = d
                .frames
                .iter()
                .map(|f| format!("{}×{}", f.width, f.height))
                .collect();
            println!(
                "  direction {i} : {} image(s) [{}] décalage {},{}",
                d.frames.len(),
                sizes.join(" "),
                d.shift_x,
                d.shift_y
            );
        }
    })
}

/// Variables globales du jeu (`data/vault13.gam`) : numéro, nom, valeur initiale.
pub fn gvars(game: &Arc<GameData>, filter: Option<&str>, as_json: bool) -> Result<()> {
    let bytes = game
        .read("data/vault13.gam")
        .or_else(|_| game.read("data/VAULT13.GAM"))
        .context("vault13.gam introuvable")?;
    let text: String = bytes.iter().map(|&b| b as char).collect();
    let mut vars: Vec<Value> = Vec::new();
    let mut in_globals = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with("GAME_GLOBAL_VARS") {
            in_globals = true;
            continue;
        }
        if l.starts_with("MAP_GLOBAL_VARS") {
            in_globals = false;
        }
        if !in_globals {
            continue;
        }
        if let Some((name, rest)) = l.split_once(":=") {
            let value = rest.split([';', '/']).next().unwrap_or("").trim();
            let comment = rest.split("//").nth(1).map(str::trim).unwrap_or("");
            vars.push(json!({"numéro": vars.len(), "nom": name.trim(), "valeur": value, "commentaire": comment}));
        }
    }
    let needle = filter.map(str::to_lowercase);
    vars.retain(|v| {
        needle.as_ref().is_none_or(|n| {
            v["nom"]
                .as_str()
                .unwrap_or("")
                .to_lowercase()
                .contains(n.as_str())
                || v["commentaire"]
                    .as_str()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(n.as_str())
        })
    });
    print(&json!(vars), as_json, || {
        for v in &vars {
            println!(
                "{:>4}  {:<28} = {:<6} {}",
                v["numéro"],
                v["nom"].as_str().unwrap_or(""),
                v["valeur"].as_str().unwrap_or(""),
                v["commentaire"].as_str().unwrap_or("")
            );
        }
        println!("{} variable(s)", vars.len());
    })
}

fn parse_object_type(kind: &str) -> Result<ObjectType> {
    match kind.to_ascii_lowercase().as_str() {
        "item" | "items" | "objet" | "objets" => Ok(ObjectType::Item),
        "critter" | "critters" | "creature" | "créature" | "créatures" => Ok(ObjectType::Critter),
        "scenery" | "decor" | "décor" | "décors" => Ok(ObjectType::Scenery),
        "wall" | "walls" | "mur" | "murs" => Ok(ObjectType::Wall),
        "tile" | "tiles" | "tuile" | "tuiles" => Ok(ObjectType::Tile),
        "misc" | "divers" => Ok(ObjectType::Misc),
        _ => bail!(
            "famille inconnue : {kind} (attendu : item, critter, scenery, wall, tile, misc)"
        ),
    }
}

/// Liste / exporte les prototypes (`.pro`) d'une famille, avec filtre optionnel sur le nom, le fichier ou le PID.
pub fn protos(
    game: &Arc<GameData>,
    kind: &str,
    filter: Option<&str>,
    as_json: bool,
) -> Result<()> {
    let ty = parse_object_type(kind)?;
    let needle = filter.map(str::to_lowercase);
    let mut rows: Vec<Value> = Vec::new();
    for p in game.proto_catalog(ty) {
        let pid_hex = format!("{:08X}", p.pid);
        if let Some(n) = &needle {
            let matches = p.name.to_lowercase().contains(n.as_str())
                || p.file.to_lowercase().contains(n.as_str())
                || pid_hex.to_lowercase().contains(n.as_str());
            if !matches {
                continue;
            }
        }
        let mut entry = json!({
            "pid": pid_hex,
            "fichier": p.file,
            "nom": p.name,
            "fid": format!("{:08X}", p.info.fid),
            "sous_type": p.info.subtype,
            "drapeaux": format!("{:08X}", p.info.flags),
            "script": p.info.script_id,
        });
        if let Some(c) = &p.info.critter {
            entry["créature"] = json!({
                "pv": c.hit_points,
                "pa": c.action_points,
                "ia": c.ai_packet,
                "équipe": c.team,
            });
        }
        rows.push(entry);
    }
    print(&json!({"famille": ty.label(), "prototypes": rows}), as_json, || {
        for r in &rows {
            println!(
                "{}  {:<16} {}",
                r["pid"].as_str().unwrap_or(""),
                r["fichier"].as_str().unwrap_or(""),
                r["nom"].as_str().unwrap_or("")
            );
        }
        println!("{} prototype(s) ({})", rows.len(), ty.label());
    })
}

fn collect_ssl_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir).with_context(|| format!("lecture de {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_ssl_files(&path, out)?;
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("ssl"))
        {
            out.push(path);
        }
    }
    Ok(())
}

/// Analyse SSL multi-scripts sur un dossier : références croisées de variables globales (`gvar`) et de carte (`mvar`).
pub fn ssl_xref(
    dir: &std::path::Path,
    includes: &[std::path::PathBuf],
    gvar: Option<i64>,
    mvar: Option<i64>,
    as_json: bool,
) -> Result<()> {
    let mut files = Vec::new();
    collect_ssl_files(dir, &mut files)?;
    files.sort();
    let mut gvars_map: BTreeMap<i64, Vec<Value>> = BTreeMap::new();
    let mut mvars_map: BTreeMap<i64, Vec<Value>> = BTreeMap::new();
    let mut errors: Vec<Value> = Vec::new();
    for path in &files {
        let rel = path
            .strip_prefix(dir)
            .unwrap_or(path)
            .display()
            .to_string();
        let raw = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                errors.push(json!({"fichier": rel, "erreur": e.to_string()}));
                continue;
            }
        };
        let text: String = raw.iter().map(|&b| b as char).collect();
        let mut dirs: Vec<std::path::PathBuf> = path
            .parent()
            .filter(|p| p.is_dir())
            .map(std::path::Path::to_path_buf)
            .into_iter()
            .collect();
        dirs.extend(includes.iter().cloned());
        let provider = fo_script::ssl::DirProvider { dirs };
        let facts = fo_script::ssl::analyze(&text, &provider);
        for p in &facts.procedures {
            for &g in p.gvar_read.union(&p.gvar_write) {
                if gvar.is_some_and(|target| target != g) {
                    continue;
                }
                let access = match (p.gvar_read.contains(&g), p.gvar_write.contains(&g)) {
                    (true, true) => "lit/écrit",
                    (true, false) => "lit",
                    _ => "écrit",
                };
                gvars_map.entry(g).or_default().push(json!({
                    "fichier": rel,
                    "procédure": p.name,
                    "accès": access,
                }));
            }
            for &m in p.mvar_read.union(&p.mvar_write) {
                if mvar.is_some_and(|target| target != m) {
                    continue;
                }
                let access = match (p.mvar_read.contains(&m), p.mvar_write.contains(&m)) {
                    (true, true) => "lit/écrit",
                    (true, false) => "lit",
                    _ => "écrit",
                };
                mvars_map.entry(m).or_default().push(json!({
                    "fichier": rel,
                    "procédure": p.name,
                    "accès": access,
                }));
            }
        }
    }
    let show_g = mvar.is_none() || gvar.is_some();
    let show_m = gvar.is_none() || mvar.is_some();
    let payload = json!({
        "dossier": dir.display().to_string(),
        "scripts": files.len(),
        "gvars": if show_g { json!(gvars_map) } else { json!({}) },
        "mvars": if show_m { json!(mvars_map) } else { json!({}) },
        "erreurs": errors,
    });
    print(&payload, as_json, || {
        println!(
            "{} script(s) SSL analysé(s) dans {}",
            files.len(),
            dir.display()
        );
        if show_g && !gvars_map.is_empty() {
            println!("GVAR :");
            for (id, refs) in &gvars_map {
                let items: Vec<String> = refs
                    .iter()
                    .map(|r| {
                        format!(
                            "{}:{} ({})",
                            r["fichier"].as_str().unwrap_or(""),
                            r["procédure"].as_str().unwrap_or(""),
                            r["accès"].as_str().unwrap_or("")
                        )
                    })
                    .collect();
                println!("  GVAR {id:<4} : {}", items.join(", "));
            }
        }
        if show_m && !mvars_map.is_empty() {
            println!("MVAR :");
            for (id, refs) in &mvars_map {
                let items: Vec<String> = refs
                    .iter()
                    .map(|r| {
                        format!(
                            "{}:{} ({})",
                            r["fichier"].as_str().unwrap_or(""),
                            r["procédure"].as_str().unwrap_or(""),
                            r["accès"].as_str().unwrap_or("")
                        )
                    })
                    .collect();
                println!("  MVAR {id:<4} : {}", items.join(", "));
            }
        }
    })
}

/// Retire toutes les grilles de sortie d'une carte et écrit la carte nettoyée dans `output`.
pub fn strip_exit_grids(
    game: &Arc<GameData>,
    name: &str,
    output: &std::path::Path,
) -> Result<()> {
    let mut map = load(game, name)?;
    let mut removed = 0usize;
    for list in &mut map.objects {
        let before = list.len();
        list.retain(|o| !o.is_exit_grid());
        removed += before - list.len();
    }
    let bytes = fo_core::map::write_map(&map)?;
    std::fs::write(output, bytes)
        .with_context(|| format!("écriture de {}", output.display()))?;
    println!(
        "{removed} grille(s) de sortie retirée(s) → {}",
        output.display()
    );
    Ok(())
}

/// Analyse une chaîne PID (hexadécimal `0x02000001`, `02000001` ou décimal).
pub fn parse_pid(raw: &str) -> Result<u32> {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).with_context(|| format!("PID hexadécimal invalide : {raw}"))
    } else if s.len() == 8 && s.bytes().all(|b| b.is_ascii_hexdigit()) {
        u32::from_str_radix(s, 16).with_context(|| format!("PID hexadécimal invalide : {raw}"))
    } else {
        s.parse::<u32>()
            .or_else(|_| u32::from_str_radix(s, 16))
            .with_context(|| format!("PID invalide : {raw}"))
    }
}

/// Recherche toutes les occurrences d'un PID dans toutes les cartes de l'installation.
pub fn find_pid_data(game: &Arc<GameData>, pid: u32, limit: usize) -> Value {
    let proto_name = game
        .proto_entry(pid)
        .map(|p| if p.name.is_empty() { p.file } else { p.name })
        .unwrap_or_default();
    let mut total = 0usize;
    let mut maps_with_hits = 0usize;
    let mut hits: Vec<Value> = Vec::new();
    for entry in game.list_maps() {
        let Ok(map) = load(game, &entry.file) else {
            continue;
        };
        let mut in_map = 0usize;
        for (e, list) in map.objects.iter().enumerate() {
            for o in list {
                if o.pid() == pid {
                    total += 1;
                    in_map += 1;
                    if hits.len() < limit {
                        hits.push(json!({
                            "carte": entry.file,
                            "élévation": e,
                            "hex": o.tile(),
                            "orientation": o.orientation(),
                            "drapeaux": format!("{:08X}", o.flags()),
                        }));
                    }
                }
            }
        }
        if in_map > 0 {
            maps_with_hits += 1;
        }
    }
    json!({
        "pid": format!("{pid:08X}"),
        "nom": proto_name,
        "total": total,
        "cartes": maps_with_hits,
        "occurrences": hits,
    })
}

pub fn find_pid(game: &Arc<GameData>, raw_pid: &str, limit: usize, as_json: bool) -> Result<()> {
    let pid = parse_pid(raw_pid)?;
    let v = find_pid_data(game, pid, limit);
    print(&v, as_json, || {
        println!(
            "PID {} ({}) : {} occurrence(s) dans {} carte(s)",
            v["pid"].as_str().unwrap_or(""),
            v["nom"].as_str().unwrap_or(""),
            v["total"],
            v["cartes"]
        );
        for h in v["occurrences"].as_array().into_iter().flatten() {
            println!(
                "  {:<12} élév. {}  hex {:<5}  orient. {}",
                h["carte"].as_str().unwrap_or(""),
                h["élévation"],
                h["hex"],
                h["orientation"]
            );
        }
    })
}

fn read_png_rgba(path: &std::path::Path) -> Result<(u16, u16, Vec<u8>)> {
    let file = std::fs::File::open(path)
        .with_context(|| format!("ouverture de {}", path.display()))?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .with_context(|| format!("lecture PNG {}", path.display()))?;
    let buf_size = reader
        .output_buffer_size()
        .context("taille de tampon PNG inconnue")?;
    let mut buf = vec![0u8; buf_size];
    let info = reader.next_frame(&mut buf)?;
    let raw = &buf[..info.buffer_size()];
    let width = u16::try_from(info.width).context("largeur PNG > 65535")?;
    let height = u16::try_from(info.height).context("hauteur PNG > 65535")?;
    let rgba = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => raw
            .chunks_exact(3)
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => raw
            .chunks_exact(2)
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        png::ColorType::Grayscale => raw.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        other => bail!("type de couleur PNG non géré : {other:?}"),
    };
    Ok((width, height, rgba))
}

/// Convertit une image PNG en fichier `.frm` quantifié sur `color.pal` (ou niveaux de gris sans jeu).
pub fn img2frm(
    game: Option<&Arc<GameData>>,
    input: &std::path::Path,
    output: &std::path::Path,
    shift_x: i16,
    shift_y: i16,
    dither: bool,
) -> Result<()> {
    let (w, h, rgba) = read_png_rgba(input)?;
    let palette = game
        .and_then(|g| g.read("color.pal").ok())
        .and_then(|b| fo_core::formats::Palette::parse(&b).ok())
        .unwrap_or_else(fo_core::formats::Palette::grayscale);
    let frm = fo_core::frm::Frm::from_rgba(w, h, &rgba, &palette, shift_x, shift_y, dither)?;
    let bytes = frm.to_bytes()?;
    // Vérifie la relecture avant d'écrire le fichier.
    fo_core::frm::Frm::parse(&bytes)?;
    std::fs::write(output, &bytes)
        .with_context(|| format!("écriture de {}", output.display()))?;
    println!(
        "{} ({w}×{h}) → {} ({} octets, tramage {})",
        input.display(),
        output.display(),
        bytes.len(),
        if dither { "actif" } else { "inactif" }
    );
    Ok(())
}

/// Projette une image PNG vue de dessus en une grille `cols × rows` de tuiles `.frm` 80×36 isométriques.
#[allow(clippy::too_many_arguments)]
pub fn img2tiles(
    game: Option<&Arc<GameData>>,
    input: &std::path::Path,
    out_dir: &std::path::Path,
    cols: u16,
    rows: u16,
    angle_deg: f32,
    prefix: &str,
    dither: bool,
) -> Result<()> {
    let (w, h, rgba) = read_png_rgba(input)?;
    let palette = game
        .and_then(|g| g.read("color.pal").ok())
        .and_then(|b| fo_core::formats::Palette::parse(&b).ok())
        .unwrap_or_else(fo_core::formats::Palette::grayscale);
    let tiles =
        fo_core::frm::Frm::tiles_from_rgba(w, h, &rgba, &palette, cols, rows, angle_deg, dither)?;
    let safe_prefix: String = prefix
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    let prefix = if safe_prefix.is_empty() {
        "tile"
    } else {
        &safe_prefix
    };
    std::fs::create_dir_all(out_dir)
        .with_context(|| format!("création de {}", out_dir.display()))?;
    for (r, c, frm) in &tiles {
        let bytes = frm.to_bytes()?;
        fo_core::frm::Frm::parse(&bytes)?;
        let path = out_dir.join(format!("{prefix}_r{r:02}_c{c:02}.frm"));
        std::fs::write(&path, &bytes)
            .with_context(|| format!("écriture de {}", path.display()))?;
    }
    println!(
        "{} ({w}×{h}) → {} tuile(s) 80×36 ({cols}×{rows}, angle {angle_deg}°) dans {}",
        input.display(),
        tiles.len(),
        out_dir.display()
    );
    Ok(())
}

/// Contrôle statique d'un script (`.ssl` sur disque ou `.int` compilé du jeu).
pub fn lint_script_data(
    game: Option<&Arc<GameData>>,
    target: &str,
    includes: &[std::path::PathBuf],
) -> Result<Value> {
    let path = std::path::Path::new(target);
    let (kind, issues) = if path.is_file()
        && path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("ssl"))
    {
        let raw = std::fs::read(path).with_context(|| format!("lecture de {target}"))?;
        let text: String = raw.iter().map(|&b| b as char).collect();
        let mut dirs: Vec<std::path::PathBuf> = path
            .parent()
            .filter(|p| p.is_dir())
            .map(std::path::Path::to_path_buf)
            .into_iter()
            .collect();
        dirs.extend(includes.iter().cloned());
        let provider = fo_script::ssl::DirProvider { dirs };
        let facts = fo_script::ssl::analyze(&text, &provider);
        ("ssl", fo_script::lint::lint_ssl(&facts))
    } else if path.is_file() {
        let bytes = std::fs::read(path).with_context(|| format!("lecture de {target}"))?;
        let prog = fo_script::Program::parse(&bytes)?;
        ("int", fo_script::lint::lint_program(&prog))
    } else {
        let g = game.context(
            "fichier introuvable sur disque ; indiquez --game pour contrôler un `.int` du jeu",
        )?;
        let file = if target.to_ascii_lowercase().ends_with(".int") {
            target.to_string()
        } else {
            format!("{target}.int")
        };
        let bytes = g
            .read(&format!("scripts/{file}"))
            .with_context(|| format!("script {file} introuvable"))?;
        let prog = fo_script::Program::parse(&bytes)?;
        ("int", fo_script::lint::lint_program(&prog))
    };

    let list: Vec<Value> = issues
        .iter()
        .map(|i| {
            json!({
                "gravité": i.severity.label(),
                "code": i.code,
                "procédure": i.procedure,
                "ligne": i.line,
                "message": i.message,
            })
        })
        .collect();
    Ok(json!({
        "cible": target,
        "format": kind,
        "problèmes": list,
    }))
}

pub fn lint_script(
    game: Option<&Arc<GameData>>,
    target: &str,
    includes: &[std::path::PathBuf],
    as_json: bool,
) -> Result<()> {
    let v = lint_script_data(game, target, includes)?;
    print(&v, as_json, || {
        let list = v["problèmes"].as_array();
        let n = list.map_or(0, Vec::len);
        if n == 0 {
            println!("{target} : aucun problème.");
            return;
        }
        println!("{target} : {n} problème(s)");
        for i in list.into_iter().flatten() {
            println!(
                "  [{}] {} — {}",
                i["gravité"].as_str().unwrap_or(""),
                i["code"].as_str().unwrap_or(""),
                i["message"].as_str().unwrap_or("")
            );
        }
    })
}

/// Quêtes du jeu (`data/quests.txt` + `text/<lang>/game/quests.msg`).
pub fn quests(game: &Arc<GameData>, filter: Option<&str>, as_json: bool) -> Result<()> {
    let bytes = game
        .read("data/quests.txt")
        .or_else(|_| game.read("data/QUESTS.TXT"))
        .context("data/quests.txt introuvable")?;
    let text: String = bytes.iter().map(|&b| b as char).collect();
    let msg = game.messages("game/quests.msg");
    let needle = filter.map(str::to_lowercase);
    let mut rows = Vec::new();
    for line in text.lines() {
        let clean = line.split(['#', ';']).next().unwrap_or("").trim();
        if clean.is_empty() {
            continue;
        }
        let cols: Vec<&str> = clean.split(',').map(str::trim).collect();
        if cols.len() < 5 {
            continue;
        }
        let (Ok(loc), Ok(desc_id), Ok(gvar), Ok(display), Ok(complete)) = (
            cols[0].parse::<i32>(),
            cols[1].parse::<i32>(),
            cols[2].parse::<i32>(),
            cols[3].parse::<i32>(),
            cols[4].parse::<i32>(),
        ) else {
            continue;
        };
        let title = msg
            .as_ref()
            .and_then(|m| m.get(desc_id))
            .map(|e| e.text.clone())
            .unwrap_or_default();
        if let Some(n) = &needle
            && !title.to_lowercase().contains(n.as_str())
            && !gvar.to_string().contains(n.as_str())
        {
            continue;
        }
        rows.push(json!({
            "lieu": loc,
            "message": desc_id,
            "gvar": gvar,
            "seuil_affichage": display,
            "seuil_terminé": complete,
            "texte": title,
        }));
    }
    print(&json!({ "quêtes": rows }), as_json, || {
        for q in &rows {
            println!(
                "lieu {:>2}  GVAR {:>4} ({}→{})  {}",
                q["lieu"],
                q["gvar"],
                q["seuil_affichage"],
                q["seuil_terminé"],
                q["texte"].as_str().unwrap_or("")
            );
        }
        println!("{} quête(s)", rows.len());
    })
}

/// Extrait la valeur numérique d'un champ `clé:valeur` (ex. `Chance:15%` ou `Msg:3001`) dans une définition de rencontre.
fn extract_enc_field(def: &str, field: &str) -> Option<i32> {
    let lower = def.to_ascii_lowercase();
    let needle = format!("{}:", field.to_ascii_lowercase());
    let pos = lower.find(&needle)?;
    let rest = def[pos + needle.len()..].trim_start();
    let digits: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    digits.parse::<i32>().ok()
}

/// Tables de rencontres aléatoires de `data/worldmap.txt` (avec probabilités `Chance:XX%` et textes `worldmap.msg`).
pub fn encounters_data(game: &Arc<GameData>, filter: Option<&str>) -> Result<Value> {
    let text = game
        .read_data_text("data/worldmap.txt")
        .context("data/worldmap.txt introuvable")?;
    let doc = fo_core::ini_doc::IniDoc::parse(&text);
    let wmsg = game.messages("game/worldmap.msg");
    let needle = filter.map(str::to_lowercase);
    let mut tables = Vec::new();
    for sec in &doc.sections {
        if !sec
            .name
            .to_ascii_lowercase()
            .starts_with("encounter table ")
        {
            continue;
        }
        let lookup = sec.get("lookup_name").unwrap_or_default();
        let maps = sec.get("maps").unwrap_or_default();
        let mut raw_entries = Vec::new();
        let mut total_chance: u32 = 0;
        for key in sec.keys() {
            if !key.to_ascii_lowercase().starts_with("enc_") {
                continue;
            }
            if let Some(val) = sec.get(&key) {
                let chance = extract_enc_field(&val, "chance")
                    .filter(|&c| c >= 0)
                    .map(|c| c as u32);
                if let Some(c) = chance {
                    total_chance = total_chance.saturating_add(c);
                }
                let msg_text = extract_enc_field(&val, "msg")
                    .and_then(|id| wmsg.as_ref()?.get(id))
                    .map(|e| e.text.clone());
                raw_entries.push((key, val, chance, msg_text));
            }
        }
        let entries: Vec<Value> = raw_entries
            .into_iter()
            .map(|(key, val, chance, msg_text)| {
                let pct = chance.and_then(|c| {
                    (total_chance > 0)
                        .then(|| (c as f64 * 1000.0 / total_chance as f64).round() / 10.0)
                });
                json!({
                    "clé": key,
                    "définition": val,
                    "chance": chance,
                    "probabilité_pct": pct,
                    "texte": msg_text,
                })
            })
            .collect();
        if let Some(n) = &needle {
            let matches_head = sec.name.to_lowercase().contains(n.as_str())
                || lookup.to_lowercase().contains(n.as_str())
                || maps.to_lowercase().contains(n.as_str());
            let matches_entry = entries.iter().any(|e| {
                e["définition"]
                    .as_str()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(n.as_str())
                    || e["texte"]
                        .as_str()
                        .unwrap_or("")
                        .to_lowercase()
                        .contains(n.as_str())
            });
            if !matches_head && !matches_entry {
                continue;
            }
        }
        tables.push(json!({
            "table": sec.name,
            "nom": lookup,
            "cartes": maps,
            "total_chance": total_chance,
            "rencontres": entries,
        }));
    }
    Ok(json!({ "tables": tables }))
}

pub fn encounters(game: &Arc<GameData>, filter: Option<&str>, as_json: bool) -> Result<()> {
    let v = encounters_data(game, filter)?;
    print(&v, as_json, || {
        let tables = v["tables"].as_array();
        for t in tables.into_iter().flatten() {
            let encs = t["rencontres"].as_array();
            let count = encs.map_or(0, Vec::len);
            let total = t["total_chance"].as_u64().unwrap_or(0);
            println!(
                "{} — {} ({} rencontres, total {}%) [{}]",
                t["table"].as_str().unwrap_or(""),
                t["nom"].as_str().unwrap_or(""),
                count,
                total,
                t["cartes"].as_str().unwrap_or("")
            );
            if filter.is_some() {
                for e in encs.into_iter().flatten() {
                    let pct = e["probabilité_pct"]
                        .as_f64()
                        .map(|p| format!("{p:>5.1}%"))
                        .unwrap_or_else(|| "    - ".to_string());
                    let txt = e["texte"]
                        .as_str()
                        .map(|s| format!(" — {s}"))
                        .unwrap_or_default();
                    println!(
                        "  {}  {}: {}{}",
                        pct,
                        e["clé"].as_str().unwrap_or(""),
                        e["définition"].as_str().unwrap_or(""),
                        txt
                    );
                }
            }
        }
        println!("{} table(s)", tables.map_or(0, Vec::len));
    })
}

/// Holodisques du Pip-Boy (`data/holodisk.txt` + `text/<lang>/game/pipboy.msg`).
pub fn holodisks_data(game: &Arc<GameData>, filter: Option<&str>) -> Result<Value> {
    let text = game
        .read_data_text("data/holodisk.txt")
        .context("data/holodisk.txt introuvable")?;
    let doc = fo_core::ini_doc::IniDoc::parse(&text);
    let pip = game.messages("game/pipboy.msg");
    let needle = filter.map(str::to_lowercase);
    let mut rows = Vec::new();
    for sec in &doc.sections {
        let gvar = sec
            .get("GVAR")
            .or_else(|| sec.get("gvar"))
            .unwrap_or_default();
        let name_id = sec
            .get("Name")
            .or_else(|| sec.get("name"))
            .and_then(|s| s.trim().parse::<i32>().ok());
        let desc_id = sec
            .get("Description")
            .or_else(|| sec.get("description"))
            .and_then(|s| s.trim().parse::<i32>().ok());
        let title = name_id
            .and_then(|id| pip.as_ref()?.get(id))
            .map(|e| e.text.clone())
            .unwrap_or_default();
        let excerpt = desc_id
            .and_then(|id| pip.as_ref()?.get(id))
            .map(|e| e.text.lines().next().unwrap_or("").to_string())
            .unwrap_or_default();
        if let Some(n) = &needle
            && !sec.name.to_lowercase().contains(n.as_str())
            && !gvar.to_lowercase().contains(n.as_str())
            && !title.to_lowercase().contains(n.as_str())
            && !excerpt.to_lowercase().contains(n.as_str())
        {
            continue;
        }
        rows.push(json!({
            "section": sec.name,
            "gvar": gvar,
            "message_nom": name_id,
            "message_texte": desc_id,
            "titre": title,
            "extrait": excerpt,
        }));
    }
    Ok(json!({ "holodisques": rows }))
}

pub fn holodisks(game: &Arc<GameData>, filter: Option<&str>, as_json: bool) -> Result<()> {
    let v = holodisks_data(game, filter)?;
    print(&v, as_json, || {
        let rows = v["holodisques"].as_array();
        for h in rows.into_iter().flatten() {
            println!(
                "{:<18} GVAR {:<6} {}",
                h["section"].as_str().unwrap_or(""),
                h["gvar"].as_str().unwrap_or("-"),
                h["titre"].as_str().unwrap_or("")
            );
        }
        println!("{} holodisque(s)", rows.map_or(0, Vec::len));
    })
}

/// Titres de karma (`game/editor.msg` 6000..=6008) et réputations (`data/karmavar.txt`).
pub fn karma_data(game: &Arc<GameData>) -> Result<Value> {
    const THRESHOLDS: [(i32, &str); 9] = [
        (6000, ">= 1000"),
        (6001, "750..999"),
        (6002, "500..749"),
        (6003, "250..499"),
        (6004, "-249..249"),
        (6005, "-499..-250"),
        (6006, "-749..-500"),
        (6007, "-999..-750"),
        (6008, "<= -1000"),
    ];
    let editor = game.messages("game/editor.msg");
    let mut titles = Vec::new();
    if let Some(msg) = &editor {
        for (id, range) in THRESHOLDS {
            if let Some(e) = msg.get(id) {
                titles.push(json!({
                    "message": id,
                    "plage": range,
                    "titre": e.text,
                }));
            }
        }
    }
    let mut reputations = Vec::new();
    if let Some(text) = game.read_data_text("data/karmavar.txt") {
        let doc = fo_core::ini_doc::IniDoc::parse(&text);
        for sec in &doc.sections {
            let gvar = sec
                .get("GVAR")
                .or_else(|| sec.get("gvar"))
                .unwrap_or_default();
            let name_id = sec
                .get("Name")
                .or_else(|| sec.get("name"))
                .and_then(|s| s.trim().parse::<i32>().ok());
            let desc_id = sec
                .get("Description")
                .or_else(|| sec.get("description"))
                .and_then(|s| s.trim().parse::<i32>().ok());
            let title = name_id
                .and_then(|id| editor.as_ref()?.get(id))
                .map(|e| e.text.clone())
                .unwrap_or_default();
            reputations.push(json!({
                "section": sec.name,
                "gvar": gvar,
                "message_nom": name_id,
                "message_description": desc_id,
                "titre": title,
            }));
        }
    }
    if titles.is_empty() && reputations.is_empty() {
        bail!("ni game/editor.msg (6000..6008) ni data/karmavar.txt n'ont été trouvés");
    }
    Ok(json!({ "titres": titles, "réputations": reputations }))
}

pub fn karma(game: &Arc<GameData>, as_json: bool) -> Result<()> {
    let v = karma_data(game)?;
    print(&v, as_json, || {
        if let Some(titles) = v["titres"].as_array()
            && !titles.is_empty()
        {
            println!("Titres de karma ({}) :", titles.len());
            for t in titles {
                println!(
                    "  {:<12} {}",
                    t["plage"].as_str().unwrap_or(""),
                    t["titre"].as_str().unwrap_or("")
                );
            }
        }
        if let Some(reputations) = v["réputations"].as_array()
            && !reputations.is_empty()
        {
            println!("Réputations ({}) :", reputations.len());
            for r in reputations {
                println!(
                    "  {:<24} GVAR {:<6} {}",
                    r["section"].as_str().unwrap_or(""),
                    r["gvar"].as_str().unwrap_or("-"),
                    r["titre"].as_str().unwrap_or("")
                );
            }
        }
    })
}

/// Membres potentiels du groupe (`data/party.txt`).
pub fn party(game: &Arc<GameData>, as_json: bool) -> Result<()> {
    let text = game
        .read_data_text("data/party.txt")
        .context("data/party.txt introuvable")?;
    let doc = fo_core::ini_doc::IniDoc::parse(&text);
    let mut members = Vec::new();
    for sec in &doc.sections {
        let pid_str = sec.get("party_member_pid").unwrap_or_default();
        let pid = pid_str.trim().parse::<u32>().ok();
        let name = pid
            .and_then(|p| game.proto_entry(p))
            .map(|e| if e.name.is_empty() { e.file } else { e.name })
            .unwrap_or_default();
        members.push(json!({
            "section": sec.name,
            "pid": pid.map(|p| format!("{p:08X}")),
            "nom": name,
            "arme_préférée": sec.get("best_weapon").unwrap_or_default(),
            "zone_attaque": sec.get("area_attack_mode").unwrap_or_default(),
            "niveau_tous_les": sec.get("level_up_every").unwrap_or_default(),
        }));
    }
    print(&json!({ "groupe": members }), as_json, || {
        for m in &members {
            println!(
                "{:<28} {:<10} {}",
                m["section"].as_str().unwrap_or(""),
                m["pid"].as_str().unwrap_or("-"),
                m["nom"].as_str().unwrap_or("")
            );
        }
        println!("{} membre(s)", members.len());
    })
}

/// Fins du jeu (`data/endgame.txt`) et écrans de mort (`data/enddeath.txt`).
pub fn endings(game: &Arc<GameData>, as_json: bool) -> Result<()> {
    let parse_lines = |path: &str| -> Vec<Value> {
        let Some(text) = game.read_data_text(path) else {
            return Vec::new();
        };
        text.lines()
            .filter_map(|line| {
                let clean = line.split(['#', ';']).next().unwrap_or("").trim();
                if clean.is_empty() {
                    return None;
                }
                let cols: Vec<&str> = clean.split(',').map(str::trim).collect();
                Some(json!({
                    "gvar": cols.first().copied().unwrap_or(""),
                    "valeur": cols.get(1).copied().unwrap_or(""),
                    "image": cols.get(2).copied().unwrap_or(""),
                    "narration": cols.get(3).copied().unwrap_or(""),
                    "brut": clean,
                }))
            })
            .collect()
    };
    let endgame = parse_lines("data/endgame.txt");
    let enddeath = parse_lines("data/enddeath.txt");
    let v = json!({
        "fins": endgame,
        "morts": enddeath,
    });
    print(&v, as_json, || {
        println!(
            "{} fin(s) (endgame.txt), {} écran(s) de mort (enddeath.txt)",
            endgame.len(),
            enddeath.len()
        );
        for e in endgame.iter().take(25) {
            println!("  fin  : {}", e["brut"].as_str().unwrap_or(""));
        }
        for e in enddeath.iter().take(15) {
            println!("  mort : {}", e["brut"].as_str().unwrap_or(""));
        }
    })
}

/// Inspecte une sauvegarde Fallout 1/2 (fichier `SAVE.DAT` ou dossier `SLOT01/`).
pub fn inspect_save_data(path: &std::path::Path) -> Result<Value> {
    let (h, maps) = fo_core::save::SaveHeader::open(path)?;
    Ok(json!({
        "personnage": h.character_name,
        "description": h.description,
        "version": format!("{}.{}{}", h.version_major, h.version_minor, h.release),
        "date_fichier": format!("{:04}-{:02}-{:02}", h.file_date.0, h.file_date.1, h.file_date.2),
        "date_jeu": format!("{:04}-{:02}-{:02}", h.game_date.0, h.game_date.1, h.game_date.2),
        "ticks": h.game_time_ticks,
        "carte": h.map_name,
        "numéro_carte": h.map_number,
        "élévation": h.map_elevation,
        "cartes_sauvegardées": maps,
    }))
}

pub fn inspect_save(path: &std::path::Path, as_json: bool) -> Result<()> {
    let v = inspect_save_data(path)?;
    print(&v, as_json, || {
        println!(
            "{} — {} (v{})",
            v["personnage"].as_str().unwrap_or(""),
            v["description"].as_str().unwrap_or(""),
            v["version"].as_str().unwrap_or("")
        );
        println!(
            "carte : {} (n° {}, élév. {})  date jeu : {}",
            v["carte"].as_str().unwrap_or(""),
            v["numéro_carte"],
            v["élévation"],
            v["date_jeu"].as_str().unwrap_or("")
        );
        if let Some(arr) = v["cartes_sauvegardées"].as_array()
            && !arr.is_empty()
        {
            println!("{} carte(s) .sav dans ce slot", arr.len());
        }
    })
}

/// Modifie chirurgicalement un prototype `.pro` et l'enregistre dans `data/proto/...` (avec copie `.bak`).
pub fn proto_edit(
    game: &Arc<GameData>,
    raw_pid: &str,
    patch: &fo_core::formats::ProtoPatch,
) -> Result<()> {
    let pid = parse_pid(raw_pid)?;
    let target = game.save_proto_patch(pid, patch)?;
    println!("Prototype {pid:08X} enregistré → {}", target.display());
    Ok(())
}

/// Inspecte un fichier audio Interplay `.acm` (sur disque ou dans le jeu) et l'exporte éventuellement en `.wav`.
pub fn acm(
    game: Option<&Arc<GameData>>,
    target: &str,
    output: Option<&std::path::Path>,
    as_json: bool,
) -> Result<()> {
    let path = std::path::Path::new(target);
    let bytes = if path.is_file() {
        std::fs::read(path).with_context(|| format!("lecture de {}", path.display()))?
    } else if let Some(g) = game {
        let stem = target.trim_end_matches(".acm").trim_end_matches(".ACM");
        let candidates = [
            target.to_string(),
            format!("sound/music/{stem}.acm"),
            format!("sound/sfx/{stem}.acm"),
        ];
        candidates
            .iter()
            .find_map(|p| g.read(p).ok())
            .with_context(|| format!("fichier ACM introuvable : {target}"))?
    } else {
        bail!("fichier ACM introuvable sur disque (et aucun --game fourni) : {target}");
    };
    let info = fo_core::acm::AcmInfo::parse(&bytes)?;
    let mut wav_bytes_len = None;
    if let Some(out) = output {
        let decoded = fo_core::acm::AcmAudio::decode(&bytes)?;
        let wav = decoded.to_wav_bytes();
        if let Some(parent) = out.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(out, &wav).with_context(|| format!("écriture de {}", out.display()))?;
        wav_bytes_len = Some(wav.len());
    }
    let v = json!({
        "source": target,
        "échantillons": info.total_samples,
        "canaux": info.channels,
        "fréquence_hz": info.sample_rate,
        "niveaux": info.levels,
        "sous_blocs": info.subblocks,
        "durée_s": (info.duration_secs() * 100.0).round() / 100.0,
        "wav_octets": wav_bytes_len,
    });
    print(&v, as_json, || {
        println!(
            "{target} : {} Hz, {} canal(aux), {} échantillons ({:.2} s)",
            info.sample_rate,
            info.channels,
            info.total_samples,
            info.duration_secs()
        );
        if let (Some(out), Some(len)) = (output, wav_bytes_len) {
            println!("WAV écrit → {} ({len} octets)", out.display());
        }
    })
}
