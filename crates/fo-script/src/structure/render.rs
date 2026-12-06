use super::Node;
use std::fmt::Write;

pub(crate) fn render(nodes: &[Node], depth: usize, out: &mut String) {
    let pad = "    ".repeat(depth);
    for n in nodes {
        match n {
            Node::Label(a) => {
                let _ = writeln!(out, "{}L_{a:04X}:", "    ".repeat(depth.saturating_sub(1)));
            }
            Node::Stmt(a, s) => {
                let _ = writeln!(out, "{pad}{s}    // {a:04X}");
            }
            Node::Goto(a, t) => {
                let _ = writeln!(out, "{pad}goto L_{t:04X};    // {a:04X}");
            }
            Node::Break(a) => {
                let _ = writeln!(out, "{pad}break;    // {a:04X}");
            }
            Node::Continue(a) => {
                let _ = writeln!(out, "{pad}continue;    // {a:04X}");
            }
            Node::While { cond, body } => {
                let _ = writeln!(out, "{pad}while ({cond}) {{");
                render(body, depth + 1, out);
                let _ = writeln!(out, "{pad}}}");
            }
            Node::For {
                init,
                cond,
                step,
                body,
            } => {
                let _ = writeln!(out, "{pad}for ({init}; {cond}; {step}) {{");
                render(body, depth + 1, out);
                let _ = writeln!(out, "{pad}}}");
            }
            Node::Switch {
                expr,
                cases,
                default,
            } => {
                let _ = writeln!(out, "{pad}switch ({expr}) {{");
                let cpad = "    ".repeat(depth + 1);
                for (val, body) in cases {
                    let _ = writeln!(out, "{cpad}case {val}:");
                    render(body, depth + 2, out);
                }
                if !default.is_empty() {
                    let _ = writeln!(out, "{cpad}default:");
                    render(default, depth + 2, out);
                }
                let _ = writeln!(out, "{pad}}}");
            }
            Node::DoWhile { cond, body } => {
                let _ = writeln!(out, "{pad}do {{");
                render(body, depth + 1, out);
                let _ = writeln!(out, "{pad}}} while ({cond});");
            }
            Node::If { cond, then, els } => {
                let _ = writeln!(out, "{pad}if ({cond}) {{");
                render(then, depth + 1, out);
                render_else(els, depth, out);
            }
        }
    }
}

/// Écrit la fin d'un `if` : `else if` quand la branche sinon n'est qu'un autre `if`.
fn render_else(els: &[Node], depth: usize, out: &mut String) {
    let pad = "    ".repeat(depth);
    match els {
        [] => {
            let _ = writeln!(out, "{pad}}}");
        }
        [
            Node::If {
                cond,
                then,
                els: inner,
            },
        ] => {
            let _ = writeln!(out, "{pad}}} else if ({cond}) {{");
            render(then, depth + 1, out);
            render_else(inner, depth, out);
        }
        _ => {
            let _ = writeln!(out, "{pad}}} else {{");
            render(els, depth + 1, out);
            let _ = writeln!(out, "{pad}}}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Line, structure};
    use super::*;

    fn s(a: u32, t: &str) -> Line {
        Line::Stmt(a, t.to_string())
    }

    fn text(lines: &[Line]) -> String {
        let mut out = String::new();
        render(&structure(lines), 1, &mut out);
        out
    }

    #[test]
    fn if_else() {
        let lines = vec![
            Line::Cond(1, "(x == 1)".into(), 20),
            s(5, "a();"),
            Line::Goto(8, 30),
            Line::Label(20),
            s(20, "b();"),
            Line::Label(30),
            s(30, "c();"),
        ];
        let t = text(&lines);
        assert!(t.contains("if (x == 1) {"), "{t}");
        assert!(t.contains("} else {"), "{t}");
        assert!(!t.contains("goto") && !t.contains("L_"), "{t}");
    }

    #[test]
    fn if_without_else_and_else_if_chain() {
        let lines = vec![
            Line::Cond(1, "(a)".into(), 20),
            s(5, "x();"),
            Line::Goto(8, 40),
            Line::Label(20),
            Line::Cond(21, "(b)".into(), 30),
            s(25, "y();"),
            Line::Goto(28, 40),
            Line::Label(30),
            s(31, "z();"),
            Line::Label(40),
            s(41, "end();"),
        ];
        let t = text(&lines);
        assert!(t.contains("} else if (b) {"), "{t}");
        assert!(t.contains("} else {"), "{t}");
    }

    #[test]
    fn while_with_break_and_continue() {
        let lines = vec![
            Line::Label(10),
            Line::Cond(10, "(i < 5)".into(), 90),
            Line::Cond(12, "(done)".into(), 14),
            Line::Goto(13, 90),
            Line::Label(14),
            s(14, "work();"),
            Line::Goto(20, 10),
            Line::Label(90),
            s(90, "after();"),
        ];
        let t = text(&lines);
        assert!(t.contains("while (i < 5) {"), "{t}");
        assert!(t.contains("if (done) {"), "{t}");
        assert!(t.contains("break;"), "{t}");
        assert!(!t.contains("goto"), "{t}");
    }

    #[test]
    fn do_while_from_backward_conditional_jump() {
        let lines = vec![
            Line::Label(10),
            s(10, "poll();"),
            Line::Cond(12, "(ready())".into(), 10),
            s(14, "go();"),
        ];
        let t = text(&lines);
        assert!(
            t.contains("do {") && t.contains("} while (!(ready()));"),
            "{t}"
        );
        assert!(!t.contains("goto"), "{t}");
    }

    #[test]
    fn unstructurable_jump_stays_a_goto() {
        let lines = vec![
            Line::Goto(1, 50),
            s(2, "a();"),
            Line::Label(50),
            s(50, "b();"),
        ];
        let t = text(&lines);
        assert!(t.contains("goto L_0032;"), "{t}");
        assert!(t.contains("L_0032:"), "{t}");
    }

    #[test]
    fn for_loop_from_init_while_step() {
        let lines = vec![
            s(1, "LVar0 := 0;"),
            Line::Label(10),
            Line::Cond(10, "(LVar0 < 10)".into(), 90),
            s(14, "work(LVar0);"),
            s(20, "LVar0 := (LVar0 + 1);"),
            Line::Goto(26, 10),
            Line::Label(90),
            s(90, "done();"),
        ];
        let t = text(&lines);
        assert!(
            t.contains("for (LVar0 := 0; LVar0 < 10; LVar0 := (LVar0 + 1)) {"),
            "{t}"
        );
        assert!(t.contains("work(LVar0);"), "{t}");
        assert!(!t.contains("while"), "{t}");
    }

    #[test]
    fn switch_from_equality_else_if_chain() {
        let lines = vec![
            Line::Cond(1, "(x == 1)".into(), 10),
            s(2, "a();"),
            Line::Goto(3, 90),
            Line::Label(10),
            Line::Cond(10, "(x == 2)".into(), 20),
            s(11, "b();"),
            Line::Goto(12, 90),
            Line::Label(20),
            Line::Cond(20, "(x == 3)".into(), 30),
            s(21, "c();"),
            Line::Goto(22, 90),
            Line::Label(30),
            s(30, "other();"),
            Line::Label(90),
        ];
        let t = text(&lines);
        assert!(t.contains("switch (x) {"), "{t}");
        assert!(t.contains("case 1:"), "{t}");
        assert!(t.contains("case 2:"), "{t}");
        assert!(t.contains("case 3:"), "{t}");
        assert!(t.contains("default:"), "{t}");
    }
}
