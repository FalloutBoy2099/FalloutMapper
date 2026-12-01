//! Convertisseur natif PNG → FRM (sprite unique ou tuiles isométriques 80×36, quantifié sur `color.pal` avec aperçu en direct).

use crate::app::MapperApp;
use crate::i18n::t;
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions, Vec2};
use fo_core::formats::Palette;
use fo_core::frm::Frm;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrmImportMode {
    Sprite,
    Tiles,
}

pub(crate) struct FrmImportState {
    pub open: bool,
    pub mode: FrmImportMode,
    pub input: String,
    pub output: String,
    pub shift_x: i32,
    pub shift_y: i32,
    pub cols: i32,
    pub rows: i32,
    pub angle_deg: i32,
    pub prefix: String,
    pub dither: bool,
    pub preview: Option<TextureHandle>,
    pub preview_dims: (u16, u16),
    pub message: Option<String>,
}

impl Default for FrmImportState {
    fn default() -> Self {
        Self {
            open: false,
            mode: FrmImportMode::Sprite,
            input: String::new(),
            output: String::new(),
            shift_x: 0,
            shift_y: 0,
            cols: 2,
            rows: 2,
            angle_deg: 0,
            prefix: "tile".into(),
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

/// Assemble les tuiles 80×36 générées en mosaïque isométrique pour l'aperçu dans l'interface.
fn compose_tiles_preview(
    tiles: &[(u16, u16, Frm)],
    cols: u16,
    rows: u16,
    palette: &Palette,
) -> (u16, u16, Vec<u8>) {
    let w = (cols as usize + rows as usize) * 40;
    let h = (cols as usize + rows as usize) * 18;
    let mut buf = vec![0u8; w * h * 4];
    for (r, c, frm) in tiles {
        let f = &frm.directions[0].frames[0];
        let ox = (*c as isize - *r as isize + (rows as isize - 1)) * 40;
        let oy = (*c as isize + *r as isize) * 18;
        for py in 0..f.height as usize {
            for px in 0..f.width as usize {
                let idx = f.pixels[py * f.width as usize + px];
                if idx == 0 {
                    continue;
                }
                let dx = ox + px as isize;
                let dy = oy + py as isize;
                if dx >= 0 && (dx as usize) < w && dy >= 0 && (dy as usize) < h {
                    let off = (dy as usize * w + dx as usize) * 4;
                    buf[off..off + 4].copy_from_slice(&palette.colors[idx as usize]);
                }
            }
        }
    }
    (w as u16, h as u16, buf)
}

struct TileBatch {
    tiles: Vec<(u16, u16, Frm)>,
    cols: u16,
    rows: u16,
    palette: Palette,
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
            self.frm_import
                .shift_x
                .clamp(i16::MIN as i32, i16::MAX as i32) as i16,
            self.frm_import
                .shift_y
                .clamp(i16::MIN as i32, i16::MAX as i32) as i16,
            self.frm_import.dither,
        )
        .map_err(|e| e.to_string())?;
        Ok((frm, palette))
    }

    fn build_tiles_from_state(&self) -> Result<TileBatch, String> {
        let path = Path::new(self.frm_import.input.trim());
        let (w, h, rgba) = load_png_rgba(path)?;
        let palette = self.current_palette();
        let cols = self.frm_import.cols.clamp(1, 16) as u16;
        let rows = self.frm_import.rows.clamp(1, 16) as u16;
        let tiles = Frm::tiles_from_rgba(
            w,
            h,
            &rgba,
            &palette,
            cols,
            rows,
            self.frm_import.angle_deg as f32,
            self.frm_import.dither,
        )
        .map_err(|e| e.to_string())?;
        Ok(TileBatch {
            tiles,
            cols,
            rows,
            palette,
        })
    }

    pub(crate) fn frm_import_window(&mut self, ctx: &egui::Context) {
        if !self.frm_import.open {
            return;
        }
        let mut open = self.frm_import.open;
        let mut do_preview = false;
        let mut do_save = false;
        let mut do_deploy = false;
        egui::Window::new(t("Image → FRM…"))
            .open(&mut open)
            .resizable(true)
            .default_width(460.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut self.frm_import.mode,
                        FrmImportMode::Sprite,
                        "Sprite unique (.frm)",
                    );
                    ui.selectable_value(
                        &mut self.frm_import.mode,
                        FrmImportMode::Tiles,
                        "Tuiles isométriques (80×36)",
                    );
                });
                ui.separator();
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
                        match self.frm_import.mode {
                            FrmImportMode::Sprite => {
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
                            }
                            FrmImportMode::Tiles => {
                                ui.label("Dossier :");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.frm_import.output)
                                        .desired_width(320.0),
                                );
                                ui.end_row();
                                ui.label("Grille (col × lig) :");
                                ui.horizontal(|ui| {
                                    ui.add(
                                        crate::stepper::Stepper::new(&mut self.frm_import.cols)
                                            .range(1..=16),
                                    );
                                    ui.label("×");
                                    ui.add(
                                        crate::stepper::Stepper::new(&mut self.frm_import.rows)
                                            .range(1..=16),
                                    );
                                });
                                ui.end_row();
                                ui.label("Rotation (°) :");
                                ui.add(
                                    crate::stepper::Stepper::new(&mut self.frm_import.angle_deg)
                                        .range(-180..=180),
                                );
                                ui.end_row();
                                ui.label("Préfixe :");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.frm_import.prefix)
                                        .desired_width(140.0),
                                );
                                ui.end_row();
                            }
                        }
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
                    if self.frm_import.mode == FrmImportMode::Tiles
                        && ui
                            .add_enabled(
                                self.game.is_some() && !self.frm_import.input.trim().is_empty(),
                                egui::Button::new("Déployer dans le mod + tampon"),
                            )
                            .on_hover_text(
                                "Écrit les .frm dans data/art/tiles/, met à jour tiles.lst (avec .bak) et crée un tampon prêt à poser",
                            )
                            .clicked()
                    {
                        do_deploy = true;
                    }
                });
                if let Some(tex) = &self.frm_import.preview {
                    ui.separator();
                    let (w, h) = self.frm_import.preview_dims;
                    let scale = (320.0 / f32::from(w.max(1)))
                        .min(220.0 / f32::from(h.max(1)))
                        .min(2.0);
                    ui.image((
                        tex.id(),
                        Vec2::new(f32::from(w) * scale, f32::from(h) * scale),
                    ));
                }
                if let Some(msg) = &self.frm_import.message {
                    ui.separator();
                    ui.label(msg);
                }
            });
        self.frm_import.open = open;

        if do_preview || do_save || do_deploy {
            match self.frm_import.mode {
                FrmImportMode::Sprite => match self.build_frm_from_state() {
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
                },
                FrmImportMode::Tiles => match self.build_tiles_from_state() {
                    Ok(TileBatch {
                        tiles,
                        cols,
                        rows,
                        palette,
                    }) => {
                        let (pw, ph, rgba) = compose_tiles_preview(&tiles, cols, rows, &palette);
                        let img = ColorImage::from_rgba_unmultiplied(
                            [pw as usize, ph as usize],
                            &rgba,
                        );
                        self.frm_import.preview = Some(ctx.load_texture(
                            "frm_import_preview",
                            img,
                            TextureOptions::NEAREST,
                        ));
                        self.frm_import.preview_dims = (pw, ph);
                        if do_deploy {
                            match self.deploy_tiles_to_mod(&tiles) {
                                Ok(msg) => {
                                    self.frm_import.message = Some(msg.clone());
                                    self.status = msg;
                                }
                                Err(e) => self.frm_import.message = Some(format!("Erreur : {e}")),
                            }
                        } else if do_save {
                            let out_dir = Path::new(self.frm_import.output.trim());
                            let prefix = Self::sanitize_tile_prefix(&self.frm_import.prefix);
                            let res: Result<usize, String> = (|| {
                                std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
                                for (r, c, frm) in &tiles {
                                    let bytes = frm.to_bytes().map_err(|e| e.to_string())?;
                                    Frm::parse(&bytes).map_err(|e| e.to_string())?;
                                    let p = out_dir.join(format!("{prefix}_r{r:02}_c{c:02}.frm"));
                                    std::fs::write(&p, &bytes).map_err(|e| e.to_string())?;
                                }
                                Ok(tiles.len())
                            })();
                            match res {
                                Ok(n) => {
                                    let msg = format!(
                                        "{n} tuile(s) 80×36 enregistrée(s) dans {}",
                                        out_dir.display()
                                    );
                                    self.frm_import.message = Some(msg.clone());
                                    self.status = msg;
                                }
                                Err(e) => self.frm_import.message = Some(format!("Erreur : {e}")),
                            }
                        } else {
                            self.frm_import.message = Some(format!(
                                "Aperçu : {} tuile(s) 80×36 ({cols}×{rows})",
                                tiles.len()
                            ));
                        }
                    }
                    Err(e) => {
                        self.frm_import.message = Some(format!("Erreur : {e}"));
                    }
                },
            }
        }
    }

    fn sanitize_tile_prefix(raw: &str) -> String {
    let clean: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if clean.is_empty() {
        "tile".to_string()
    } else {
        clean
    }
}

/// Déploie les tuiles 80×36 dans `<master_patches>/art/tiles/`, met à jour `tiles.lst` (avec `.bak`)
    /// et crée un tampon prêt à poser dans la bibliothèque de motifs.
    fn deploy_tiles_to_mod(&mut self, tiles: &[(u16, u16, Frm)]) -> Result<String, String> {
        let g = self
            .game
            .as_ref()
            .ok_or_else(|| "aucun dossier de jeu ouvert".to_string())?;
        let prefix = Self::sanitize_tile_prefix(&self.frm_import.prefix);
        let tiles_dir = g
            .data
            .root
            .join(&g.data.config.master_patches)
            .join("art/tiles");
        std::fs::create_dir_all(&tiles_dir).map_err(|e| e.to_string())?;

        // Lire la liste actuelle des tuiles (depuis VFS ou disque) pour préserver tous les indices existants.
        let mut list: Vec<String> = g.data.list("art/tiles/tiles.lst").to_vec();
        let mut placed: Vec<fo_core::pattern::PatternTile> = Vec::with_capacity(tiles.len());

        for (r, c, frm) in tiles {
            let bytes = frm.to_bytes().map_err(|e| e.to_string())?;
            Frm::parse(&bytes).map_err(|e| e.to_string())?;
            let filename = format!("{prefix}_r{r:02}_c{c:02}.frm");
            std::fs::write(tiles_dir.join(&filename), &bytes).map_err(|e| e.to_string())?;
            let tile_id = if let Some(idx) = list
                .iter()
                .position(|n| n.eq_ignore_ascii_case(&filename))
            {
                idx
            } else {
                list.push(filename);
                list.len() - 1
            };
            let tile_id = u16::try_from(tile_id)
                .map_err(|_| "trop de tuiles dans tiles.lst (> 65535)".to_string())?;
            placed.push(fo_core::pattern::PatternTile {
                dx_tile: i32::from(*c),
                dy_tile: i32::from(*r),
                tile_id,
            });
        }

        // Sauvegarder tiles.lst avec copie .bak si déjà présent dans master_patches.
        let lst_path = tiles_dir.join("tiles.lst");
        if lst_path.is_file() {
            let _ = std::fs::copy(&lst_path, tiles_dir.join("tiles.lst.bak"));
        }
        let mut lst_text = list.join("\r\n");
        lst_text.push_str("\r\n");
        std::fs::write(&lst_path, lst_text.as_bytes()).map_err(|e| e.to_string())?;
        g.data.forget_lists();
        self.edit.tile_names = None;

        // Créer le tampon JSON dans le dossier des motifs du mod.
        let pat = fo_core::pattern::Pattern {
            name: prefix,
            version: fo_core::pattern::PATTERN_VERSION,
            variants: vec![fo_core::pattern::PatternVariant {
                label: "défaut".to_string(),
                anchor_hex: 0,
                objects: Vec::new(),
                floor: placed,
                roof: Vec::new(),
            }],
            tags: vec!["tuiles".to_string()],
        };
        let stamp_msg = if let Some(dir) = self.stamps_dir() {
            let p = fo_core::pattern::save_pattern(&dir, &pat).map_err(|e| e.to_string())?;
            self.edit.stamp.loaded = false;
            format!(" + tampon {}", p.display())
        } else {
            String::new()
        };

        Ok(format!(
            "{} tuile(s) déployée(s) dans {} (tiles.lst mis à jour){stamp_msg}",
            tiles.len(),
            tiles_dir.display()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_tile_prefix_blocks_path_traversal_and_empty() {
        assert_eq!(MapperApp::sanitize_tile_prefix("../../evil/a"), "evila");
        assert_eq!(MapperApp::sanitize_tile_prefix("   "), "tile");
        assert_eq!(MapperApp::sanitize_tile_prefix("road_01-a"), "road_01-a");
    }

    #[test]
    fn compose_tiles_preview_produces_isometric_mosaic_bounds() {
        let pal = Palette::grayscale();
        let rgba = vec![150u8; 8 * 8 * 4];
        let tiles = Frm::tiles_from_rgba(8, 8, &rgba, &pal, 2, 3, 0.0, false).unwrap();
        let (w, h, buf) = compose_tiles_preview(&tiles, 2, 3, &pal);
        assert_eq!(w, (2 + 3) * 40);
        assert_eq!(h, (2 + 3) * 18);
        assert_eq!(buf.len(), w as usize * h as usize * 4);
        assert!(buf.chunks_exact(4).any(|px| px[3] == 255));
    }
}
