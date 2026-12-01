//! Serveur MCP (Model Context Protocol, JSON-RPC 2.0 sur stdin/stdout) exposant les outils d'analyse FalloutMapper.

use crate::tools;
use anyhow::{Context, Result, bail};
use fo_core::GameData;
use fo_core::map::read_map;
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const PROTOCOL_VERSION: &str = "2024-11-05";

pub fn serve(game: Option<Arc<GameData>>) -> Result<()> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("JSON invalide : {e}") }
                });
                writeln!(out, "{err}")?;
                out.flush()?;
                continue;
            }
        };
        if let Some(reply) = handle_request(game.as_ref(), &req) {
            writeln!(out, "{reply}")?;
            out.flush()?;
        }
    }
    Ok(())
}

pub fn handle_request(game: Option<&Arc<GameData>>, req: &Value) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    // Les notifications (sans id) ne reçoivent pas de réponse.
    if id.is_none() || method.starts_with("notifications/") {
        return None;
    }
    let id = id.unwrap();
    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": { "tools": {} },
            "serverInfo": {
                "name": "fomap",
                "version": env!("CARGO_PKG_VERSION"),
            }
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tool_definitions() })),
        "tools/call" => {
            let params = req.get("params").cloned().unwrap_or(Value::Null);
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match call_tool(game, name, &args) {
                Ok(data) => Ok(json!({
                    "content": [{
                        "type": "text",
                        "text": serde_json::to_string_pretty(&data).unwrap_or_default()
                    }]
                })),
                Err(e) => Ok(json!({
                    "isError": true,
                    "content": [{
                        "type": "text",
                        "text": e.to_string()
                    }]
                })),
            }
        }
        other => Err((-32601, format!("méthode inconnue : {other}"))),
    };
    Some(match result {
        Ok(res) => json!({ "jsonrpc": "2.0", "id": id, "result": res }),
        Err((code, message)) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": message }
        }),
    })
}

fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "list_maps",
            "description": "Liste les cartes de l'installation Fallout 1/2 (fichier, numéro, nom affiché).",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "check_map",
            "description": "Contrôle une carte (objets hors grille, doublons, prototypes/scripts/sorties invalides).",
            "inputSchema": {
                "type": "object",
                "properties": { "map": { "type": "string", "description": "Nom de la carte (sans .map)" } },
                "required": ["map"]
            }
        }),
        json!({
            "name": "reach_map",
            "description": "Calcule l'accessibilité à pied (sorties et portes atteignables) depuis le point de départ.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "map": { "type": "string" },
                    "elevation": { "type": "integer", "default": 0 }
                },
                "required": ["map"]
            }
        }),
        json!({
            "name": "find_pid",
            "description": "Recherche toutes les occurrences d'un PID (hex ou décimal) dans toutes les cartes du jeu.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "pid": { "type": "string", "description": "PID hexadécimal (ex: 02000001) ou décimal" },
                    "limit": { "type": "integer", "default": 50 }
                },
                "required": ["pid"]
            }
        }),
        json!({
            "name": "analyze_ssl",
            "description": "Analyse statique d'un fichier source SSL (procédures, appels, GVAR/MVAR/LVAR, messages).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "file": { "type": "string", "description": "Chemin du fichier .ssl" },
                    "includes": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["file"]
            }
        }),
        json!({
            "name": "lint_script",
            "description": "Contrôle statique d'un script (.ssl sur disque ou .int compilé du jeu).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": { "type": "string", "description": "Chemin .ssl/.int ou nom de script du jeu" },
                    "includes": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["target"]
            }
        }),
        json!({
            "name": "world_encounters",
            "description": "Liste les tables de rencontres aléatoires de data/worldmap.txt.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "filter": { "type": "string", "description": "Filtre optionnel sur le nom ou le contenu" }
                }
            }
        }),
        json!({
            "name": "inspect_save",
            "description": "Inspecte une sauvegarde Fallout 1/2 (fichier SAVE.DAT ou dossier SLOTxx).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Chemin du fichier SAVE.DAT ou du dossier de slot" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "holodisks",
            "description": "Liste les holodisques du Pip-Boy (data/holodisk.txt + pipboy.msg).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "filter": { "type": "string", "description": "Filtre optionnel sur le titre, GVAR ou extrait" }
                }
            }
        }),
        json!({
            "name": "karma",
            "description": "Liste les titres de karma (editor.msg) et réputations (data/karmavar.txt).",
            "inputSchema": { "type": "object", "properties": {} }
        }),
    ]
}

fn require_game(game: Option<&Arc<GameData>>) -> Result<&Arc<GameData>> {
    game.context("aucune installation de jeu ouverte : lancez `fomap -g <dossier> mcp`")
}

fn call_tool(game: Option<&Arc<GameData>>, name: &str, args: &Value) -> Result<Value> {
    match name {
        "list_maps" => {
            let g = require_game(game)?;
            let maps: Vec<Value> = g
                .list_maps()
                .into_iter()
                .map(|m| {
                    json!({
                        "fichier": m.file,
                        "numéro": m.number,
                        "nom": m.display,
                        "mod": g.is_patch_map(&m.file),
                    })
                })
                .collect();
            Ok(json!({ "total": maps.len(), "cartes": maps }))
        }
        "check_map" => {
            let g = require_game(game)?;
            let map_name = args
                .get("map")
                .and_then(Value::as_str)
                .context("paramètre `map` requis")?;
            let bytes = g.read_map_bytes(map_name)?;
            let map = read_map(&bytes, g.as_ref())?;
            let art = fo_core::ArtLibrary::new(g.clone());
            let issues = fo_core::check::check_map(&map, g, &art);
            let list: Vec<Value> = issues
                .iter()
                .map(|i| {
                    json!({
                        "type": i.kind.label(),
                        "élévation": i.elevation,
                        "hex": i.hex,
                        "détail": i.detail,
                    })
                })
                .collect();
            Ok(json!({ "carte": map_name, "problèmes": list }))
        }
        "reach_map" => {
            let g = require_game(game)?;
            let map_name = args
                .get("map")
                .and_then(Value::as_str)
                .context("paramètre `map` requis")?;
            let elevation = args.get("elevation").and_then(Value::as_u64).unwrap_or(0) as usize;
            let bytes = g.read_map_bytes(map_name)?;
            let map = read_map(&bytes, g.as_ref())?;
            let start = map.header.player_tile;
            if start < 0 {
                bail!("la carte n'a pas de point de départ");
            }
            let walk = fo_core::reach::walk_map(&map, elevation, g);
            let seen = fo_core::reach::reachable(&walk.blocked, start as u32);
            let reachable_hexes = seen.iter().filter(|&&b| b).count();
            let (mut ok_exits, mut total_exits, mut ok_doors, mut total_doors) = (0, 0, 0, 0);
            for o in map.objects.get(elevation).into_iter().flatten() {
                if o.tile() < 0 {
                    continue;
                }
                let ok = fo_core::reach::touched(&seen, o.tile() as u32);
                if o.exit_destination().is_some() {
                    total_exits += 1;
                    ok_exits += usize::from(ok);
                } else if o.object_type() == Some(fo_core::ObjectType::Scenery)
                    && g.proto_subtype(o.pid()) == Some(fo_core::formats::scenery_kind::DOOR)
                {
                    total_doors += 1;
                    ok_doors += usize::from(ok);
                }
            }
            Ok(json!({
                "carte": map_name,
                "élévation": elevation,
                "départ": start,
                "hexagones_atteignables": reachable_hexes,
                "sorties_atteignables": ok_exits,
                "sorties_total": total_exits,
                "portes_atteignables": ok_doors,
                "portes_total": total_doors,
            }))
        }
        "find_pid" => {
            let g = require_game(game)?;
            let raw = args
                .get("pid")
                .and_then(Value::as_str)
                .context("paramètre `pid` requis")?;
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize;
            let pid = tools::parse_pid(raw)?;
            Ok(tools::find_pid_data(g, pid, limit))
        }
        "analyze_ssl" => {
            let file = args
                .get("file")
                .and_then(Value::as_str)
                .context("paramètre `file` requis")?;
            let path = Path::new(file);
            let bytes = std::fs::read(path).with_context(|| format!("lecture de {file}"))?;
            let text: String = bytes.iter().map(|&b| b as char).collect();
            let mut dirs: Vec<PathBuf> = path
                .parent()
                .filter(|p| p.is_dir())
                .map(Path::to_path_buf)
                .into_iter()
                .collect();
            if let Some(arr) = args.get("includes").and_then(Value::as_array) {
                dirs.extend(arr.iter().filter_map(Value::as_str).map(PathBuf::from));
            }
            let provider = fo_script::ssl::DirProvider { dirs };
            let facts = fo_script::ssl::analyze(&text, &provider);
            let procs: Vec<Value> = facts
                .procedures
                .iter()
                .map(|p| {
                    json!({
                        "nom": p.name,
                        "args": p.arg_count,
                        "ligne": p.line,
                        "fin": p.end_line,
                        "appels": p.calls,
                        "gvar_lit": p.gvar_read,
                        "gvar_écrit": p.gvar_write,
                        "mvar_lit": p.mvar_read,
                        "mvar_écrit": p.mvar_write,
                    })
                })
                .collect();
            Ok(json!({
                "fichier": file,
                "procédures": procs,
                "inutilisées": facts.unused(),
                "non_définies": facts.undefined,
            }))
        }
        "lint_script" => {
            let target = args
                .get("target")
                .and_then(Value::as_str)
                .context("paramètre `target` requis")?;
            let includes: Vec<PathBuf> = args
                .get("includes")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(PathBuf::from)
                .collect();
            tools::lint_script_data(game, target, &includes)
        }
        "world_encounters" => {
            let g = require_game(game)?;
            let filter = args.get("filter").and_then(Value::as_str);
            tools::encounters_data(g, filter)
        }
        "inspect_save" => {
            let path = args
                .get("path")
                .and_then(Value::as_str)
                .context("paramètre `path` requis")?;
            tools::inspect_save_data(Path::new(path))
        }
        "holodisks" => {
            let g = require_game(game)?;
            let filter = args.get("filter").and_then(Value::as_str);
            tools::holodisks_data(g, filter)
        }
        "karma" => {
            let g = require_game(game)?;
            tools::karma_data(g)
        }
        other => bail!("outil MCP inconnu : {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fo_core::map::{Map, write_map};

    #[test]
    fn mcp_initialize_list_and_call_work() {
        let init = handle_request(None, &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize"}))
            .unwrap();
        assert_eq!(init["result"]["protocolVersion"], PROTOCOL_VERSION);

        let list = handle_request(None, &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}))
            .unwrap();
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 10);

        // Notification : pas de réponse.
        assert!(
            handle_request(
                None,
                &json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
            )
            .is_none()
        );

        // Appel sur un dossier de jeu minimal.
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("fomap_mcp_{}_{id}", std::process::id()));
        std::fs::create_dir_all(dir.join("data/maps")).unwrap();
        let map = Map::new_empty("m1", 1);
        std::fs::write(dir.join("data/maps/m1.map"), write_map(&map).unwrap()).unwrap();
        let game = Arc::new(GameData::open(&dir).unwrap());

        let res = handle_request(
            Some(&game),
            &json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": { "name": "list_maps", "arguments": {} }
            }),
        )
        .unwrap();
        let text = res["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("m1"));

        let bad = handle_request(
            Some(&game),
            &json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": { "name": "does_not_exist", "arguments": {} }
            }),
        )
        .unwrap();
        assert_eq!(bad["result"]["isError"], true);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
