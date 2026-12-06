use anyhow::{Context, Result};
use fo_core::GameData;
use fo_core::map::{SCRIPT_TYPE_NAMES, read_map};
use std::path::{Path, PathBuf};

pub(crate) fn info(game: &GameData, name: &str) -> Result<()> {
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

pub(crate) fn ssl(
    file: &Path,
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
