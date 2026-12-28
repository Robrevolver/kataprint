//! Druckdaten für die T50-Reihe. Portiert aus
//! khromov/supvan-katasymbol-printer-web-ui (MIT, siehe LIZENZHINWEISE.md).

use std::io::Write;

use lzma_rust2::{EncodeMode, LzmaOptions, LzmaWriter, MfType};

use crate::bitmap::Bitmap;
use crate::label::{HEAD_DOTS, Label};

const BUF_LEN: usize = 4096;
const HEADER: usize = 14;

/// Dreht das gestaltete Etikett so, wie es am Druckkopf vorbeiläuft.
fn raster(page: &Bitmap, label: &Label, landscape: bool) -> Bitmap {
    let mut g = if landscape == label.is_landscape() { page.clone() } else { page.rotate_cw() };
    if label.turn_180 {
        g = g.rotate_180();
    }
    if !label.width_on_head {
        g = g.rotate_ccw();
    }
    g.crop_rows(HEAD_DOTS)
}

/// Druckpuffer zu je 4096 Byte: Kopf mit Prüfsumme, dahinter Spalte für Spalte.
fn buffers(g: &Bitmap, paper_type: u8, density: u8, print_end: bool) -> Vec<Vec<u8>> {
    let per_col = g.h.div_ceil(8);
    let max_cols = (BUF_LEN - 22) / per_col;
    let count = g.w.div_ceil(max_cols);
    (0..count)
        .map(|i| {
            let first = i * max_cols;
            let cols = (g.w - first).min(max_cols);
            let last = i + 1 == count;
            let mut b = vec![0u8; BUF_LEN];
            b[2] = u8::from(i == 0) << 1 | u8::from(last) << 2 | u8::from(last && print_end) << 3;
            b[3] = paper_type << 6 | density << 2;
            b[4..6].copy_from_slice(&(cols as u16).to_le_bytes());
            b[6] = per_col as u8;
            b[8] = 1;
            b[10] = 1;
            for c in 0..cols {
                for r in 0..g.h {
                    if g.data[r * g.w + first + c] != 0 {
                        b[HEADER + c * per_col + r / 8] |= 1 << (r % 8);
                    }
                }
            }
            let blocks = (cols * per_col + HEADER) / 256;
            let sum: u32 = b[2..HEADER].iter().map(|&v| u32::from(v)).sum::<u32>()
                + (1..=blocks).map(|k| u32::from(b[k * 256 - 1])).sum::<u32>();
            b[..2].copy_from_slice(&(sum as u16).to_le_bytes());
            b
        })
        .collect()
}

/// LZMA mit 8 KB Wörterbuch, Größe im Kopf und ohne Endmarke, wie es der Drucker erwartet.
fn compress(data: &[u8]) -> Vec<u8> {
    let options = LzmaOptions {
        dict_size: 8192,
        lc: 3,
        lp: 0,
        pb: 2,
        mode: EncodeMode::Normal,
        nice_len: 128,
        mf: MfType::Bt4,
        depth_limit: 0,
        preset_dict: None,
    };
    // Schreiben in den Speicher kann nicht fehlschlagen.
    let mut w = LzmaWriter::new_use_header(Vec::new(), &options, Some(data.len() as u64)).expect("LZMA-Einstellungen");
    w.write_all(data).expect("LZMA");
    w.finish().expect("LZMA")
}

/// Datenpakete für ein Etikett. `print_end` nur beim letzten Etikett des Auftrags.
pub fn encode(page: &Bitmap, label: &Label, landscape: bool, density: u8, print_end: bool) -> Vec<Vec<u8>> {
    let bufs = buffers(&raster(page, label, landscape), label.paper_type, density.min(15), print_end);
    let separate: Vec<Vec<u8>> = bufs.iter().map(|b| compress(b)).collect();
    // Passt alles in ein Paket, geht es in einem Rutsch hinaus.
    if separate.iter().map(Vec::len).sum::<usize>() <= 4000 {
        let all = compress(&bufs.concat());
        if all.len() <= BUF_LEN {
            return vec![all];
        }
    }
    separate
}

#[cfg(test)]
pub fn decompress(stream: &[u8]) -> Vec<u8> {
    use std::io::Read;
    let mut out = Vec::new();
    lzma_rust2::LzmaReader::new_mem_limit(stream, u32::MAX, None).unwrap().read_to_end(&mut out).unwrap();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    /// Testmuster der Web-App (scripts/test-t5080.ts).
    fn design(w: usize, h: usize, seed: u32, sparse: u32) -> Bitmap {
        let mut b = Bitmap::new(w, h);
        let mut s = f64::from(seed);
        for y in 0..h {
            for x in 0..w {
                // JavaScript rechnet hier mit Gleitkomma und verliert Stellen.
                s = ((s * 1103515245.0 + 12345.0) % 4294967296.0).floor();
                let edge = x == 0 || x == w - 11 || y == 0 || y == h - 4;
                let diag = x == y + 20 || (x < 40 && y < 20);
                if edge || diag || (s as u32 >> 24) < 256 / sparse {
                    b.data[y * w + x] = 1;
                }
            }
        }
        b
    }

    fn sha(data: &[u8]) -> String {
        Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Prüfwerte aus scripts/fixtures/t5080-golden.json: Puffer müssen Byte für Byte gleich sein.
    #[test]
    fn puffer_wie_in_der_web_app() {
        let cases = [
            (40, 30, 1, 16, 4, "bd2f2d397ee84e2f475572383a9eb2462c371e3a90c7194f546e8b506a40b66b", "09ed02500d2865381117bb795f7516525cb3f16665a6bd8dcb0036f18671a19e"),
            (48, 104, 2, 16, 4, "be575b4d2cb6618c5900ee20ab16d04e234469191dcdc2e2dfd7b09813edfa92", "035d69369f09fbc160726dabf27b2a6a98f9928ba2344b46570f57048a6806d5"),
            (48, 105, 3, 16, 6, "2eb18440fb19112d1d911ce20f34f6507eb464e0394c434e19bc77f556831b19", "c10d14faac095f721c6f07be7cc2210e027eb131660e396d30f3b3efcc933e71"),
            (50, 200, 4, 2, 7, "39ea09840a52a5baccae5fe2b5ecf206568e49ebb2b4ed8daee3f7bc7be81343", "e4e24bc770896fc71b13bc64a3201382b36b5234768a0aa6ffa0163030a31e12"),
        ];
        for (length_mm, width_mm, seed, sparse, density, plain, end) in cases {
            let label = Label { length_mm, width_mm, ..Label::DEFAULT };
            let page = design(length_mm as usize * 8, width_mm as usize * 8, seed, sparse);
            for (print_end, want) in [(false, plain), (true, end)] {
                let landscape = label.is_landscape();
                let raw = buffers(&raster(&page, &label, landscape), 1, density, print_end).concat();
                assert_eq!(sha(&raw), want, "{length_mm} x {width_mm}");
                let sent = encode(&page, &label, landscape, density, print_end);
                assert_eq!(sent.iter().flat_map(|c| decompress(c)).collect::<Vec<_>>(), raw);
                assert!(sent.iter().all(|c| c[..5] == [0x5d, 0, 0x20, 0, 0]));
                println!("{length_mm} x {width_mm}: {:?}", sent.iter().map(Vec::len).collect::<Vec<_>>());
            }
        }
    }

    /// Hochkant gestaltet muss am Druckkopf dasselbe ergeben wie das gedrehte Querformat.
    #[test]
    fn hochformat_wird_gedreht() {
        let label = Label::DEFAULT;
        let page = design(240, 320, 7, 16);
        assert_eq!(raster(&page, &label, false), raster(&page.rotate_cw(), &label, true));
    }
}
