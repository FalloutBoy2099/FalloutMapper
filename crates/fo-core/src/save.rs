//! Lecture de l'en-tête d'une sauvegarde Fallout 1 & 2 (`SAVE.DAT`).
//!
//! Disposition vérifiée sur `fallout2-ce` (`loadsave.cc`) : signature 24 octets, version (5 octets),
//! nom du personnage (32), description (30), date réelle (10), date en jeu (10), élévation (2),
//! numéro de carte (2), nom de carte (16) = 131 octets avant la miniature 224×133.

use crate::bytes::Reader;
use crate::error::{Error, Result};
use std::path::Path;

pub const SAVE_SIGNATURE: &[u8] = b"FALLOUT SAVE FILE";
pub const SAVE_HEADER_SIZE: usize = 131;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveHeader {
    pub version_minor: i16,
    pub version_major: i16,
    pub release: char,
    pub character_name: String,
    pub description: String,
    pub file_date: (i16, i16, i16),
    pub game_date: (i16, i16, i16),
    pub game_time_ticks: i32,
    pub map_elevation: i16,
    pub map_number: i16,
    pub map_name: String,
}

fn cstr(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    bytes[..end].iter().map(|&b| b as char).collect()
}

impl SaveHeader {
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < SAVE_HEADER_SIZE {
            return Err(Error::format("SAVE.DAT trop court"));
        }
        if !data.starts_with(SAVE_SIGNATURE) {
            return Err(Error::format("pas un fichier SAVE.DAT Fallout (signature invalide)"));
        }
        let mut r = Reader::at(data, 24);
        let version_minor = r.i16()?;
        let version_major = r.i16()?;
        let release = r.u8()? as char;
        let character_name = cstr(r.bytes(32)?);
        let description = cstr(r.bytes(30)?);
        let f_month = r.i16()?;
        let f_day = r.i16()?;
        let f_year = r.i16()?;
        let _file_time = r.i32()?;
        let g_month = r.i16()?;
        let g_day = r.i16()?;
        let g_year = r.i16()?;
        let game_time_ticks = r.i32()?;
        let map_elevation = r.i16()?;
        let map_number = r.i16()?;
        let map_name = cstr(r.bytes(16)?);
        Ok(Self {
            version_minor,
            version_major,
            release,
            character_name,
            description,
            file_date: (f_year, f_month, f_day),
            game_date: (g_year, g_month, g_day),
            game_time_ticks,
            map_elevation,
            map_number,
            map_name,
        })
    }

    /// Lit `SAVE.DAT` depuis un fichier ou un dossier de slot (`SLOT01/`).
    pub fn open(path: &Path) -> Result<(Self, Vec<String>)> {
        let (dat_path, slot_dir) = if path.is_dir() {
            let candidate = ["SAVE.DAT", "save.dat"]
                .iter()
                .map(|n| path.join(n))
                .find(|p| p.is_file())
                .unwrap_or_else(|| path.join("SAVE.DAT"));
            (candidate, Some(path))
        } else {
            (path.to_path_buf(), path.parent())
        };
        let bytes = std::fs::read(&dat_path).map_err(|e| Error::io(&dat_path, e))?;
        let header = Self::parse(&bytes)?;
        let mut saved_maps = Vec::new();
        if let Some(dir) = slot_dir
            && let Ok(rd) = std::fs::read_dir(dir)
        {
            for entry in rd.filter_map(|e| e.ok()) {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.to_ascii_lowercase().ends_with(".sav") {
                    saved_maps.push(name);
                }
            }
            saved_maps.sort();
        }
        Ok((header, saved_maps))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytes::PutBe;

    #[test]
    fn parses_synthetic_save_header_and_rejects_garbage() {
        assert!(SaveHeader::parse(&[]).is_err());
        assert!(SaveHeader::parse(&[0u8; 200]).is_err());

        let mut buf = Vec::new();
        buf.extend_from_slice(SAVE_SIGNATURE);
        buf.resize(24, 0);
        buf.put_i16(1); // minor
        buf.put_i16(2); // major
        buf.push(b'R');
        let mut char_name = [0u8; 32];
        char_name[..6].copy_from_slice(b"Chosen");
        buf.extend_from_slice(&char_name);
        let mut desc = [0u8; 30];
        desc[..6].copy_from_slice(b"Arroyo");
        buf.extend_from_slice(&desc);
        buf.put_i16(11);
        buf.put_i16(30);
        buf.put_i16(2026);
        buf.put_i32(0);
        buf.put_i16(7);
        buf.put_i16(25);
        buf.put_i16(2241);
        buf.put_i32(36_000);
        buf.put_i16(0);
        buf.put_i16(4);
        let mut map = [0u8; 16];
        map[..12].copy_from_slice(b"arvillag.map");
        buf.extend_from_slice(&map);
        assert_eq!(buf.len(), SAVE_HEADER_SIZE);

        let h = SaveHeader::parse(&buf).unwrap();
        assert_eq!(h.character_name, "Chosen");
        assert_eq!(h.description, "Arroyo");
        assert_eq!(h.game_date, (2241, 7, 25));
        assert_eq!(h.map_name, "arvillag.map");
        assert_eq!(h.map_number, 4);
    }
}
