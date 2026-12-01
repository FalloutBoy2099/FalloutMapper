//! Outils en ligne de commande pour examiner un jeu Fallout 2 (et alimenter des scripts via --json).

mod game_data;
mod media;
mod scripts;

pub use game_data::*;
pub use media::*;
pub use scripts::*;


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
    use rayon::prelude::*;
    let by_number = numbers(game);
    let maps = game.list_maps();

    // Passe 1 : lecture et extraction des sorties + indices de scripts en parallèle.
    let scanned: Vec<(String, Vec<String>, Vec<usize>)> = maps
        .par_iter()
        .filter_map(|entry| {
            let map = load(game, &entry.file).ok()?;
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
            to.sort();
            let mut script_ids: Vec<usize> = Vec::new();
            for list in &map.scripts {
                for s in list.iter() {
                    let idx = s.list_index();
                    if idx >= 0 {
                        script_ids.push(idx as usize);
                    }
                }
            }
            script_ids.sort_unstable();
            script_ids.dedup();
            Some((entry.file.clone(), to, script_ids))
        })
        .collect();

    // Passe 2 : analyse en parallèle des scripts `.int` uniques référencés par les cartes.
    let mut unique_scripts: Vec<usize> = scanned
        .iter()
        .flat_map(|(_, _, ids)| ids.iter().copied())
        .collect();
    unique_scripts.sort_unstable();
    unique_scripts.dedup();
    let script_targets: HashMap<usize, Vec<String>> = unique_scripts
        .par_iter()
        .filter_map(|&idx| {
            let file = game.script_file(idx)?;
            let bytes = game.read(&format!("scripts/{file}")).ok()?;
            let prog = fo_script::Program::parse(&bytes).ok()?;
            let targets = script_load_map_targets(&prog, &by_number);
            (!targets.is_empty()).then_some((idx, targets))
        })
        .collect();

    let mut edges: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut script_edges: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (file, to, ids) in scanned {
        let mut via_script: Vec<String> = Vec::new();
        for idx in ids {
            if let Some(targets) = script_targets.get(&idx) {
                for t in targets {
                    if t != &file && !via_script.contains(t) {
                        via_script.push(t.clone());
                    }
                }
            }
        }
        via_script.sort();
        edges.insert(file.clone(), to);
        if !via_script.is_empty() {
            script_edges.insert(file, via_script);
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

/// Recherche toutes les occurrences d'un PID en parallèle dans toutes les cartes de l'installation.
pub fn find_pid_data(game: &Arc<GameData>, pid: u32, limit: usize) -> Value {
    use rayon::prelude::*;
    let proto_name = game
        .proto_entry(pid)
        .map(|p| if p.name.is_empty() { p.file } else { p.name })
        .unwrap_or_default();
    let maps = game.list_maps();
    let mut per_map: Vec<(usize, Vec<Value>)> = maps
        .par_iter()
        .enumerate()
        .filter_map(|(idx, entry)| {
            let map = load(game, &entry.file).ok()?;
            let mut local = Vec::new();
            for (e, list) in map.objects.iter().enumerate() {
                for o in list {
                    if o.pid() == pid {
                        local.push(json!({
                            "carte": entry.file,
                            "élévation": e,
                            "hex": o.tile(),
                            "orientation": o.orientation(),
                            "drapeaux": format!("{:08X}", o.flags()),
                        }));
                    }
                }
            }
            (!local.is_empty()).then_some((idx, local))
        })
        .collect();
    per_map.sort_by_key(|(idx, _)| *idx);
    let maps_with_hits = per_map.len();
    let mut total = 0usize;
    let mut hits = Vec::new();
    for (_, list) in per_map {
        total += list.len();
        if hits.len() < limit {
            let take = limit - hits.len();
            hits.extend(list.into_iter().take(take));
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
