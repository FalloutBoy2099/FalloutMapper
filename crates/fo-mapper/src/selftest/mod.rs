//! Essai automatique de l'interface (`FO_SELFTEST=<fichier de rapport>`) : des événements souris et clavier sont injectés
//! dans la boucle d'egui (via `raw_input_hook`), donc les vrais gestes — appui, glissement, relâchement, touches — passent
//! par le même code que pour un utilisateur. Le rapport est écrit dans le fichier, puis l'application se ferme.

use crate::app::MapperApp;
mod maps;
mod scenario;
mod tiles;


use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, Vec2};
use fo_core::geom;

use fo_scene::{Layer, ObjectRef};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Mutex;

static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());
pub(super) static PRESELECTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(super) static SELECTED_ORIENTATION: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

pub(super) fn log(line: impl Into<String>) {
    LOG.lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(line.into());
}

/// Consigne un résultat d'essai.
pub(super) fn check(name: &str, ok: bool, detail: impl std::fmt::Display) {
    log(format!(
        "{} {name} — {detail}",
        if ok { "OK   " } else { "ÉCHEC" }
    ));
}

pub(crate) struct SelfTest {
    steps: VecDeque<Step>,
    out: PathBuf,
}

type StepFn = Box<dyn FnOnce(&mut MapperApp) -> Vec<Step>>;

pub(super) enum Step {
    Wait(usize),
    Event(Vec<Event>, Modifiers),
    Run(StepFn),
}

impl SelfTest {
    pub(crate) fn from_env() -> Option<Self> {
        let out = PathBuf::from(std::env::var_os("FO_SELFTEST")?);
        // L'essai enregistre des cartes, maps.txt, des motifs… dans le dossier du jeu : jamais sur une vraie installation.
        if std::env::var_os("FO_SELFTEST_WRITE_OK").is_none() {
            let _ = std::fs::write(&out, "Essai refusé : il écrit dans le dossier du jeu. Utilisez une copie jetable et définissez FO_SELFTEST_WRITE_OK=1.
");
            return None;
        }
        Some(Self {
            steps: VecDeque::from([Step::Wait(5), wait_ready()]),
            out,
        })
    }
}

pub(crate) fn drive(app: &mut MapperApp, ctx: &egui::Context, raw: &mut egui::RawInput) {
    let Some(mut st) = app.selftest.take() else {
        return;
    };
    ctx.request_repaint();
    match st.steps.pop_front() {
        Some(Step::Wait(n)) if n > 1 => st.steps.push_front(Step::Wait(n - 1)),
        Some(Step::Event(events, _mods)) => {
            raw.events.extend(events);
        }
        Some(Step::Run(f)) => {
            for s in f(app).into_iter().rev() {
                st.steps.push_front(s);
            }
        }
        _ => {}
    }
    if st.steps.is_empty() {
        let lines = LOG.lock().unwrap_or_else(|e| e.into_inner()).join("\n");
        let _ = std::fs::write(&st.out, format!("{lines}\n"));
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    } else {
        app.selftest = Some(st);
    }
}

// ------------------------------------------------------------------ briques

pub(super) fn mv(p: Pos2) -> Step {
    Step::Event(vec![Event::PointerMoved(p)], Modifiers::NONE)
}

pub(super) fn button(p: Pos2, pressed: bool) -> Step {
    Step::Event(
        vec![Event::PointerButton {
            pos: p,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }],
        Modifiers::NONE,
    )
}

pub(super) fn key(k: Key, ctrl: bool) -> Vec<Step> {
    let m = if ctrl {
        Modifiers {
            ctrl: true,
            command: true,
            ..Modifiers::NONE
        }
    } else {
        Modifiers::NONE
    };
    let ev = |pressed| Event::Key {
        key: k,
        physical_key: Some(k),
        pressed,
        repeat: false,
        modifiers: m,
    };
    // Les modificateurs doivent rester actifs jusqu'à la fin du traitement de l'image : on les relâche à l'image suivante.
    vec![
        Step::Event(vec![Event::ModifiersChanged(m), ev(true), ev(false)], m),
        Step::Event(
            vec![Event::ModifiersChanged(Modifiers::NONE)],
            Modifiers::NONE,
        ),
    ]
}

pub(super) fn run(f: impl FnOnce(&mut MapperApp) -> Vec<Step> + 'static) -> Step {
    Step::Run(Box::new(f))
}

pub(super) fn click(p: Pos2) -> Vec<Step> {
    vec![
        mv(p),
        Step::Wait(2),
        button(p, true),
        Step::Wait(2),
        button(p, false),
        Step::Wait(3),
    ]
}

pub(super) fn drag(from: Pos2, to: Pos2) -> Vec<Step> {
    let mut v = vec![mv(from), Step::Wait(2), button(from, true), Step::Wait(2)];
    for i in 1..=8 {
        v.push(mv(from + (to - from) * (i as f32 / 8.0)));
        v.push(Step::Wait(1));
    }
    v.push(Step::Wait(3));
    v.push(button(to, false));
    v.push(Step::Wait(4));
    v
}

pub(super) fn wait_ready() -> Step {
    // La mise en page se stabilise sur quelques images (largeur des panneaux, ajustement de la vue) : on attend que
    // la zone et la caméra ne bougent plus avant de calculer des positions d'écran.
    static LAST: Mutex<Option<(egui::Rect, egui::Pos2, f32, usize)>> = Mutex::new(None);
    run(|app| {
        let state = (app.canvas_rect, app.camera.center, app.camera.zoom);
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let stable = match *last {
            Some((r, c, z, n)) if (r, c, z) == state => n + 1,
            _ => 0,
        };
        *last = Some((state.0, state.1, state.2, stable));
        let ready = app.scene().is_some()
            && app.canvas_rect.width() > 100.0
            && app.edit.enabled
            && stable >= 10;
        drop(last);
        if ready && !PRESELECTED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            // Une sélection change la mise en page (panneau de droite) : on la fait d'abord, puis on attend que tout se stabilise.
            let first = app.scene().and_then(|sc| {
                sc.items
                    .iter()
                    .find(|i| i.layer == Layer::Scenery)
                    .and_then(|i| i.object)
            });
            app.selection.set_object(first);
            *LAST.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return vec![Step::Wait(10), wait_ready()];
        }
        if ready {
            scenario::setup(app)
        } else {
            vec![Step::Wait(2), wait_ready()]
        }
    })
}

pub(super) fn object(app: &MapperApp, r: ObjectRef) -> Option<&fo_core::MapObject> {
    app.current
        .as_ref()?
        .map
        .objects
        .get(r.elevation as usize)?
        .get(r.index as usize)
}

pub(super) fn world_to_screen(app: &MapperApp, x: f32, y: f32) -> Pos2 {
    app.camera.world_to_screen(app.canvas_rect, Pos2::new(x, y))
}


/// Attend que quelques miniatures soient prêtes (jusqu'à ~40 s), puis les vérifie et referme la fenêtre.
pub(super) fn thumbs_wait(attempt: usize) -> Vec<Step> {
    vec![
        Step::Wait(10),
        run(move |app| {
            let n = app.thumbnail_count();
            if n >= 3 || attempt >= 240 {
                check(
                    "les miniatures des cartes se génèrent en arrière-plan",
                    n >= 3,
                    format!("{n} prête(s)"),
                );
                if let Some(ctx) = app.ctx_handle.clone() {
                    app.toggle_thumbnails(&ctx);
                }
                Vec::new()
            } else {
                thumbs_wait(attempt + 1)
            }
        }),
    ]
}

/// Premier point de la vue dont l'hexagone et la case de sol existent, ainsi que celui de `p + delta`.
pub(super) fn find_point(app: &MapperApp, delta: Vec2) -> Option<Pos2> {
    let rect = app.canvas_rect;
    let map = &app.current.as_ref()?.map;
    let ok = |p: Pos2| {
        let w = app.camera.screen_to_world(rect, p);
        rect.shrink(20.0).contains(p)
            && geom::screen_to_hex(w.x as i32, w.y as i32).is_some()
            && geom::screen_to_square(w.x as i32, w.y as i32)
                .and_then(|s| map.tile(app.elevation, s as usize))
                .is_some_and(|t| t.floor != fo_core::map::EMPTY_TILE)
    };
    (0..16)
        .flat_map(|gy| (0..16).map(move |gx| (gx, gy)))
        .map(|(gx, gy)| {
            rect.min
                + Vec2::new(
                    rect.width() * (0.1 + 0.05 * gx as f32),
                    rect.height() * (0.1 + 0.05 * gy as f32),
                )
        })
        .find(|&p| ok(p) && ok(p + delta))
}
