//! Outils d'analyse statique et de lint des scripts SSL / INT.

use super::print;
use anyhow::{Context, Result};
use fo_core::GameData;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;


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
