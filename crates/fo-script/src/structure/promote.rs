use super::{Node, strip_parens};

/// Reconnaît une comparaison d'égalité simple `expr == constante` (ou `constante == expr`).
fn eq_case(cond: &str) -> Option<(String, String)> {
    let s = strip_parens(cond.trim());
    let (lhs, rhs) = s.split_once("==")?;
    let (lhs, rhs) = (lhs.trim(), rhs.trim());
    // Rejette les expressions composées contenant && ou || au niveau racine.
    if lhs.contains("&&") || lhs.contains("||") || rhs.contains("&&") || rhs.contains("||") {
        return None;
    }
    let is_lit = |v: &str| {
        v.parse::<i64>().is_ok()
            || (v.starts_with('"') && v.ends_with('"') && v.len() >= 2)
            || v.starts_with("0x")
    };
    if is_lit(rhs) && !lhs.is_empty() {
        Some((lhs.to_string(), rhs.to_string()))
    } else if is_lit(lhs) && !rhs.is_empty() {
        Some((rhs.to_string(), lhs.to_string()))
    } else {
        None
    }
}

/// Transforme une chaîne `if (x == c1) ... else if (x == c2) ... else if (x == c3) ...` (au moins 3 cas) en `switch`.
pub(super) fn promote_switches(nodes: &mut [Node]) {
    for n in nodes.iter_mut() {
        match n {
            Node::If { then, els, .. } => {
                promote_switches(then);
                promote_switches(els);
            }
            Node::While { body, .. }
            | Node::DoWhile { body, .. }
            | Node::For { body, .. } => promote_switches(body),
            Node::Switch { cases, default, .. } => {
                for (_, b) in cases {
                    promote_switches(b);
                }
                promote_switches(default);
            }
            _ => {}
        }
        if let Node::If { cond, .. } = n
            && let Some((expr, _)) = eq_case(cond)
        {
            // Compte les branches consécutives sur la même expression.
            let mut count = 0usize;
            let mut cur: &Node = n;
            while let Node::If { cond: c, els, .. } = cur {
                if eq_case(c).is_some_and(|(e, _)| e == expr) {
                    count += 1;
                    if els.len() == 1 && matches!(els[0], Node::If { .. }) {
                        cur = &els[0];
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }
            if count >= 3 {
                let owned = std::mem::replace(n, Node::Label(0));
                let mut cases = Vec::with_capacity(count);
                let mut default = Vec::new();
                let mut cur_node = Some(owned);
                while let Some(Node::If {
                    cond: c,
                    then,
                    mut els,
                }) = cur_node.take()
                {
                    if let Some((e, val)) = eq_case(&c)
                        && e == expr
                    {
                        cases.push((val, then));
                        if els.len() == 1 && matches!(els[0], Node::If { .. }) {
                            cur_node = Some(els.remove(0));
                        } else {
                            default = els;
                        }
                    } else {
                        default = vec![Node::If {
                            cond: c,
                            then,
                            els,
                        }];
                    }
                }
                *n = Node::Switch {
                    expr,
                    cases,
                    default,
                };
            }
        }
    }
}

/// Extrait le nom de la variable assignée dans une instruction simple (`x := ...;` ou `x = ...;`).
fn assigned_var(stmt: &str) -> Option<&str> {
    let lhs = stmt
        .split_once(":=")
        .or_else(|| stmt.split_once('='))
        .map(|(l, _)| l.trim())?;
    if !lhs.is_empty()
        && lhs
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        Some(lhs)
    } else {
        None
    }
}

fn contains_continue(nodes: &[Node]) -> bool {
    nodes.iter().any(|n| match n {
        Node::Continue(_) => true,
        Node::If { then, els, .. } => contains_continue(then) || contains_continue(els),
        _ => false,
    })
}

/// Reconnaît `init; while (cond) { body...; step; }` sur la même variable de boucle (sans `continue` interne)
/// et le réécrit en `for (init; cond; step) { body... }`.
pub(super) fn promote_for_loops(nodes: &mut Vec<Node>) {
    for n in nodes.iter_mut() {
        match n {
            Node::If { then, els, .. } => {
                promote_for_loops(then);
                promote_for_loops(els);
            }
            Node::While { body, .. }
            | Node::DoWhile { body, .. }
            | Node::For { body, .. } => promote_for_loops(body),
            _ => {}
        }
    }
    let mut i = 0;
    while i + 1 < nodes.len() {
        let can_promote = matches!(&nodes[i], Node::Stmt(_, _))
            && matches!(&nodes[i + 1], Node::While { .. })
            && {
                let Node::Stmt(_, init) = &nodes[i] else {
                    unreachable!()
                };
                let Node::While { cond, body } = &nodes[i + 1] else {
                    unreachable!()
                };
                if let (Some(v_init), Some(Node::Stmt(_, step))) = (assigned_var(init), body.last())
                {
                    assigned_var(step) == Some(v_init)
                        && cond.contains(v_init)
                        && !contains_continue(&body[..body.len() - 1])
                } else {
                    false
                }
            };
        if can_promote {
            let Node::Stmt(_, init) = nodes.remove(i) else {
                unreachable!()
            };
            let Node::While { cond, mut body } = nodes.remove(i) else {
                unreachable!()
            };
            let Some(Node::Stmt(_, step)) = body.pop() else {
                unreachable!()
            };
            nodes.insert(
                i,
                Node::For {
                    init: init.trim_end_matches(';').trim().to_string(),
                    cond,
                    step: step.trim_end_matches(';').trim().to_string(),
                    body,
                },
            );
        }
        i += 1;
    }
}
