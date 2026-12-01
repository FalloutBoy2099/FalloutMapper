//! Outils médias : FRM, conversion PNG → FRM / tuiles isométriques et décodeur audio .acm.

use super::print;
use anyhow::{Context, Result, bail};
use fo_core::{ArtLibrary, GameData};
use serde_json::{Value, json};
use std::sync::Arc;

/// Inspection d'un fichier FRM : cadence, directions, images et leur taille.
pub fn frm(game: &Arc<GameData>, path: &str, as_json: bool) -> Result<()> {
    let full = if path.starts_with("art/") {
        path.to_string()
    } else {
        format!("art/{path}")
    };
    let art = ArtLibrary::new(game.clone());
    let frm = art
        .frm(&full)
        .with_context(|| format!("FRM introuvable : {full}"))?;
    let dirs: Vec<Value> = frm.directions.iter().enumerate().map(|(i, d)| json!({"direction": i, "décalage": [d.shift_x, d.shift_y], "images": d.frames.iter().map(|f| json!({"largeur": f.width, "hauteur": f.height, "dx": f.dx, "dy": f.dy})).collect::<Vec<_>>()})).collect();
    let v = json!({"fichier": full, "version": frm.version, "images_par_seconde": frm.fps, "image_d_action": frm.action_frame, "directions": dirs});
    print(&v, as_json, || {
        println!(
            "{full} : version {}, {} images/s, image d'action {}, {} direction(s)",
            frm.version,
            frm.fps,
            frm.action_frame,
            frm.directions.len()
        );
        for (i, d) in frm.directions.iter().enumerate() {
            let sizes: Vec<String> = d
                .frames
                .iter()
                .map(|f| format!("{}×{}", f.width, f.height))
                .collect();
            println!(
                "  direction {i} : {} image(s) [{}] décalage {},{}",
                d.frames.len(),
                sizes.join(" "),
                d.shift_x,
                d.shift_y
            );
        }
    })
}


fn read_png_rgba(path: &std::path::Path) -> Result<(u16, u16, Vec<u8>)> {
    let file = std::fs::File::open(path)
        .with_context(|| format!("ouverture de {}", path.display()))?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .with_context(|| format!("lecture PNG {}", path.display()))?;
    let buf_size = reader
        .output_buffer_size()
        .context("taille de tampon PNG inconnue")?;
    let mut buf = vec![0u8; buf_size];
    let info = reader.next_frame(&mut buf)?;
    let raw = &buf[..info.buffer_size()];
    let width = u16::try_from(info.width).context("largeur PNG > 65535")?;
    let height = u16::try_from(info.height).context("hauteur PNG > 65535")?;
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
        other => bail!("type de couleur PNG non géré : {other:?}"),
    };
    Ok((width, height, rgba))
}

/// Convertit une image PNG en fichier `.frm` quantifié sur `color.pal` (ou niveaux de gris sans jeu).
pub fn img2frm(
    game: Option<&Arc<GameData>>,
    input: &std::path::Path,
    output: &std::path::Path,
    shift_x: i16,
    shift_y: i16,
    dither: bool,
) -> Result<()> {
    let (w, h, rgba) = read_png_rgba(input)?;
    let palette = game
        .and_then(|g| g.read("color.pal").ok())
        .and_then(|b| fo_core::formats::Palette::parse(&b).ok())
        .unwrap_or_else(fo_core::formats::Palette::grayscale);
    let frm = fo_core::frm::Frm::from_rgba(w, h, &rgba, &palette, shift_x, shift_y, dither)?;
    let bytes = frm.to_bytes()?;
    // Vérifie la relecture avant d'écrire le fichier.
    fo_core::frm::Frm::parse(&bytes)?;
    std::fs::write(output, &bytes)
        .with_context(|| format!("écriture de {}", output.display()))?;
    println!(
        "{} ({w}×{h}) → {} ({} octets, tramage {})",
        input.display(),
        output.display(),
        bytes.len(),
        if dither { "actif" } else { "inactif" }
    );
    Ok(())
}

/// Projette une image PNG vue de dessus en une grille `cols × rows` de tuiles `.frm` 80×36 isométriques.
#[allow(clippy::too_many_arguments)]
pub fn img2tiles(
    game: Option<&Arc<GameData>>,
    input: &std::path::Path,
    out_dir: &std::path::Path,
    cols: u16,
    rows: u16,
    angle_deg: f32,
    prefix: &str,
    dither: bool,
) -> Result<()> {
    let (w, h, rgba) = read_png_rgba(input)?;
    let palette = game
        .and_then(|g| g.read("color.pal").ok())
        .and_then(|b| fo_core::formats::Palette::parse(&b).ok())
        .unwrap_or_else(fo_core::formats::Palette::grayscale);
    let tiles =
        fo_core::frm::Frm::tiles_from_rgba(w, h, &rgba, &palette, cols, rows, angle_deg, dither)?;
    let safe_prefix: String = prefix
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    let prefix = if safe_prefix.is_empty() {
        "tile"
    } else {
        &safe_prefix
    };
    std::fs::create_dir_all(out_dir)
        .with_context(|| format!("création de {}", out_dir.display()))?;
    for (r, c, frm) in &tiles {
        let bytes = frm.to_bytes()?;
        fo_core::frm::Frm::parse(&bytes)?;
        let path = out_dir.join(format!("{prefix}_r{r:02}_c{c:02}.frm"));
        std::fs::write(&path, &bytes)
            .with_context(|| format!("écriture de {}", path.display()))?;
    }
    println!(
        "{} ({w}×{h}) → {} tuile(s) 80×36 ({cols}×{rows}, angle {angle_deg}°) dans {}",
        input.display(),
        tiles.len(),
        out_dir.display()
    );
    Ok(())
}


/// Inspecte un fichier audio Interplay `.acm` (sur disque ou dans le jeu) et l'exporte éventuellement en `.wav`.
pub fn acm(
    game: Option<&Arc<GameData>>,
    target: &str,
    output: Option<&std::path::Path>,
    as_json: bool,
) -> Result<()> {
    let path = std::path::Path::new(target);
    let bytes = if path.is_file() {
        std::fs::read(path).with_context(|| format!("lecture de {}", path.display()))?
    } else if let Some(g) = game {
        let stem = target.trim_end_matches(".acm").trim_end_matches(".ACM");
        let candidates = [
            target.to_string(),
            format!("sound/music/{stem}.acm"),
            format!("sound/sfx/{stem}.acm"),
        ];
        candidates
            .iter()
            .find_map(|p| g.read(p).ok())
            .with_context(|| format!("fichier ACM introuvable : {target}"))?
    } else {
        bail!("fichier ACM introuvable sur disque (et aucun --game fourni) : {target}");
    };
    let info = fo_core::acm::AcmInfo::parse(&bytes)?;
    let mut wav_bytes_len = None;
    if let Some(out) = output {
        let decoded = fo_core::acm::AcmAudio::decode(&bytes)?;
        let wav = decoded.to_wav_bytes();
        if let Some(parent) = out.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(out, &wav).with_context(|| format!("écriture de {}", out.display()))?;
        wav_bytes_len = Some(wav.len());
    }
    let v = json!({
        "source": target,
        "échantillons": info.total_samples,
        "canaux": info.channels,
        "fréquence_hz": info.sample_rate,
        "niveaux": info.levels,
        "sous_blocs": info.subblocks,
        "durée_s": (info.duration_secs() * 100.0).round() / 100.0,
        "wav_octets": wav_bytes_len,
    });
    print(&v, as_json, || {
        println!(
            "{target} : {} Hz, {} canal(aux), {} échantillons ({:.2} s)",
            info.sample_rate,
            info.channels,
            info.total_samples,
            info.duration_secs()
        );
        if let (Some(out), Some(len)) = (output, wav_bytes_len) {
            println!("WAV écrit → {} ({len} octets)", out.display());
        }
    })
}