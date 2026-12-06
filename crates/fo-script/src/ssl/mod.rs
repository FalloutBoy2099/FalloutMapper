//! Analyse statique d'une source SSL (sans la compiler) : lexeur, préprocesseur (`#include`, `#define`, conditions), repérage des
//! procédures, puis faits par procédure : appels aux autres procédures, variables globales / de carte / locales lues et écrites,
//! messages affichés, objets créés. Le but est de répondre vite à « qui appelle quoi ? » et « où sert cette variable ? »
//! sans passer par le compilateur.
//!
//! Ce n'est pas un analyseur complet du langage : les arguments non littéraux (une variable, une expression) ne sont pas suivis ;
//! leur nombre est seulement compté (`dynamic`).


mod analyze;
mod preprocess;

pub use analyze::{ProcFacts, ScriptFacts, analyze, gvar_usage};

use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Ident,
    Num,
    Str,
    Punct,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub kind: Kind,
    pub text: String,
    /// Ligne (à partir de 1) du fichier d'où vient le jeton ; pour un jeton issu d'une macro, ligne de l'appel.
    pub line: u32,
    /// 0 : le fichier analysé ; sinon un fichier inclus.
    pub file: u16,
}

/// Fournit le texte d'un fichier inclus (`#include "x.h"`).
pub trait SourceProvider {
    fn read(&self, name: &str) -> Option<String>;
}

/// Cherche les inclusions dans des dossiers (la source elle-même est lue en Latin-1, comme le compilateur).
#[derive(Debug)]
pub struct DirProvider {
    pub dirs: Vec<PathBuf>,
}

impl SourceProvider for DirProvider {
    fn read(&self, name: &str) -> Option<String> {
        let name = name.replace('\\', "/");
        for d in &self.dirs {
            let direct = d.join(&name);
            let path = if direct.is_file() {
                Some(direct)
            } else {
                find_ignore_case(d, &name)
            };
            if let Some(p) = path
                && let Ok(bytes) = std::fs::read(p)
            {
                return Some(bytes.iter().map(|&b| b as char).collect());
            }
        }
        None
    }
}

/// Recherche insensible à la casse (les sources viennent de Windows, les en-têtes sont souvent écrits en minuscules ou en majuscules).
fn find_ignore_case(dir: &Path, name: &str) -> Option<PathBuf> {
    let mut cur = dir.to_path_buf();
    for part in name.split('/').filter(|p| !p.is_empty() && *p != ".") {
        let found = std::fs::read_dir(&cur)
            .ok()?
            .flatten()
            .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(part))?;
        cur = found.path();
    }
    cur.is_file().then_some(cur)
}

/// Fournisseur en mémoire (tests).
#[derive(Default, Debug)]
pub struct MemoryProvider(pub HashMap<String, String>);

impl SourceProvider for MemoryProvider {
    fn read(&self, name: &str) -> Option<String> {
        self.0.get(name).cloned()
    }
}

/// Découpe un texte en jetons ; les commentaires `//` et `/* */` disparaissent.
pub fn lex(text: &str, first_line: u32, file: u16) -> Vec<Token> {
    let b: Vec<char> = text.chars().collect();
    let (mut i, mut line) = (0usize, first_line);
    let mut out = Vec::new();
    while i < b.len() {
        let c = b[i];
        if c == '\n' {
            line += 1;
            i += 1;
        } else if c.is_whitespace() {
            i += 1;
        } else if c == '/' && b.get(i + 1) == Some(&'/') {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && b.get(i + 1) == Some(&'*') {
            i += 2;
            while i < b.len() && !(b[i] == '*' && b.get(i + 1) == Some(&'/')) {
                if b[i] == '\n' {
                    line += 1;
                }
                i += 1;
            }
            i += 2;
        } else if c == '"' {
            let start = i + 1;
            i += 1;
            while i < b.len() && b[i] != '"' && b[i] != '\n' {
                i += 1;
            }
            out.push(Token {
                kind: Kind::Str,
                text: b[start..i.min(b.len())].iter().collect(),
                line,
                file,
            });
            i += 1;
        } else if c.is_ascii_digit() {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == '.') {
                i += 1;
            }
            out.push(Token {
                kind: Kind::Num,
                text: b[start..i].iter().collect(),
                line,
                file,
            });
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_') {
                i += 1;
            }
            out.push(Token {
                kind: Kind::Ident,
                text: b[start..i].iter().collect(),
                line,
                file,
            });
        } else {
            // Opérateurs à deux caractères utiles pour reconnaître `:=` et les comparaisons.
            let two: String = b[i..(i + 2).min(b.len())].iter().collect();
            if matches!(
                two.as_str(),
                ":=" | "==" | "!=" | "<=" | ">=" | "&&" | "||" | "<<" | ">>" | "+=" | "-="
            ) {
                out.push(Token {
                    kind: Kind::Punct,
                    text: two,
                    line,
                    file,
                });
                i += 2;
            } else {
                out.push(Token {
                    kind: Kind::Punct,
                    text: c.to_string(),
                    line,
                    file,
                });
                i += 1;
            }
        }
    }
    out
}

/// Valeur d'un littéral numérique (décimal, `0x…`).
pub fn number(text: &str) -> Option<i64> {
    let t = text.trim_end_matches(['L', 'l', 'u', 'U']);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}
