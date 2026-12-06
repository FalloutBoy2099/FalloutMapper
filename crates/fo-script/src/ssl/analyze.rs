use super::preprocess::Pre;
use super::{Kind, SourceProvider, Token, number};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// Les faits d'une procédure.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProcFacts {
    pub name: String,
    /// 0 : définie dans le fichier analysé ; sinon dans un fichier inclus (les lignes ne valent alors que pour ce fichier).
    pub file: u16,
    /// Ligne de `procedure nom … begin` et ligne du `end` qui la ferme.
    pub line: u32,
    pub end_line: u32,
    pub arg_count: usize,
    pub calls: BTreeSet<String>,
    pub gvar_read: BTreeSet<i64>,
    pub gvar_write: BTreeSet<i64>,
    pub mvar_read: BTreeSet<i64>,
    pub mvar_write: BTreeSet<i64>,
    pub lvar_read: BTreeSet<i64>,
    pub lvar_write: BTreeSet<i64>,
    /// Numéros de message (`mstr`, `Reply`, `NOption`, `message_str`…).
    pub messages: BTreeSet<i64>,
    /// Prototypes créés (`create_object_sid`, `create_object`).
    pub created: BTreeSet<i64>,
    /// Références dont l'argument n'est pas un littéral (non suivies).
    pub dynamic: usize,
}

#[derive(Debug, Clone, Default)]
pub struct ScriptFacts {
    pub procedures: Vec<ProcFacts>,
    /// Procédures déclarées (`procedure x;`) sans corps dans ce fichier.
    pub undefined: Vec<String>,
    pub includes: Vec<String>,
    /// Inclusions introuvables : les macros qu'elles définissent manquent, les numéros peuvent rester non résolus.
    pub missing_includes: Vec<String>,
}

impl ScriptFacts {
    pub fn find(&self, name: &str) -> Option<&ProcFacts> {
        self.procedures.iter().find(|p| p.name == name)
    }

    /// Procédures qui appellent `name`.
    pub fn callers_of(&self, name: &str) -> Vec<&str> {
        self.procedures
            .iter()
            .filter(|p| p.calls.contains(name))
            .map(|p| p.name.as_str())
            .collect()
    }

    /// Procédures jamais appelées et qui ne sont pas des points d'entrée du moteur (`start`, `*_p_proc`).
    pub fn unused(&self) -> Vec<&str> {
        self.procedures
            .iter()
            .filter(|p| !is_entry_point(&p.name) && self.callers_of(&p.name).is_empty())
            .map(|p| p.name.as_str())
            .collect()
    }

    /// Procédures qui lisent ou écrivent la variable globale `n`.
    pub fn users_of_gvar(&self, n: i64) -> Vec<(&str, bool)> {
        let mut out = Vec::new();
        for p in &self.procedures {
            if p.gvar_write.contains(&n) {
                out.push((p.name.as_str(), true));
            } else if p.gvar_read.contains(&n) {
                out.push((p.name.as_str(), false));
            }
        }
        out
    }

    pub fn all_gvars(&self) -> BTreeSet<i64> {
        self.procedures
            .iter()
            .flat_map(|p| p.gvar_read.iter().chain(&p.gvar_write))
            .copied()
            .collect()
    }
}

/// Points d'entrée appelés par le moteur : `start` et les procédures `*_p_proc` (et `*_proc` des dialogues du moteur).
fn is_entry_point(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n == "start"
        || n.ends_with("_p_proc")
        || matches!(n.as_str(), "talk_p_proc" | "combat" | "critter_p_proc")
}

/// Fonctions dont le premier argument littéral est un numéro de variable globale / de carte / locale (lecture ou écriture).
fn var_kind(name: &str) -> Option<(u8, bool)> {
    Some(match name {
        "global_var" => (0, false),
        "set_global_var" => (0, true),
        "map_var" => (1, false),
        "set_map_var" => (1, true),
        "local_var" => (2, false),
        "set_local_var" => (2, true),
        _ => return None,
    })
}

/// Fonctions dont le premier argument est un numéro de message du script (fichier `.msg` du même nom).
fn is_message_fn(name: &str) -> bool {
    matches!(
        name,
        "mstr"
            | "Reply"
            | "NMessage"
            | "GMessage"
            | "BMessage"
            | "NOption"
            | "GOption"
            | "BOption"
            | "NLowOption"
            | "GLowOption"
            | "BLowOption"
    )
}

fn is_create_fn(name: &str) -> bool {
    matches!(
        name,
        "create_object_sid" | "create_object" | "create_object_sid_"
    )
}

/// Analyse `text` : préprocesse (les inclusions viennent de `provider`), repère les procédures, puis relève leurs faits.
pub fn analyze(text: &str, provider: &dyn SourceProvider) -> ScriptFacts {
    let mut pre = Pre::new(provider);
    pre.process(text, 0, 0);
    let raw = std::mem::take(&mut pre.out);
    let expanded = pre.expand(&raw, 0, &HashSet::new());
    // Les procédures des en-têtes comptent aussi (le compilateur les inclut dans le script) ; elles portent le numéro de leur fichier.
    let toks: Vec<&Token> = expanded.iter().collect();
    let mut facts = ScriptFacts {
        includes: pre.includes.clone(),
        missing_includes: pre.missing.clone(),
        ..ScriptFacts::default()
    };

    // 1. Noms de procédures (déclarations et définitions).
    let mut names: BTreeSet<String> = BTreeSet::new();
    for (i, t) in toks.iter().enumerate() {
        if t.kind == Kind::Ident
            && t.text == "procedure"
            && let Some(n) = toks.get(i + 1).filter(|n| n.kind == Kind::Ident)
        {
            names.insert(n.text.clone());
        }
    }
    // 2. Corps.
    let mut defined: BTreeSet<String> = BTreeSet::new();
    let mut i = 0;
    while i < toks.len() {
        let t = toks[i];
        if !(t.kind == Kind::Ident && t.text == "procedure") {
            i += 1;
            continue;
        }
        let Some(name) = toks.get(i + 1).filter(|n| n.kind == Kind::Ident) else {
            i += 1;
            continue;
        };
        let mut j = i + 2;
        let mut arg_count = 0;
        if toks.get(j).is_some_and(|x| x.text == "(") {
            let mut level = 0;
            while j < toks.len() {
                match toks[j].text.as_str() {
                    "(" => level += 1,
                    ")" => {
                        level -= 1;
                        if level == 0 {
                            j += 1;
                            break;
                        }
                    }
                    "variable" => arg_count += 1,
                    _ => {}
                }
                j += 1;
            }
        }
        if toks.get(j).is_none_or(|x| x.text != "begin") {
            // Déclaration en avant (`procedure nom;`).
            i = j.max(i + 2);
            continue;
        }
        let begin = j;
        let (mut depth, mut k) = (0i32, begin);
        let mut end = toks.len().saturating_sub(1);
        while k < toks.len() {
            match toks[k].text.as_str() {
                "begin" if toks[k].kind == Kind::Ident => depth += 1,
                "end" if toks[k].kind == Kind::Ident => {
                    depth -= 1;
                    if depth == 0 {
                        end = k;
                        break;
                    }
                }
                _ => {}
            }
            k += 1;
        }
        let mut p = ProcFacts {
            name: name.text.clone(),
            file: t.file,
            line: t.line,
            end_line: toks[end].line,
            arg_count,
            ..ProcFacts::default()
        };
        scan_body(&toks[begin + 1..end.max(begin + 1)], &names, &mut p);
        defined.insert(p.name.clone());
        facts.procedures.push(p);
        i = end + 1;
    }
    facts.undefined = names.difference(&defined).cloned().collect();
    facts
}

fn scan_body(body: &[&Token], names: &BTreeSet<String>, p: &mut ProcFacts) {
    let mut i = 0;
    while i < body.len() {
        let t = body[i];
        if t.kind != Kind::Ident {
            i += 1;
            continue;
        }
        let name = t.text.as_str();
        // Appel d'une procédure du script (`nom(...)` ou `call nom`).
        if names.contains(name) && name != p.name
            || (names.contains(name) && name == p.name && i > 0 && body[i - 1].text == "call")
        {
            p.calls.insert(name.to_string());
        } else if name == p.name && i > 0 && body[i - 1].text != "procedure" {
            // Appel récursif.
            p.calls.insert(name.to_string());
        }
        let open = body.get(i + 1).is_some_and(|x| x.text == "(");
        let first = body.get(i + 2).filter(|_| open);
        let literal = first.and_then(|x| (x.kind == Kind::Num).then(|| number(&x.text)).flatten());
        let counted = var_kind(name).is_some()
            || is_message_fn(name)
            || is_create_fn(name)
            || name == "message_str";
        if counted && open {
            if name == "message_str" {
                // `message_str(sid, n)` : le numéro est le deuxième argument.
                let n = body[i + 2..]
                    .iter()
                    .position(|x| x.text == ",")
                    .and_then(|c| body.get(i + 2 + c + 1))
                    .and_then(|x| (x.kind == Kind::Num).then(|| number(&x.text)).flatten());
                match n {
                    Some(n) => {
                        p.messages.insert(n);
                    }
                    None => p.dynamic += 1,
                }
            } else {
                match literal {
                    // Un littéral suivi d'un opérateur (`n + 1`) n'est pas la valeur seule : on ne la suit pas.
                    Some(n)
                        if body
                            .get(i + 3)
                            .is_some_and(|x| matches!(x.text.as_str(), ")" | ",")) =>
                    {
                        if let Some((kind, write)) = var_kind(name) {
                            let set = match (kind, write) {
                                (0, false) => &mut p.gvar_read,
                                (0, true) => &mut p.gvar_write,
                                (1, false) => &mut p.mvar_read,
                                (1, true) => &mut p.mvar_write,
                                (_, false) => &mut p.lvar_read,
                                (_, true) => &mut p.lvar_write,
                            };
                            set.insert(n);
                        } else if is_message_fn(name) {
                            p.messages.insert(n);
                        } else {
                            p.created.insert(n);
                        }
                    }
                    _ => p.dynamic += 1,
                }
            }
        }
        i += 1;
    }
}

/// Nombre de références par variable globale dans tout le script (utile pour classer).
pub fn gvar_usage(facts: &ScriptFacts) -> BTreeMap<i64, (usize, usize)> {
    let mut m: BTreeMap<i64, (usize, usize)> = BTreeMap::new();
    for p in &facts.procedures {
        for &n in &p.gvar_read {
            m.entry(n).or_default().0 += 1;
        }
        for &n in &p.gvar_write {
            m.entry(n).or_default().1 += 1;
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::super::MemoryProvider;
    use super::*;
    use std::collections::HashMap;

    fn provider() -> MemoryProvider {
        let mut m = HashMap::new();
        m.insert("defs.h".to_string(), "#define GVAR_QUEST 42\n#define LVAR_SEEN 3\n#define say(n) display_msg(mstr(n))\n#ifndef GUARD\n#define GUARD 1\n#define OTHER 7\n#endif\n".to_string());
        MemoryProvider(m)
    }

    const SRC: &str = r#"
#include "defs.h"
procedure start;
procedure helper(variable a, variable b);
procedure unused_one;

procedure start begin
   if (global_var(GVAR_QUEST) == 0) then begin
      set_global_var(GVAR_QUEST, 1);
      call helper(1, 2);
   end
   say(100);
end

procedure helper(variable a, variable b) begin
   variable x;
   x := local_var(LVAR_SEEN);
   set_local_var(LVAR_SEEN, 1);
   display_msg(message_str(SCRIPT_REALNAME, 205));
   x := create_object_sid(0x1000012, 0, 0, -1);
   x := map_var(OTHER);
   set_global_var(GVAR_QUEST + 1, 3);
end

procedure unused_one begin
end
"#;

    #[test]
    fn finds_procedures_calls_and_variables() {
        let f = analyze(SRC, &provider());
        assert!(f.missing_includes.is_empty(), "{:?}", f.missing_includes);
        let names: Vec<&str> = f.procedures.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["start", "helper", "unused_one"]);
        let start = f.find("start").unwrap();
        assert!(start.calls.contains("helper"));
        assert_eq!(start.gvar_read.iter().copied().collect::<Vec<_>>(), [42]);
        assert_eq!(start.gvar_write.iter().copied().collect::<Vec<_>>(), [42]);
        assert_eq!(
            start.messages.iter().copied().collect::<Vec<_>>(),
            [100],
            "macro `say(n)` développée"
        );
        let helper = f.find("helper").unwrap();
        assert_eq!(helper.arg_count, 2);
        assert_eq!(helper.lvar_read.iter().copied().collect::<Vec<_>>(), [3]);
        assert_eq!(helper.lvar_write.iter().copied().collect::<Vec<_>>(), [3]);
        assert_eq!(helper.messages.iter().copied().collect::<Vec<_>>(), [205]);
        assert_eq!(
            helper.created.iter().copied().collect::<Vec<_>>(),
            [0x1000012]
        );
        assert_eq!(helper.mvar_read.iter().copied().collect::<Vec<_>>(), [7]);
        assert_eq!(
            helper.dynamic, 1,
            "`GVAR_QUEST + 1` n'est pas un littéral seul"
        );
        assert_eq!(f.callers_of("helper"), ["start"]);
        assert_eq!(f.unused(), ["unused_one"]);
        assert_eq!(f.users_of_gvar(42), [("start", true)]);
    }

    #[test]
    fn missing_include_is_reported_and_conditions_follow_defines() {
        let f = analyze(
            "#include \"nope.h\"\n#ifdef NOPE\nprocedure hidden begin\nend\n#endif\nprocedure shown begin\nend\n",
            &MemoryProvider::default(),
        );
        assert_eq!(f.missing_includes, ["nope.h"]);
        assert_eq!(
            f.procedures
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>(),
            ["shown"]
        );
    }

    #[test]
    fn nested_begin_end_and_lines() {
        let f = analyze(
            "procedure a begin\n  if (1) then begin\n    while (1) do begin\n    end\n  end\nend\nprocedure b begin\nend\n",
            &MemoryProvider::default(),
        );
        let (a, b) = (f.find("a").unwrap(), f.find("b").unwrap());
        assert_eq!((a.line, a.end_line, b.line), (1, 6, 7));
    }

    #[test]
    fn recursion_and_forward_declarations() {
        let f = analyze(
            "procedure loopy;\nprocedure never;\nprocedure loopy begin\n  call loopy;\nend\n",
            &MemoryProvider::default(),
        );
        assert_eq!(
            f.find("loopy")
                .unwrap()
                .calls
                .iter()
                .cloned()
                .collect::<Vec<_>>(),
            ["loopy"]
        );
        assert_eq!(f.undefined, ["never"]);
    }
}
