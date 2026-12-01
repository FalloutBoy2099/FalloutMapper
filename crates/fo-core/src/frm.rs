//! Images FRM de Fallout 1 & 2 : 8 bits indexés, jusqu'à 6 directions, gros-boutiste.

use crate::bytes::{PutBe, Reader};
use crate::error::{Error, Result};
use crate::formats::Palette;

const HEADER_SIZE: usize = 0x3E;
/// Dernier indice statique de `color.pal` : 0 est transparent, 229..=255 sont animés ou spéciaux.
const MAX_STATIC_PALETTE_INDEX: usize = 228;

#[derive(Debug, Clone)]
pub struct FrmFrame {
    pub width: u16,
    pub height: u16,
    /// Décalage de cette image par rapport à la précédente.
    pub dx: i16,
    pub dy: i16,
    /// Indices de palette, ligne par ligne. 0 = transparent.
    pub pixels: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct FrmDirection {
    pub shift_x: i16,
    pub shift_y: i16,
    pub frames: Vec<FrmFrame>,
}

#[derive(Debug, Clone)]
pub struct Frm {
    pub version: u32,
    pub fps: u16,
    pub action_frame: u16,
    pub directions: Vec<FrmDirection>,
}

impl Frm {
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < HEADER_SIZE {
            return Err(Error::format("FRM trop court"));
        }
        let mut r = Reader::new(data);
        let version = r.u32()?;
        let fps = r.u16()?;
        let action_frame = r.u16()?;
        let frames_per_dir = r.u16()? as usize;
        let mut shift_x = [0i16; 6];
        let mut shift_y = [0i16; 6];
        let mut offsets = [0u32; 6];
        for v in &mut shift_x {
            *v = r.i16()?;
        }
        for v in &mut shift_y {
            *v = r.i16()?;
        }
        for v in &mut offsets {
            *v = r.u32()?;
        }
        let _data_size = r.u32()?;
        if frames_per_dir == 0 {
            return Err(Error::format("FRM sans image"));
        }
        // Chaque image contient au moins un en-tête de 12 octets.
        if frames_per_dir.saturating_mul(12) > data.len() - HEADER_SIZE {
            return Err(Error::format("FRM : nombre d'images incohérent"));
        }
        // La direction 0 commence toujours à 0 ; les suivantes sont absentes si leur décalage vaut 0.
        let dir_count = (1..6).rev().find(|&d| offsets[d] != 0).map_or(1, |d| d + 1);

        let mut directions = Vec::with_capacity(dir_count);
        for d in 0..dir_count {
            let mut pos = HEADER_SIZE
                .checked_add(offsets[d] as usize)
                .ok_or_else(|| Error::format("FRM : décalage de direction invalide"))?;
            let mut frames = Vec::with_capacity(frames_per_dir);
            for _ in 0..frames_per_dir {
                let mut fr = Reader::at(data, pos);
                let width = fr.u16()?;
                let height = fr.u16()?;
                let size = fr.u32()? as usize;
                let dx = fr.i16()?;
                let dy = fr.i16()?;
                let n = (width as usize)
                    .checked_mul(height as usize)
                    .ok_or_else(|| Error::format("FRM : dimensions invalides"))?;
                let pixels = fr.bytes(n)?.to_vec();
                frames.push(FrmFrame {
                    width,
                    height,
                    dx,
                    dy,
                    pixels,
                });
                pos = pos
                    .checked_add(12)
                    .and_then(|p| p.checked_add(size.max(n)))
                    .ok_or_else(|| Error::format("FRM : taille d'image invalide"))?;
            }
            directions.push(FrmDirection {
                shift_x: shift_x[d],
                shift_y: shift_y[d],
                frames,
            });
        }
        Ok(Self {
            version,
            fps,
            action_frame,
            directions,
        })
    }

    pub fn frames_per_direction(&self) -> usize {
        self.directions.first().map_or(0, |d| d.frames.len())
    }

    /// Direction demandée, ou la 0 si le FRM n'en a qu'une (cas des décors et des tuiles).
    pub fn direction(&self, dir: usize) -> &FrmDirection {
        self.directions.get(dir).unwrap_or(&self.directions[0])
    }

    /// Position du coin haut-gauche d'une image par rapport à son point d'ancrage (bas, centre).
    pub fn frame_origin(&self, dir: usize, frame: usize) -> (i32, i32) {
        // Comme le Mapper original et Gecko : l'image est posée sur le centre de son hexagone, bas et milieu, puis
        // décalée du « shift » de sa direction (`GetDoffX/Y`). Les décalages propres aux images valent 0 pour l'art
        // fixe ; on les ajoute (cumulés) pour les animations.
        let d = self.direction(dir);
        let last = frame.min(d.frames.len().saturating_sub(1));
        let (mut cx, mut cy) = (d.shift_x as i32, d.shift_y as i32);
        for f in &d.frames[..=last] {
            cx += f.dx as i32;
            cy += f.dy as i32;
        }
        let f = &d.frames[last];
        (cx - f.width as i32 / 2, cy - f.height as i32)
    }

    /// Sérialise le FRM au format binaire Fallout 1 & 2 (gros-boutiste).
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.directions.is_empty() || self.directions.len() > 6 {
            return Err(Error::format("FRM : 1 à 6 directions attendues"));
        }
        let frames_per_dir = self.directions[0].frames.len();
        if frames_per_dir == 0 || frames_per_dir > u16::MAX as usize {
            return Err(Error::format("FRM : nombre d'images invalide"));
        }
        if self
            .directions
            .iter()
            .any(|d| d.frames.len() != frames_per_dir)
        {
            return Err(Error::format(
                "FRM : toutes les directions doivent avoir le même nombre d'images",
            ));
        }

        let mut body = Vec::new();
        let mut offsets = [0u32; 6];
        for (i, dir) in self.directions.iter().enumerate() {
            offsets[i] = body.len() as u32;
            for f in &dir.frames {
                let expected = f.width as usize * f.height as usize;
                if f.pixels.len() != expected {
                    return Err(Error::format("FRM : taille de pixels incohérente"));
                }
                body.put_u16(f.width);
                body.put_u16(f.height);
                body.put_u32(f.pixels.len() as u32);
                body.put_i16(f.dx);
                body.put_i16(f.dy);
                body.extend_from_slice(&f.pixels);
            }
        }

        let mut out = Vec::with_capacity(HEADER_SIZE + body.len());
        out.put_u32(self.version);
        out.put_u16(self.fps);
        out.put_u16(self.action_frame);
        out.put_u16(frames_per_dir as u16);
        for i in 0..6 {
            out.put_i16(self.directions.get(i).map_or(0, |d| d.shift_x));
        }
        for i in 0..6 {
            out.put_i16(self.directions.get(i).map_or(0, |d| d.shift_y));
        }
        for off in offsets {
            out.put_u32(off);
        }
        out.put_u32(body.len() as u32);
        out.extend_from_slice(&body);
        Ok(out)
    }

    /// Construit un FRM à une image depuis un tampon RGBA8 en quantifiant sur les indices statiques (`1..=228`)
    /// de `palette`. Les pixels avec `alpha < 128` deviennent transparents (indice 0). Avec `dither`, un tramage
    /// Floyd-Steinberg adoucit les dégradés.
    pub fn from_rgba(
        width: u16,
        height: u16,
        rgba: &[u8],
        palette: &Palette,
        shift_x: i16,
        shift_y: i16,
        dither: bool,
    ) -> Result<Self> {
        let (w, h) = (width as usize, height as usize);
        if w == 0 || h == 0 || rgba.len() != w * h * 4 {
            return Err(Error::format("image RGBA invalide pour la conversion FRM"));
        }
        let mut buf: Vec<[f32; 3]> = rgba
            .chunks_exact(4)
            .map(|px| [px[0] as f32, px[1] as f32, px[2] as f32])
            .collect();
        let opaque: Vec<bool> = rgba.chunks_exact(4).map(|px| px[3] >= 128).collect();
        let mut pixels = vec![0u8; w * h];

        for y in 0..h {
            for x in 0..w {
                let idx = y * w + x;
                if !opaque[idx] {
                    continue;
                }
                let [r, g, b] = buf[idx];
                let (rc, gc, bc) = (
                    r.clamp(0.0, 255.0) as i32,
                    g.clamp(0.0, 255.0) as i32,
                    b.clamp(0.0, 255.0) as i32,
                );
                let pal_i = nearest_static_color(palette, rc, gc, bc);
                pixels[idx] = pal_i;
                if dither {
                    let chosen = palette.colors[pal_i as usize];
                    let err = [
                        rc as f32 - chosen[0] as f32,
                        gc as f32 - chosen[1] as f32,
                        bc as f32 - chosen[2] as f32,
                    ];
                    let spread = |buf: &mut [[f32; 3]], nx: isize, ny: isize, factor: f32| {
                        if nx >= 0 && (nx as usize) < w && ny >= 0 && (ny as usize) < h {
                            let ni = ny as usize * w + nx as usize;
                            if opaque[ni] {
                                for c in 0..3 {
                                    buf[ni][c] += err[c] * factor;
                                }
                            }
                        }
                    };
                    let (xi, yi) = (x as isize, y as isize);
                    spread(&mut buf, xi + 1, yi, 7.0 / 16.0);
                    spread(&mut buf, xi - 1, yi + 1, 3.0 / 16.0);
                    spread(&mut buf, xi, yi + 1, 5.0 / 16.0);
                    spread(&mut buf, xi + 1, yi + 1, 1.0 / 16.0);
                }
            }
        }

        Ok(Self {
            version: 4,
            fps: 10,
            action_frame: 0,
            directions: vec![FrmDirection {
                shift_x,
                shift_y,
                frames: vec![FrmFrame {
                    width,
                    height,
                    dx: 0,
                    dy: 0,
                    pixels,
                }],
            }],
        })
    }

    /// Découpe et projette une image RGBA vue de dessus en une grille `cols × rows` de tuiles isométriques
    /// Fallout 2 (80×36 px en losange, pixels hors losange transparents, indices statiques `1..=228`).
    /// `angle_deg` applique une rotation autour du centre de l'image source avant projection.
    #[allow(clippy::too_many_arguments)]
    pub fn tiles_from_rgba(
        width: u16,
        height: u16,
        rgba: &[u8],
        palette: &Palette,
        cols: u16,
        rows: u16,
        angle_deg: f32,
        dither: bool,
    ) -> Result<Vec<(u16, u16, Self)>> {
        const TILE_W: usize = 80;
        const TILE_H: usize = 36;
        let (w, h) = (width as usize, height as usize);
        if w == 0 || h == 0 || rgba.len() != w * h * 4 {
            return Err(Error::format("image RGBA invalide pour la découpe en tuiles"));
        }
        if cols == 0 || rows == 0 {
            return Err(Error::format("la grille de tuiles doit avoir au moins 1×1"));
        }
        let rad = angle_deg.to_radians();
        let (cos_a, sin_a) = (rad.cos(), rad.sin());
        let mut out = Vec::with_capacity(cols as usize * rows as usize);
        let mut tile_rgba = vec![0u8; TILE_W * TILE_H * 4];

        for r in 0..rows {
            for c in 0..cols {
                tile_rgba.fill(0);
                for py in 0..TILE_H {
                    let dy = (py as f32 + 0.5 - 18.0) / 18.0;
                    for px in 0..TILE_W {
                        let dx = (px as f32 + 0.5 - 40.0) / 40.0;
                        if dx.abs() + dy.abs() > 1.0 {
                            continue;
                        }
                        let lu = 0.5 * (1.0 + dx + dy);
                        let lv = 0.5 * (1.0 - dx + dy);
                        let gu = (c as f32 + lu) / cols as f32 - 0.5;
                        let gv = (r as f32 + lv) / rows as f32 - 0.5;
                        let su = gu * cos_a - gv * sin_a + 0.5;
                        let sv = gu * sin_a + gv * cos_a + 0.5;
                        if !(0.0..=1.0).contains(&su) || !(0.0..=1.0).contains(&sv) {
                            continue;
                        }
                        let sample = sample_rgba_bilinear(w, h, rgba, su, sv);
                        let off = (py * TILE_W + px) * 4;
                        tile_rgba[off..off + 4].copy_from_slice(&sample);
                    }
                }
                let frm = Self::from_rgba(
                    TILE_W as u16,
                    TILE_H as u16,
                    &tile_rgba,
                    palette,
                    0,
                    0,
                    dither,
                )?;
                out.push((r, c, frm));
            }
        }
        Ok(out)
    }
}

fn sample_rgba_bilinear(w: usize, h: usize, rgba: &[u8], u: f32, v: f32) -> [u8; 4] {
    let fx = (u * (w.saturating_sub(1)) as f32).clamp(0.0, (w.saturating_sub(1)) as f32);
    let fy = (v * (h.saturating_sub(1)) as f32).clamp(0.0, (h.saturating_sub(1)) as f32);
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let at = |x: usize, y: usize| -> &[u8] {
        let i = (y * w + x) * 4;
        &rgba[i..i + 4]
    };
    let (p00, p10, p01, p11) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
    let mut res = [0u8; 4];
    for c in 0..4 {
        let top = p00[c] as f32 * (1.0 - tx) + p10[c] as f32 * tx;
        let bot = p01[c] as f32 * (1.0 - tx) + p11[c] as f32 * tx;
        res[c] = (top * (1.0 - ty) + bot * ty).round().clamp(0.0, 255.0) as u8;
    }
    res
}

fn nearest_static_color(palette: &Palette, r: i32, g: i32, b: i32) -> u8 {
    let mut best_idx = 1u8;
    let mut best_dist = i32::MAX;
    for i in 1..=MAX_STATIC_PALETTE_INDEX {
        let c = palette.colors[i];
        let dr = r - c[0] as i32;
        let dg = g - c[1] as i32;
        let db = b - c[2] as i32;
        let d = 2 * dr * dr + 4 * dg * dg + 3 * db * db;
        if d < best_dist {
            best_dist = d;
            best_idx = i as u8;
            if d == 0 {
                break;
            }
        }
    }
    best_idx
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(w: u16, h: u16) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend(4u32.to_be_bytes());
        v.extend(10u16.to_be_bytes());
        v.extend(0u16.to_be_bytes());
        v.extend(1u16.to_be_bytes());
        v.extend([0u8; 24]); // décalages x/y
        v.extend([0u8; 24]); // décalages de données
        v.extend((12 + w as u32 * h as u32).to_be_bytes());
        v.extend(w.to_be_bytes());
        v.extend(h.to_be_bytes());
        v.extend((w as u32 * h as u32).to_be_bytes());
        v.extend([0u8; 4]);
        v.extend(vec![7u8; w as usize * h as usize]);
        v
    }

    #[test]
    fn parses_single_frame() {
        let f = Frm::parse(&build(4, 2)).unwrap();
        assert_eq!(f.directions.len(), 1);
        assert_eq!(f.frames_per_direction(), 1);
        assert_eq!(f.directions[0].frames[0].pixels.len(), 8);
        assert_eq!(f.frame_origin(0, 0), (-2, -2));
    }

    #[test]
    fn truncated_is_error() {
        let mut d = build(4, 2);
        d.truncate(d.len() - 3);
        assert!(Frm::parse(&d).is_err());
    }

    #[test]
    fn rejects_absurd_frame_count_and_offset() {
        let mut d = build(1, 1);
        // frames_per_dir = 65535 sur un fichier de quelques dizaines d'octets
        d[8..10].copy_from_slice(&u16::MAX.to_be_bytes());
        assert!(Frm::parse(&d).is_err());

        let mut d2 = build(1, 1);
        // offset de direction 1 énorme
        d2[38..42].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(Frm::parse(&d2).is_err());
    }

    #[test]
    fn from_rgba_and_to_bytes_round_trip_with_transparency() {
        let pal = Palette::grayscale();
        // 2×2 : transparent, gris 100, gris 200, blanc (ramené dans 1..=228)
        let rgba = [
            0, 0, 0, 0, // transparent
            100, 100, 100, 255, // indice 100
            200, 200, 200, 255, // indice 200
            255, 255, 255, 255, // indice 228 (jamais >= 229)
        ];
        let frm = Frm::from_rgba(2, 2, &rgba, &pal, 3, -4, false).unwrap();
        let bytes = frm.to_bytes().unwrap();
        let back = Frm::parse(&bytes).unwrap();
        assert_eq!(back.directions.len(), 1);
        assert_eq!(back.directions[0].shift_x, 3);
        assert_eq!(back.directions[0].shift_y, -4);
        let px = &back.directions[0].frames[0].pixels;
        assert_eq!(px, &[0, 100, 200, 228]);
    }

    #[test]
    fn tiles_from_rgba_builds_isometric_diamond_tiles() {
        let pal = Palette::grayscale();
        // Image 16×16 grise uniforme opaque
        let mut rgba = Vec::with_capacity(16 * 16 * 4);
        for _ in 0..(16 * 16) {
            rgba.extend_from_slice(&[140, 140, 140, 255]);
        }
        let tiles = Frm::tiles_from_rgba(16, 16, &rgba, &pal, 2, 2, 0.0, false).unwrap();
        assert_eq!(tiles.len(), 4);
        for (_, _, frm) in &tiles {
            let f = &frm.directions[0].frames[0];
            assert_eq!((f.width, f.height), (80, 36));
            // Les 4 coins du rectangle 80×36 sont hors du losange → transparents (0)
            assert_eq!(f.pixels[0], 0);
            assert_eq!(f.pixels[79], 0);
            assert_eq!(f.pixels[35 * 80], 0);
            assert_eq!(f.pixels[35 * 80 + 79], 0);
            // Le centre (40, 18) est dans le losange → quantifié (~140)
            assert_eq!(f.pixels[18 * 80 + 40], 140);
            // Relecture binaire valide
            let bytes = frm.to_bytes().unwrap();
            assert!(Frm::parse(&bytes).is_ok());
        }
    }
}
