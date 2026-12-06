use super::{Kind, SourceProvider, Token, lex, number};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone)]
struct Macro {
    params: Option<Vec<String>>,
    body: Vec<Token>,
}

pub(super) struct Pre<'a> {
    provider: &'a dyn SourceProvider,
    macros: HashMap<String, Macro>,
    pub(super) out: Vec<Token>,
    pub(super) includes: Vec<String>,
    pub(super) missing: Vec<String>,
    files: u16,
}

impl<'a> Pre<'a> {
    pub(super) fn new(provider: &'a dyn SourceProvider) -> Self {
        Self {
            provider,
            macros: HashMap::new(),
            out: Vec::new(),
            includes: Vec::new(),
            missing: Vec::new(),
            files: 0,
        }
    }
}

impl Pre<'_> {
    pub(super) fn process(&mut self, text: &str, file: u16, depth: u32) {
        // Lignes logiques : une barre oblique inversée en fin de ligne continue la ligne.
        let mut lines: Vec<(u32, String)> = Vec::new();
        let mut pending: Option<(u32, String)> = None;
        for (n, raw) in text.lines().enumerate() {
            let n = n as u32 + 1;
            let cont = raw.trim_end().ends_with('\\');
            let piece = if cont {
                raw.trim_end().trim_end_matches('\\')
            } else {
                raw
            };
            match pending.take() {
                Some((first, mut acc)) => {
                    acc.push(' ');
                    acc.push_str(piece);
                    if cont {
                        pending = Some((first, acc));
                    } else {
                        lines.push((first, acc));
                    }
                }
                None => {
                    if cont {
                        pending = Some((n, piece.to_string()));
                    } else {
                        lines.push((n, piece.to_string()));
                    }
                }
            }
        }
        if let Some(p) = pending {
            lines.push(p);
        }
        // Pile des conditions : (branche active, une branche a déjà été prise, le parent est actif).
        let mut cond: Vec<(bool, bool, bool)> = Vec::new();
        let active = |c: &Vec<(bool, bool, bool)>| c.last().is_none_or(|x| x.0);
        // Les blocs de texte hors directive sont lexés d'un seul tenant : une macro à arguments peut s'étendre sur plusieurs lignes.
        let mut block = String::new();
        let mut block_line = 1u32;
        let mut block_gap = 0u32;
        let flush = |this: &mut Self, block: &mut String, line: u32| {
            if !block.is_empty() {
                let toks = lex(block, line, file);
                this.out.extend(toks);
                block.clear();
            }
        };
        let mut last_line = 0u32;
        for (n, line) in lines {
            let t = line.trim_start();
            if let Some(rest) = t.strip_prefix('#') {
                let rest = rest.trim_start();
                let (word, args) = rest
                    .split_once(|c: char| c.is_whitespace())
                    .unwrap_or((rest, ""));
                let args = args.trim();
                match word {
                    "ifdef" | "ifndef" | "if" => {
                        let parent = active(&cond);
                        let name = args.split_whitespace().next().unwrap_or("");
                        let value = match word {
                            "ifdef" => self.macros.contains_key(name),
                            "ifndef" => !self.macros.contains_key(name),
                            _ => self.eval_if(args),
                        };
                        cond.push((parent && value, parent && value, parent));
                    }
                    "else" => {
                        if let Some(c) = cond.last_mut() {
                            c.0 = c.2 && !c.1;
                            c.1 = c.1 || c.0;
                        }
                    }
                    "elif" => {
                        let v = self.eval_if(args);
                        if let Some(c) = cond.last_mut() {
                            c.0 = c.2 && !c.1 && v;
                            c.1 = c.1 || c.0;
                        }
                    }
                    "endif" => {
                        cond.pop();
                    }
                    _ if !active(&cond) => {}
                    "define" => {
                        let name_end = args
                            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                            .unwrap_or(args.len());
                        let name = &args[..name_end];
                        if !name.is_empty() {
                            let after = &args[name_end..];
                            // Une macro à paramètres : la parenthèse suit le nom sans espace.
                            let (params, body_text) = match after.strip_prefix('(') {
                                Some(p) => match p.split_once(')') {
                                    Some((ps, body)) => (
                                        Some(
                                            ps.split(',')
                                                .map(|s| s.trim().to_string())
                                                .filter(|s| !s.is_empty())
                                                .collect(),
                                        ),
                                        body,
                                    ),
                                    None => (None, after),
                                },
                                None => (None, after),
                            };
                            self.macros.insert(
                                name.to_string(),
                                Macro {
                                    params,
                                    body: lex(body_text, n, file),
                                },
                            );
                        }
                    }
                    "undef" => {
                        self.macros
                            .remove(args.split_whitespace().next().unwrap_or(""));
                    }
                    "include" => {
                        flush(self, &mut block, block_line);
                        // Le nom est entre guillemets ou chevrons ; ce qui suit (un commentaire) est ignoré.
                        let name = match args.chars().next() {
                            Some(open @ ('"' | '<')) => {
                                let close = if open == '"' { '"' } else { '>' };
                                args[1..].split(close).next().unwrap_or("").trim()
                            }
                            _ => args.split_whitespace().next().unwrap_or(""),
                        };
                        self.includes.push(name.to_string());
                        if depth < 16 {
                            match self.provider.read(name) {
                                Some(text) => {
                                    self.files = self.files.saturating_add(1);
                                    let id = self.files;
                                    self.process(&text, id, depth + 1);
                                }
                                None => self.missing.push(name.to_string()),
                            }
                        }
                    }
                    _ => {}
                }
            } else if active(&cond) {
                if block.is_empty() {
                    block_line = n;
                    block_gap = 0;
                } else {
                    // Les lignes vides ou masquées entre deux lignes du bloc gardent les numéros de ligne justes.
                    for _ in 0..(n - last_line) {
                        block.push('\n');
                    }
                    block_gap += n - last_line;
                }
                block.push_str(&line);
                last_line = n;
            } else {
                flush(self, &mut block, block_line);
            }
        }
        let _ = block_gap;
        flush(self, &mut block, block_line);
    }

    fn eval_if(&self, expr: &str) -> bool {
        let e = expr.trim();
        if let Some(n) = number(e) {
            return n != 0;
        }
        if let Some(inner) = e.strip_prefix("defined") {
            let name = inner.trim().trim_matches(|c| c == '(' || c == ')').trim();
            return self.macros.contains_key(name);
        }
        if let Some(m) = self.macros.get(e) {
            return m
                .body
                .first()
                .and_then(|t| number(&t.text))
                .is_none_or(|n| n != 0);
        }
        true
    }

    /// Étend les macros d'un flux de jetons (récursivement, avec une profondeur limitée).
    pub(super) fn expand(&self, toks: &[Token], depth: u32, hide: &HashSet<String>) -> Vec<Token> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < toks.len() {
            let t = &toks[i];
            let macro_def = (t.kind == Kind::Ident && depth < 12 && !hide.contains(&t.text))
                .then(|| self.macros.get(&t.text))
                .flatten();
            let Some(m) = macro_def else {
                out.push(t.clone());
                i += 1;
                continue;
            };
            let mut inner_hide = hide.clone();
            inner_hide.insert(t.text.clone());
            let retag = |mut v: Vec<Token>| {
                for x in &mut v {
                    x.line = t.line;
                    x.file = t.file;
                }
                v
            };
            match &m.params {
                None => {
                    out.extend(self.expand(&retag(m.body.clone()), depth + 1, &inner_hide));
                    i += 1;
                }
                Some(params) => {
                    if toks.get(i + 1).is_none_or(|n| n.text != "(") {
                        out.push(t.clone());
                        i += 1;
                        continue;
                    }
                    // Arguments : jusqu'à la parenthèse fermante correspondante, séparés par les virgules de niveau 0.
                    let (mut j, mut level) = (i + 2, 1);
                    let mut args: Vec<Vec<Token>> = vec![Vec::new()];
                    while j < toks.len() {
                        match toks[j].text.as_str() {
                            "(" => level += 1,
                            ")" => {
                                level -= 1;
                                if level == 0 {
                                    break;
                                }
                            }
                            "," if level == 1 => {
                                args.push(Vec::new());
                                j += 1;
                                continue;
                            }
                            _ => {}
                        }
                        if let Some(a) = args.last_mut() {
                            a.push(toks[j].clone());
                        }
                        j += 1;
                    }
                    let mut body = Vec::new();
                    for bt in &m.body {
                        match params.iter().position(|p| *p == bt.text) {
                            Some(k) if bt.kind == Kind::Ident => {
                                body.extend(args.get(k).cloned().unwrap_or_default())
                            }
                            _ => body.push(bt.clone()),
                        }
                    }
                    out.extend(self.expand(&retag(body), depth + 1, &inner_hide));
                    i = j + 1;
                }
            }
        }
        out
    }
}
