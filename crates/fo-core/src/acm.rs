//! Décodeur audio Interplay `.acm` (musiques d'ambiance et bruitages Fallout 1/2) en Rust pur et sûr.
//!
//! Format : en-tête 14 octets (signature `97 28 03 01`, nombre d'échantillons, canaux, fréquence, niveaux/sous-blocs),
//! suivi de blocs de sous-bandes encodés par tables d'amplitudes et transformée inverse (`juggle`), produisant du PCM 16 bits
//! exportable directement en `.wav`.

use crate::error::{Error, Result};

/// Signature des fichiers Interplay ACM (`0x01032897` en petit-boutiste).
pub const ACM_SIGNATURE: [u8; 4] = [0x97, 0x28, 0x03, 0x01];
/// Plafond de sécurité sur le nombre d'échantillons décodés (~128 Mo PCM, ~24 min stéréo à 22 kHz).
pub const MAX_DECODED_SAMPLES: usize = 64 * 1024 * 1024;

const MAP_1BIT: [i32; 2] = [-1, 1];
const MAP_2BIT_NEAR: [i32; 4] = [-2, -1, 1, 2];
const MAP_2BIT_FAR: [i32; 4] = [-3, -2, 2, 3];
const MAP_3BIT: [i32; 8] = [-4, -3, -2, -1, 1, 2, 3, 4];

/// Métadonnées de l'en-tête d'un fichier `.acm`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AcmInfo {
    pub total_samples: u32,
    pub channels: u16,
    pub sample_rate: u16,
    pub levels: u8,
    pub subblocks: u16,
}

impl AcmInfo {
    /// Lit l'en-tête de 14 octets d'un fichier `.acm`.
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < 14 {
            return Err(Error::format("fichier ACM tronqué (< 14 octets)"));
        }
        if data[0..4] != ACM_SIGNATURE {
            return Err(Error::format("signature ACM invalide"));
        }
        let total_samples = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
        let channels = u16::from_le_bytes([data[8], data[9]]);
        let sample_rate = u16::from_le_bytes([data[10], data[11]]);
        let attrs = u16::from_le_bytes([data[12], data[13]]);
        let levels = (attrs & 0x0F) as u8;
        let subblocks = attrs >> 4;
        if channels == 0 || channels > 2 {
            return Err(Error::format("nombre de canaux ACM invalide"));
        }
        if sample_rate == 0 || subblocks == 0 {
            return Err(Error::format("paramètres ACM invalides (fréquence ou sous-blocs nuls)"));
        }
        if total_samples as usize > MAX_DECODED_SAMPLES {
            return Err(Error::format("flux ACM trop volumineux (> 64M échantillons)"));
        }
        let cols = 1usize << levels;
        let block_len = cols.saturating_mul(subblocks as usize);
        if block_len == 0 || block_len > 1024 * 1024 {
            return Err(Error::format("taille de bloc ACM hors limites"));
        }
        Ok(Self {
            total_samples,
            channels,
            sample_rate,
            levels,
            subblocks,
        })
    }

    /// Durée estimée en secondes.
    pub fn duration_secs(&self) -> f64 {
        let denom = f64::from(self.sample_rate) * f64::from(self.channels);
        if denom <= 0.0 {
            0.0
        } else {
            f64::from(self.total_samples) / denom
        }
    }
}

/// Flux audio `.acm` décodé en échantillons PCM 16 bits signés entrelacés.
#[derive(Debug, Clone)]
pub struct AcmAudio {
    pub info: AcmInfo,
    pub samples: Vec<i16>,
}

impl AcmAudio {
    /// Décode intégralement un tampon `.acm` en PCM 16 bits.
    pub fn decode(data: &[u8]) -> Result<Self> {
        let info = AcmInfo::parse(data)?;
        let mut dec = Decoder::new(info, &data[14..]);
        let samples = dec.decode_all()?;
        Ok(Self { info, samples })
    }

    /// Encode les échantillons décodés en fichier RIFF/WAVE PCM 16 bits standard (volume 100 %).
    pub fn to_wav_bytes(&self) -> Vec<u8> {
        self.to_wav_bytes_scaled(1.0)
    }

    /// Encode les échantillons décodés en WAV PCM 16 bits en appliquant un facteur de volume (`0.0..=1.0`).
    pub fn to_wav_bytes_scaled(&self, volume: f32) -> Vec<u8> {
        let gain = volume.clamp(0.0, 1.0);
        let data_bytes = (self.samples.len() * 2) as u32;
        let byte_rate = u32::from(self.info.sample_rate) * u32::from(self.info.channels) * 2;
        let block_align = self.info.channels * 2;
        let mut out = Vec::with_capacity(44 + data_bytes as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&36u32.saturating_add(data_bytes).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&self.info.channels.to_le_bytes());
        out.extend_from_slice(&u32::from(self.info.sample_rate).to_le_bytes());
        out.extend_from_slice(&byte_rate.to_le_bytes());
        out.extend_from_slice(&block_align.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_bytes.to_le_bytes());
        for &s in &self.samples {
            let scaled = (f32::from(s) * gain)
                .round()
                .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
            out.extend_from_slice(&scaled.to_le_bytes());
        }
        out
    }
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u64,
    bits: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            buf: 0,
            bits: 0,
        }
    }

    fn bits_left(&self) -> usize {
        (self.data.len() - self.pos) * 8 + self.bits as usize
    }

    fn ensure(&mut self, n: u32) -> Result<()> {
        while self.bits < n {
            if self.pos >= self.data.len() {
                return Err(Error::format("fin inattendue du flux binaire ACM"));
            }
            self.buf |= u64::from(self.data[self.pos]) << self.bits;
            self.pos += 1;
            self.bits += 8;
        }
        Ok(())
    }

    fn get_bits(&mut self, n: u32) -> Result<u32> {
        if n == 0 {
            return Ok(0);
        }
        self.ensure(n)?;
        let val = (self.buf & ((1u64 << n) - 1)) as u32;
        self.buf >>= n;
        self.bits -= n;
        Ok(val)
    }

    fn get_bit(&mut self) -> Result<u32> {
        self.get_bits(1)
    }
}

struct Tables {
    mul_3x3: [u16; 27],
    mul_3x5: [u16; 125],
    mul_2x11: [u16; 121],
}

impl Tables {
    fn new() -> Self {
        let mut mul_3x3 = [0u16; 27];
        for x3 in 0..3u16 {
            for x2 in 0..3u16 {
                for x1 in 0..3u16 {
                    mul_3x3[(x1 + x2 * 3 + x3 * 9) as usize] = x1 + (x2 << 4) + (x3 << 8);
                }
            }
        }
        let mut mul_3x5 = [0u16; 125];
        for x3 in 0..5u16 {
            for x2 in 0..5u16 {
                for x1 in 0..5u16 {
                    mul_3x5[(x1 + x2 * 5 + x3 * 25) as usize] = x1 + (x2 << 4) + (x3 << 8);
                }
            }
        }
        let mut mul_2x11 = [0u16; 121];
        for x2 in 0..11u16 {
            for x1 in 0..11u16 {
                mul_2x11[(x1 + x2 * 11) as usize] = x1 + (x2 << 4);
            }
        }
        Self {
            mul_3x3,
            mul_3x5,
            mul_2x11,
        }
    }
}

struct Decoder<'a> {
    info: AcmInfo,
    br: BitReader<'a>,
    tables: Tables,
    level: usize,
    rows: usize,
    cols: usize,
    block: Vec<i32>,
    wrapbuf: Vec<i32>,
    ampbuf: Vec<i32>,
}

const MID_OFFSET: usize = 0x8000;

impl<'a> Decoder<'a> {
    fn new(info: AcmInfo, payload: &'a [u8]) -> Self {
        let level = info.levels as usize;
        let rows = info.subblocks as usize;
        let cols = 1usize << level;
        let wrapbuf_len = (2 * cols).saturating_sub(2);
        Self {
            info,
            br: BitReader::new(payload),
            tables: Tables::new(),
            level,
            rows,
            cols,
            block: vec![0i32; rows * cols],
            wrapbuf: vec![0i32; wrapbuf_len],
            ampbuf: vec![0i32; 0x10000],
        }
    }

    #[inline]
    fn set_pos(&mut self, r: usize, c: usize, idx: i32) {
        let pos = (r << self.level) + c;
        let amp_i = (MID_OFFSET as isize + idx as isize) as usize;
        self.block[pos] = self.ampbuf[amp_i];
    }

    fn decode_all(&mut self) -> Result<Vec<i16>> {
        let target = self.info.total_samples as usize;
        let mut out = Vec::with_capacity(target.min(4 * 1024 * 1024));
        let mut remaining = target;
        while remaining > 0 {
            if self.br.bits_left() < 20 {
                break;
            }
            self.decode_block()?;
            let take = remaining.min(self.block.len());
            for &v in &self.block[..take] {
                let s = (v >> self.level).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
                out.push(s);
            }
            remaining -= take;
        }
        Ok(out)
    }

    fn decode_block(&mut self) -> Result<()> {
        let pwr = self.br.get_bits(4)? as usize;
        let val = self.br.get_bits(16)? as i32;
        let count = 1usize << pwr;
        let mut x = 0i32;
        for i in 0..count {
            self.ampbuf[MID_OFFSET + i] = x;
            x = x.wrapping_add(val);
        }
        let mut x = val.wrapping_neg();
        for i in 1..=count {
            self.ampbuf[MID_OFFSET - i] = x;
            x = x.wrapping_sub(val);
        }
        self.fill_block()?;
        self.juggle_block();
        Ok(())
    }

    fn fill_block(&mut self) -> Result<()> {
        for col in 0..self.cols {
            let ind = self.br.get_bits(5)?;
            match ind {
                0 => {
                    for r in 0..self.rows {
                        self.set_pos(r, col, 0);
                    }
                }
                3..=16 => {
                    let mid = 1i32 << (ind - 1);
                    for r in 0..self.rows {
                        let b = self.br.get_bits(ind)? as i32;
                        self.set_pos(r, col, b - mid);
                    }
                }
                17 => self.fill_k13(col)?,
                18 => self.fill_k12(col)?,
                19 => self.fill_t15(col)?,
                20 => self.fill_k24(col)?,
                21 => self.fill_k23(col)?,
                22 => self.fill_t27(col)?,
                23 => self.fill_k35(col)?,
                24 => self.fill_k34(col)?,
                26 => self.fill_k45(col)?,
                27 => self.fill_k44(col)?,
                29 => self.fill_t37(col)?,
                _ => return Err(Error::format(format!("code filler ACM invalide : {ind}"))),
            }
        }
        Ok(())
    }

    fn fill_k13(&mut self, col: usize) -> Result<()> {
        let mut r = 0;
        while r < self.rows {
            if self.br.get_bit()? == 0 {
                self.set_pos(r, col, 0);
                r += 1;
                if r < self.rows {
                    self.set_pos(r, col, 0);
                }
            } else if self.br.get_bit()? == 0 {
                self.set_pos(r, col, 0);
            } else {
                let b = self.br.get_bit()? as usize;
                self.set_pos(r, col, MAP_1BIT[b]);
            }
            r += 1;
        }
        Ok(())
    }

    fn fill_k12(&mut self, col: usize) -> Result<()> {
        for r in 0..self.rows {
            if self.br.get_bit()? == 0 {
                self.set_pos(r, col, 0);
            } else {
                let b = self.br.get_bit()? as usize;
                self.set_pos(r, col, MAP_1BIT[b]);
            }
        }
        Ok(())
    }

    fn fill_k24(&mut self, col: usize) -> Result<()> {
        let mut r = 0;
        while r < self.rows {
            if self.br.get_bit()? == 0 {
                self.set_pos(r, col, 0);
                r += 1;
                if r < self.rows {
                    self.set_pos(r, col, 0);
                }
            } else if self.br.get_bit()? == 0 {
                self.set_pos(r, col, 0);
            } else {
                let b = self.br.get_bits(2)? as usize;
                self.set_pos(r, col, MAP_2BIT_NEAR[b]);
            }
            r += 1;
        }
        Ok(())
    }

    fn fill_k23(&mut self, col: usize) -> Result<()> {
        for r in 0..self.rows {
            if self.br.get_bit()? == 0 {
                self.set_pos(r, col, 0);
            } else {
                let b = self.br.get_bits(2)? as usize;
                self.set_pos(r, col, MAP_2BIT_NEAR[b]);
            }
        }
        Ok(())
    }

    fn fill_k35(&mut self, col: usize) -> Result<()> {
        let mut r = 0;
        while r < self.rows {
            if self.br.get_bit()? == 0 {
                self.set_pos(r, col, 0);
                r += 1;
                if r < self.rows {
                    self.set_pos(r, col, 0);
                }
            } else if self.br.get_bit()? == 0 {
                self.set_pos(r, col, 0);
            } else if self.br.get_bit()? == 0 {
                let b = self.br.get_bit()? as usize;
                self.set_pos(r, col, MAP_1BIT[b]);
            } else {
                let b = self.br.get_bits(2)? as usize;
                self.set_pos(r, col, MAP_2BIT_FAR[b]);
            }
            r += 1;
        }
        Ok(())
    }

    fn fill_k34(&mut self, col: usize) -> Result<()> {
        for r in 0..self.rows {
            if self.br.get_bit()? == 0 {
                self.set_pos(r, col, 0);
            } else if self.br.get_bit()? == 0 {
                let b = self.br.get_bit()? as usize;
                self.set_pos(r, col, MAP_1BIT[b]);
            } else {
                let b = self.br.get_bits(2)? as usize;
                self.set_pos(r, col, MAP_2BIT_FAR[b]);
            }
        }
        Ok(())
    }

    fn fill_k45(&mut self, col: usize) -> Result<()> {
        let mut r = 0;
        while r < self.rows {
            if self.br.get_bit()? == 0 {
                self.set_pos(r, col, 0);
                r += 1;
                if r < self.rows {
                    self.set_pos(r, col, 0);
                }
            } else if self.br.get_bit()? == 0 {
                self.set_pos(r, col, 0);
            } else {
                let b = self.br.get_bits(3)? as usize;
                self.set_pos(r, col, MAP_3BIT[b]);
            }
            r += 1;
        }
        Ok(())
    }

    fn fill_k44(&mut self, col: usize) -> Result<()> {
        for r in 0..self.rows {
            if self.br.get_bit()? == 0 {
                self.set_pos(r, col, 0);
            } else {
                let b = self.br.get_bits(3)? as usize;
                self.set_pos(r, col, MAP_3BIT[b]);
            }
        }
        Ok(())
    }

    fn fill_t15(&mut self, col: usize) -> Result<()> {
        let mut r = 0;
        while r < self.rows {
            let b = self.br.get_bits(5)? as usize;
            if b > 26 {
                return Err(Error::format("indice t15 hors limites"));
            }
            let packed = self.tables.mul_3x3[b];
            let n1 = (packed & 0x0F) as i32 - 1;
            let n2 = ((packed >> 4) & 0x0F) as i32 - 1;
            let n3 = ((packed >> 8) & 0x0F) as i32 - 1;
            self.set_pos(r, col, n1);
            r += 1;
            if r >= self.rows {
                break;
            }
            self.set_pos(r, col, n2);
            r += 1;
            if r >= self.rows {
                break;
            }
            self.set_pos(r, col, n3);
            r += 1;
        }
        Ok(())
    }

    fn fill_t27(&mut self, col: usize) -> Result<()> {
        let mut r = 0;
        while r < self.rows {
            let b = self.br.get_bits(7)? as usize;
            if b > 124 {
                return Err(Error::format("indice t27 hors limites"));
            }
            let packed = self.tables.mul_3x5[b];
            let n1 = (packed & 0x0F) as i32 - 2;
            let n2 = ((packed >> 4) & 0x0F) as i32 - 2;
            let n3 = ((packed >> 8) & 0x0F) as i32 - 2;
            self.set_pos(r, col, n1);
            r += 1;
            if r >= self.rows {
                break;
            }
            self.set_pos(r, col, n2);
            r += 1;
            if r >= self.rows {
                break;
            }
            self.set_pos(r, col, n3);
            r += 1;
        }
        Ok(())
    }

    fn fill_t37(&mut self, col: usize) -> Result<()> {
        let mut r = 0;
        while r < self.rows {
            let b = self.br.get_bits(7)? as usize;
            if b > 120 {
                return Err(Error::format("indice t37 hors limites"));
            }
            let packed = self.tables.mul_2x11[b];
            let n1 = (packed & 0x0F) as i32 - 5;
            let n2 = ((packed >> 4) & 0x0F) as i32 - 5;
            self.set_pos(r, col, n1);
            r += 1;
            if r >= self.rows {
                break;
            }
            self.set_pos(r, col, n2);
            r += 1;
        }
        Ok(())
    }

    fn juggle_block(&mut self) {
        if self.level == 0 {
            return;
        }
        let step_subcount = if self.level > 9 {
            1
        } else {
            (2048 >> self.level) - 2
        };
        let mut todo_count = self.rows;
        let mut block_off = 0usize;
        loop {
            let mut wrap_off = 0usize;
            let mut sub_count = step_subcount.min(todo_count) * 2;
            let mut sub_len = self.cols / 2;

            juggle(
                &mut self.wrapbuf[wrap_off..],
                &mut self.block[block_off..],
                sub_len,
                sub_count,
            );
            wrap_off += sub_len * 2;

            for i in 0..sub_count {
                let idx = block_off + i * sub_len;
                self.block[idx] = self.block[idx].wrapping_add(1);
            }

            while sub_len > 1 {
                sub_len /= 2;
                sub_count *= 2;
                juggle(
                    &mut self.wrapbuf[wrap_off..],
                    &mut self.block[block_off..],
                    sub_len,
                    sub_count,
                );
                wrap_off += sub_len * 2;
            }

            if todo_count <= step_subcount {
                break;
            }
            todo_count -= step_subcount;
            block_off += step_subcount << self.level;
        }
    }
}

fn juggle(wrap: &mut [i32], block: &mut [i32], sub_len: usize, sub_count: usize) {
    for i in 0..sub_len {
        let mut p = i;
        let mut r0 = wrap[i * 2] as u32;
        let mut r1 = wrap[i * 2 + 1] as u32;
        for _ in 0..(sub_count / 2) {
            let r2 = block[p] as u32;
            block[p] = r1.wrapping_mul(2).wrapping_add(r0.wrapping_add(r2)) as i32;
            p += sub_len;
            let r3 = block[p] as u32;
            block[p] = r2.wrapping_mul(2).wrapping_sub(r1.wrapping_add(r3)) as i32;
            p += sub_len;
            r0 = r2;
            r1 = r3;
        }
        wrap[i * 2] = r0 as i32;
        wrap[i * 2 + 1] = r1 as i32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_and_truncated_headers() {
        assert!(AcmInfo::parse(&[0u8; 10]).is_err());
        assert!(AcmInfo::parse(&[0u8; 14]).is_err());
    }

    #[test]
    fn decodes_synthetic_acm_and_writes_valid_wav() {
        // En-tête : 8 échantillons, 1 canal, 22050 Hz, level = 1 (cols = 2), subblocks = 4 (rows = 4) => block = 8
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&ACM_SIGNATURE);
        bytes.extend_from_slice(&8u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&22050u16.to_le_bytes());
        let attrs: u16 = 1 | (4 << 4);
        bytes.extend_from_slice(&attrs.to_le_bytes());
        // Flux de bloc : pwr=1 (4 bits), val=100 (16 bits), col0=zero(0, 5 bits), col1=zero(0, 5 bits) => 30 bits = 4 octets
        let bits: u32 = 1u32 | (100u32 << 4);
        bytes.extend_from_slice(&bits.to_le_bytes());

        let audio = AcmAudio::decode(&bytes).unwrap();
        assert_eq!(audio.info.sample_rate, 22050);
        assert_eq!(audio.info.channels, 1);
        assert_eq!(audio.samples.len(), 8);

        let wav = audio.to_wav_bytes();
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(wav.len(), 44 + 8 * 2);

        // Volume à 0 % → tous les échantillons PCM sont à zéro.
        let muted = audio.to_wav_bytes_scaled(0.0);
        assert!(muted[44..].iter().all(|&b| b == 0));
    }
}
