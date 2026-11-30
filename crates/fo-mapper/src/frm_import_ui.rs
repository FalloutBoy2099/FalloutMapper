//! Convertisseur natif PNG → FRM (quantifié sur `color.pal` avec aperçu en direct).

use crate::app::MapperApp;
use crate::i18n::t;
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions, Vec2};
use fo_core::formats::Palette;
use fo_core::frm::Frm;
use std::path::Path;

pub(crate) struct FrmImportState {
    pub open: bool,
    pub input: String,
    pub output: String,
    pub shift_x: i32,
    pub shift_y: i32,
    pub dither: bool,
    pub preview: Option<TextureHandle>,
    pub preview_dims: (u16, u16),
    pub message: Option<String>,
}

impl Default for FrmImportState {
    fn default() -> Self {
        Self {
            open: false,
            input: String::new(),
            output: String::new(),
            shift_x: 0,
            shift_y: 0,
            dither: true,
            preview: None,
            preview_dims: (0, 0),
            message: None,
        }
    }
}

fn load_png_rgba(path: &Path) -> Result<(u16, u16, Vec<u8>), String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let buf_size = reader
        .output_buffer_size()
        .ok_or_else(|| "taille de tampon PNG inconnue".to_string())?;
    let mut buf = vec![0u8; buf_size];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let raw = &buf[..info.buffer_size()];
    let w = u16::try_from(info.width).map_err(|_| "largeur PNG > 65535".to_string())?;
    let h = u16::try_from(info.height).map_err(|_| "hauteur PNG > 65535".to_string())?;
    let rgba = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => raw
            .chunks_exact(3)
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => raw
            .chunks_exact(2)
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        png::ColorType::Grayscale => raw.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        other => return Err(format!("format PNG non pris en charge : {other:?}")),
    };
    Ok((w, h, rgba))
}

fn frm_to_rgba(frm: &Frm, palette: &Palette) -> Vec<u8> {
    let f = &frm.directions[0].frames[0];
    let mut out = Vec::with_capacity(f.pixels.len() * 4);
    for &idx in &f.pixels {
        out.extend_from_slice(&palette.colors[idx as usize]);
    }
    out
}

impl MapperApp {
    fn current_palette(&self) -> Palette {
        self.game
            .as_ref()
            .and_then(|g| g.data.read("color.pal").ok())
            .and_then(|b| Palette::parse(&b).ok())
            .unwrap_or_else(Palette::grayscale)
    }

    fn build_frm_from_state(&self) -> Result<(Frm, Palette), String> {
        let path = Path::new(self.frm_import.input.trim());
        let (w, h, rgba) = load_png_rgba(path)?;
        let palette = self.current_palette();
        let frm = Frm::from_rgba(
            w,
            h,
            &rgba,
            &palette,
            self.frm_import.shift_x.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
            self.frm_import.shift_y.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
            self.frm_import.dither,
        )
        .map_err(|e| e.to_string())?;
        Ok((frm, palette))
    }

    pub(crate) fn frm_import_window(&mut self, ctx: &egui::Context) {
        if !self.frm_import.open {
            return;
        }
        let mut open = self.frm_import.open;
        let mut do_preview = false;
        let mut do_save = false;
        egui::Window::new(t("Image → FRM…"))
            .open(&mut open)
            .resizable(true)
            .default_width(440.0)
            .show(ctx, |ui| {
                egui::Grid::new("frm_import_grid")
                    .num_columns(2)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("PNG :");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.frm_import.input)
                                .desired_width(320.0),
                        );
                        ui.end_row();
                        ui.label("FRM :");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.frm_import.output)
                                .desired_width(320.0),
                        );
                        ui.end_row();
                        ui.label("Décalage X / Y :");
                        ui.horizontal(|ui| {
                            ui.add(
                                crate::stepper::Stepper::new(&mut self.frm_import.shift_x)
                                    .range(-512..=512),
                            );
                            ui.add(
                                crate::stepper::Stepper::new(&mut self.frm_import.shift_y)
                                    .range(-512..=512),
                            );
                        });
                        ui.end_row();
                    });
                ui.checkbox(&mut self.frm_import.dither, "Tramage Floyd-Steinberg");
                ui.horizontal(|ui| {
                    if ui.button("Aperçu").clicked() {
                        do_preview = true;
                    }
                    if ui
                        .add_enabled(
                            !self.frm_import.input.trim().is_empty()
                                && !self.frm_import.output.trim().is_empty(),
                            egui::Button::new("Convertir et enregistrer"),
                        )
                        .clicked()
                    {
                        do_save = true;
                    }
                });
                if let Some(tex) = &self.frm_import.preview {
                    ui.separator();
                    let (w, h) = self.frm_import.preview_dims;
                    let scale = (260.0 / f32::from(w.max(1)))
                        .min(200.0 / f32::from(h.max(1)))
                        .min(2.0);
                    ui.image((tex.id(), Vec2::new(f32::from(w) * scale, f32::from(h) * scale)));
                }
                if let Some(msg) = &self.frm_import.message {
                    ui.separator();
                    ui.label(msg);
                }
            });
        self.frm_import.open = open;

        if do_preview || do_save {
            match self.build_frm_from_state() {
                Ok((frm, palette)) => {
                    let f = &frm.directions[0].frames[0];
                    let rgba = frm_to_rgba(&frm, &palette);
                    let img = ColorImage::from_rgba_unmultiplied(
                        [f.width as usize, f.height as usize],
                        &rgba,
                    );
                    self.frm_import.preview = Some(ctx.load_texture(
                        "frm_import_preview",
                        img,
                        TextureOptions::NEAREST,
                    ));
                    self.frm_import.preview_dims = (f.width, f.height);
                    if do_save {
                        let out_path = Path::new(self.frm_import.output.trim());
                        match frm.to_bytes().map_err(|e| e.to_string()).and_then(|bytes| {
                            Frm::parse(&bytes).map_err(|e| e.to_string())?;
                            if let Some(parent) = out_path.parent()
                                && !parent.as_os_str().is_empty()
                            {
                                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                            }
                            std::fs::write(out_path, &bytes).map_err(|e| e.to_string())?;
                            Ok(bytes.len())
                        }) {
                            Ok(len) => {
                                let msg = format!(
                                    "FRM enregistré ({}×{}, {len} octets) : {}",
                                    f.width,
                                    f.height,
                                    out_path.display()
                                );
                                self.frm_import.message = Some(msg.clone());
                                self.status = msg;
                            }
                            Err(e) => self.frm_import.message = Some(format!("Erreur : {e}")),
                        }
                    } else {
                        self.frm_import.message = Some(format!(
                            "Aperçu quantifié sur color.pal ({}×{})",
                            f.width, f.height
                        ));
                    }
                }
                Err(e) => {
                    self.frm_import.message = Some(format!("Erreur : {e}"));
                }
            }
        }
    }
}
