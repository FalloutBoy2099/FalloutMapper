//! Tests de robustesse : aucun parseur ne doit paniquer sur des entrées vides, tronquées, extrêmes ou aléatoires.

use fo_core::edge::MapEdge;
use fo_core::formats::{Palette, ProtoHeader, parse_lst};
use fo_core::frm::Frm;
use fo_core::ini_doc::IniDoc;
use fo_core::map::{ProtoResolver, read_map};
use fo_core::msg::MsgFile;

struct NoProtos;
impl ProtoResolver for NoProtos {
    fn subtype(&self, _pid: u32) -> Option<i32> {
        None
    }
}

fn corpus() -> Vec<Vec<u8>> {
    let mut samples: Vec<Vec<u8>> = vec![
        Vec::new(),
        vec![0],
        vec![0xFF; 4],
        vec![0x00; 64],
        vec![0xFF; 64],
        vec![0x00; 1024],
        vec![0xFF; 1024],
    ];
    // Entrées pseudo-aléatoires déterministes (xorshift64) de tailles variées.
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    for len in [1, 2, 4, 8, 16, 32, 62, 63, 64, 128, 256, 512, 768, 1024] {
        let mut buf = Vec::with_capacity(len);
        for _ in 0..len {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            buf.push((state & 0xFF) as u8);
        }
        samples.push(buf);
    }
    // En-tête MAP v20 tronqué ou avec compteurs extrêmes.
    let mut bad_map = vec![0u8; 256];
    bad_map[0..4].copy_from_slice(&20i32.to_be_bytes());
    bad_map[48..52].copy_from_slice(&i32::MAX.to_be_bytes());
    bad_map[64..68].copy_from_slice(&i32::MAX.to_be_bytes());
    samples.push(bad_map);

    // En-tête EDGE v1/v2 tronqué.
    for ver in [1u32, 2] {
        let mut bad_edge = Vec::new();
        bad_edge.extend_from_slice(&fo_core::edge::EDGE_MAGIC.to_be_bytes());
        bad_edge.extend_from_slice(&ver.to_be_bytes());
        bad_edge.extend_from_slice(&0i32.to_be_bytes());
        bad_edge.extend_from_slice(&[0xFF; 12]);
        samples.push(bad_edge);
    }

    samples
}

#[test]
fn binary_and_text_parsers_never_panic_on_malformed_inputs() {
    for data in corpus() {
        let _ = Frm::parse(&data);
        let _ = Palette::parse(&data);
        let _ = ProtoHeader::parse(&data);
        let _ = MapEdge::parse(&data);
        let _ = fo_core::save::SaveHeader::parse(&data);
        let _ = fo_core::acm::AcmInfo::parse(&data);
        let _ = fo_core::acm::AcmAudio::decode(&data);
        let _ = read_map(&data, &NoProtos);
        let _ = MsgFile::parse(&data);
        let _ = parse_lst(&data);
        let text = String::from_utf8_lossy(&data);
        let _ = IniDoc::parse(&text);
    }

    // Garde-fou bombe de décompression ACM (> MAX_DECODED_SAMPLES)
    let mut bomb = Vec::new();
    bomb.extend_from_slice(&fo_core::acm::ACM_SIGNATURE);
    bomb.extend_from_slice(&u32::MAX.to_le_bytes());
    bomb.extend_from_slice(&2u16.to_le_bytes());
    bomb.extend_from_slice(&22050u16.to_le_bytes());
    bomb.extend_from_slice(&(1u16 | (4u16 << 4)).to_le_bytes());
    assert!(fo_core::acm::AcmAudio::decode(&bomb).is_err());

    // Garde-fou tiles_from_rgba sur entrées invalides
    let pal = Palette::grayscale();
    assert!(Frm::tiles_from_rgba(0, 8, &[], &pal, 1, 1, 0.0, false).is_err());
    assert!(Frm::tiles_from_rgba(2, 2, &[0u8; 16], &pal, 0, 1, 0.0, false).is_err());
}
