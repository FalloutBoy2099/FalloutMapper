//! Linter statique de scripts Fallout 2 : fonctionne sur les `.int` compilés (sans source) et sur les sources `.ssl`.

use crate::opcode::{self, O_IF, O_INTOP, O_JMP, O_STRINGOP, O_WHILE};
use crate::program::Program;
use crate::ssl::ScriptFacts;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Warning,
    Error,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Severity::Warning => "avertissement",
            Severity::Error => "erreur",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LintIssue {
    pub severity: Severity,
    pub code: &'static str,
    pub procedure: Option<String>,
    pub line: Option<u32>,
    pub message: String,
}

/// Contrôle un script compilé `.int` sans avoir besoin de sa source `.ssl`.
pub fn lint_program(prog: &Program) -> Vec<LintIssue> {
    const O_LOAD_MAP: u16 = 0x80E4;
    let mut issues = Vec::new();

    // 1. Procédures dupliquées.
    let mut seen_procs: HashMap<String, usize> = HashMap::new();
    for (idx, p) in prog.procedures.iter().enumerate() {
        let key = p.name.to_ascii_lowercase();
        if let Some(prev) = seen_procs.insert(key, idx) {
            issues.push(LintIssue {
                severity: Severity::Error,
                code: "duplicate_proc",
                procedure: Some(p.name.clone()),
                line: None,
                message: format!(
                    "procédure `{}` définie plusieurs fois (indices {} et {})",
                    p.name, prev, idx
                ),
            });
        }
    }

    // 2. Contrôles par corps de procédure.
    for (p, body) in prog.procedures.iter().zip(&prog.bodies) {
        if !p.is_implemented() || body.is_empty() {
            continue;
        }
        let offsets: HashSet<u32> = body.iter().map(|ins| ins.offset).collect();
        let body_end = p.body_offset.saturating_add(p.body_size);
        for (i, ins) in body.iter().enumerate() {
            if ins.code == O_STRINGOP && prog.string_arg(ins.arg).is_none() {
                issues.push(LintIssue {
                    severity: Severity::Error,
                    code: "missing_string",
                    procedure: Some(p.name.clone()),
                    line: None,
                    message: format!(
                        "chaîne introuvable à l'offset 0x{:X} (instruction 0x{:X})",
                        ins.arg, ins.offset
                    ),
                });
            }
            if opcode::lookup(ins.code).is_none() {
                issues.push(LintIssue {
                    severity: Severity::Warning,
                    code: "unknown_opcode",
                    procedure: Some(p.name.clone()),
                    line: None,
                    message: format!("opcode inconnu 0x{:04X} à 0x{:X}", ins.code, ins.offset),
                });
            }
            if matches!(ins.code, O_JMP | O_IF | O_WHILE)
                && i > 0
                && body[i - 1].code == O_INTOP
            {
                let target = body[i - 1].arg;
                if target != body_end && !offsets.contains(&target) {
                    issues.push(LintIssue {
                        severity: Severity::Error,
                        code: "invalid_jump",
                        procedure: Some(p.name.clone()),
                        line: None,
                        message: format!(
                            "saut vers 0x{:X} hors des instructions de `{}` (à 0x{:X})",
                            target, p.name, ins.offset
                        ),
                    });
                }
            }
            if ins.code == O_LOAD_MAP {
                let start = i.saturating_sub(3);
                for prev in &body[start..i] {
                    if prev.code == O_STRINGOP
                        && prog
                            .string_arg(prev.arg)
                            .is_some_and(|s| s.trim().is_empty())
                    {
                        issues.push(LintIssue {
                            severity: Severity::Warning,
                            code: "empty_load_map",
                            procedure: Some(p.name.clone()),
                            line: None,
                            message: "appel `load_map` avec un nom de carte vide".into(),
                        });
                    }
                }
            }
        }
    }

    issues
}

/// Contrôle une source `.ssl` à partir de son analyse statique [`ScriptFacts`].
pub fn lint_ssl(facts: &ScriptFacts) -> Vec<LintIssue> {
    let mut issues = Vec::new();
    for inc in &facts.missing_includes {
        issues.push(LintIssue {
            severity: Severity::Error,
            code: "missing_include",
            procedure: None,
            line: None,
            message: format!("fichier inclus introuvable : {inc}"),
        });
    }
    for name in &facts.undefined {
        issues.push(LintIssue {
            severity: Severity::Error,
            code: "undefined_proc",
            procedure: Some(name.to_string()),
            line: None,
            message: format!("procédure `{name}` déclarée mais jamais définie"),
        });
    }
    for name in facts.unused() {
        let line = facts
            .procedures
            .iter()
            .find(|p| p.name == name)
            .map(|p| p.line);
        issues.push(LintIssue {
            severity: Severity::Warning,
            code: "unused_proc",
            procedure: Some(name.to_string()),
            line,
            message: format!("procédure `{name}` jamais appelée"),
        });
    }
    issues
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program::{Instruction, Procedure, StringTable};
    use crate::ssl::{MemoryProvider, analyze};

    #[test]
    fn lint_ssl_reports_missing_include_undefined_and_unused() {
        let src = r#"
#include "missing.h"
procedure start;
procedure ghost;
procedure helper;
procedure start begin
end
procedure helper begin
end
"#;
        let facts = analyze(src, &MemoryProvider::default());
        let issues = lint_ssl(&facts);
        assert!(issues.iter().any(|i| i.code == "missing_include"));
        assert!(issues.iter().any(|i| i.code == "undefined_proc" && i.procedure.as_deref() == Some("ghost")));
        assert!(issues.iter().any(|i| i.code == "unused_proc" && i.procedure.as_deref() == Some("helper")));
    }

    #[test]
    fn lint_program_detects_missing_string_and_invalid_jump() {
        let proc0 = Procedure {
            name: "start".into(),
            name_offset: 6,
            flags: 0,
            time: 0,
            condition_offset: 0,
            body_offset: 100,
            arg_count: 0,
            body_size: 16,
        };
        let prog = Program {
            globals: Vec::new(),
            exported_vars: Vec::new(),
            procedures: vec![proc0],
            bodies: vec![vec![
                Instruction {
                    offset: 100,
                    code: O_STRINGOP,
                    arg: 999,
                },
                Instruction {
                    offset: 106,
                    code: O_INTOP,
                    arg: 5000,
                },
                Instruction {
                    offset: 112,
                    code: O_JMP,
                    arg: 0,
                },
            ]],
            names: StringTable::default(),
            strings: StringTable::default(),
            file_size: 120,
        };
        let issues = lint_program(&prog);
        assert!(issues.iter().any(|i| i.code == "missing_string"));
        assert!(issues.iter().any(|i| i.code == "invalid_jump"));
    }
}
