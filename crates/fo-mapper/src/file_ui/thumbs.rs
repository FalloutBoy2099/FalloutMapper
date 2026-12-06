use crate::app::MapperApp;
use eframe::egui::{self, TextureHandle, TextureOptions, Vec2};
use fo_core::map::ELEVATION_COUNT;
use fo_core::read_map;
use fo_scene::{Layer, LayerSet, build_scene, render};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};

/// Largeur visée (pixels) d'une miniature.
const THUMB_WIDTH: i32 = 360;

type ThumbMessage = (String, u32, u32, Vec<u8>);

pub(crate) struct ThumbsState {
    pub open: bool,
    pub filter: String,
    textures: HashMap<String, TextureHandle>,
    rx: Option<Receiver<ThumbMessage>>,
    cancel: Arc<AtomicBool>,
    pending: usize,
}

impl Default for ThumbsState {
    fn default() -> Self {
        Self {
            open: false,
            filter: String::new(),
            textures: HashMap::new(),
            rx: None,
            cancel: Arc::new(AtomicBool::new(false)),
            pending: 0,
        }
    }
}

impl std::fmt::Debug for ThumbsState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThumbsState")
            .field("open", &self.open)
            .field("textures", &self.textures.len())
            .finish()
    }
}


impl MapperApp {
    // ---------------------------------------------------------------- miniatures

    pub(crate) fn toggle_thumbnails(&mut self, ctx: &egui::Context) {
        self.file.thumbs.open = !self.file.thumbs.open;
        if self.file.thumbs.open {
            self.start_thumbnails(ctx);
        } else {
            self.file.thumbs.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Lance (ou relance) la génération, en arrière-plan, des miniatures qui manquent.
    fn start_thumbnails(&mut self, ctx: &egui::Context) {
        let Some(g) = &self.game else { return };
        let todo: Vec<String> = g
            .maps
            .iter()
            .map(|m| m.file.clone())
            .filter(|f| !self.file.thumbs.textures.contains_key(f))
            .collect();
        if todo.is_empty()
            || (self.file.thumbs.rx.is_some()
                && self.file.thumbs.pending > 0
                && !self.file.thumbs.cancel.load(Ordering::Relaxed))
        {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.file.thumbs.rx = Some(rx);
        self.file.thumbs.cancel = cancel.clone();
        self.file.thumbs.pending = todo.len();
        let (data, art, ctx) = (g.data.clone(), g.art.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mut layers = LayerSet::all();
            layers.set(Layer::Exit, false);
            layers.set(Layer::Blocker, false);
            for file in todo {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                let image = data
                    .read_map_bytes(&file)
                    .ok()
                    .and_then(|b| read_map(&b, &*data).ok())
                    .and_then(|map| {
                        let e = (0..ELEVATION_COUNT).find(|&e| map.header.has_elevation(e))?;
                        let scene = build_scene(&map, e, &art);
                        let ds = (scene.bounds.2 / THUMB_WIDTH).max(2) as u32;
                        Some(render(&scene, layers, scene.bounds, ds, None))
                    });
                // Une carte illisible donne une miniature vide : elle ne sera pas réessayée à chaque ouverture.
                let (w, h, rgba) = image.map_or((1, 1, vec![40, 20, 20, 255]), |i| {
                    (i.width, i.height, i.data)
                });
                if tx.send((file, w, h, rgba)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
    }

    /// Nombre de miniatures déjà prêtes.
    #[cfg(feature = "dev-tools")]
    pub(crate) fn thumbnail_count(&self) -> usize {
        self.file.thumbs.textures.len()
    }

    pub(crate) fn thumbnails_window(&mut self, ctx: &egui::Context) {
        if !self.file.thumbs.open {
            return;
        }
        // Réception des miniatures prêtes.
        if let Some(rx) = &self.file.thumbs.rx {
            while let Ok((file, w, h, rgba)) = rx.try_recv() {
                let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                self.file.thumbs.textures.insert(
                    file.clone(),
                    ctx.load_texture(format!("thumb_{file}"), img, TextureOptions::LINEAR),
                );
                self.file.thumbs.pending = self.file.thumbs.pending.saturating_sub(1);
            }
        }
        let Some(maps) = self.game.as_ref().map(|g| g.maps.clone()) else {
            return;
        };
        let mut open = true;
        let mut load = None;
        egui::Window::new(crate::i18n::t("Cartes — miniatures"))
            .open(&mut open)
            .default_size([900.0, 640.0])
            .min_size([320.0, 240.0])
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.file.thumbs.filter)
                            .hint_text(crate::i18n::t("Filtrer…"))
                            .desired_width(220.0),
                    );
                    let done = self.file.thumbs.textures.len();
                    ui.label(format!(
                        "{done} / {} {}",
                        maps.len(),
                        crate::i18n::t("miniatures")
                    ));
                    if self.file.thumbs.pending > 0 {
                        ui.spinner();
                    }
                });
                ui.separator();
                let needle = self.file.thumbs.filter.to_lowercase();
                let list: Vec<_> = maps
                    .iter()
                    .filter(|m| {
                        needle.is_empty()
                            || m.file.contains(&needle)
                            || m.display
                                .as_deref()
                                .is_some_and(|d| d.to_lowercase().contains(&needle))
                    })
                    .collect();
                let size = Vec2::new(THUMB_WIDTH as f32 * 0.6, THUMB_WIDTH as f32 * 0.3);
                let cell = Vec2::new(size.x + 14.0, size.y + 44.0);
                let columns = ((ui.available_width() / cell.x).floor() as usize).max(1);
                let lines = list.len().div_ceil(columns);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show_rows(ui, cell.y, lines, |ui, range| {
                        for line in range {
                            ui.horizontal(|ui| {
                                for m in list.iter().skip(line * columns).take(columns) {
                                    ui.allocate_ui(Vec2::new(cell.x - 6.0, cell.y - 4.0), |ui| {
                                        ui.vertical(|ui| {
                                            match self.file.thumbs.textures.get(&m.file) {
                                                Some(t) => {
                                                    if ui
                                                        .add(egui::Button::image(
                                                            egui::Image::new((t.id(), size))
                                                                .fit_to_exact_size(size),
                                                        ))
                                                        .clicked()
                                                    {
                                                        load = Some(m.file.clone());
                                                    }
                                                }
                                                None => {
                                                    ui.allocate_ui(size, |ui| {
                                                        ui.centered_and_justified(|ui| ui.spinner())
                                                    });
                                                }
                                            }
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(&m.file).strong(),
                                                )
                                                .truncate(),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(
                                                        m.display.as_deref().unwrap_or(""),
                                                    )
                                                    .small(),
                                                )
                                                .truncate(),
                                            );
                                        });
                                    });
                                }
                            });
                        }
                    });
            });
        if !open {
            self.toggle_thumbnails(ctx);
        }
        if let Some(f) = load {
            self.request_load(&f, ctx);
        }
    }

}
