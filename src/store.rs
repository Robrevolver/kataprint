//! Einstellungen, Verlauf und Bilder unter %APPDATA%\kataprint.
//! Speichern ist Komfort: klappt es nicht, läuft das Programm normal weiter.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use image::{DynamicImage, GrayImage, ImageDecoder, ImageReader, Luma};
use serde::{Deserialize, Serialize};

use crate::label::Label;
use crate::render::Design;

const HISTORY: usize = 30;
const RECENT_FONTS: usize = 5;
/// Mehr Bildpunkte bringt der Druckkopf nicht unter.
const MAX_PICTURE: u32 = 1200;

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    pub design: Design,
    pub history: Vec<Design>,
    pub fonts: Vec<String>,
    pub density: u8,
    /// Zuletzt eingelegte Rolle, gilt bis der Drucker sich meldet.
    pub label: Label,
}

impl Default for Store {
    fn default() -> Self {
        Self { design: Design::default(), history: Vec::new(), fonts: Vec::new(), density: 4, label: Label::DEFAULT }
    }
}

/// Eigener Ordner für `--demo`, damit echte Einstellungen unberührt bleiben.
pub static DEMO: AtomicBool = AtomicBool::new(false);

fn dir() -> Option<PathBuf> {
    if DEMO.load(Ordering::Relaxed) {
        return Some(std::env::temp_dir().join("kataprint-demo"));
    }
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("kataprint"))
}

fn pictures() -> Option<PathBuf> {
    dir().map(|d| d.join("bilder"))
}

impl Store {
    pub fn load() -> Self {
        dir()
            .and_then(|d| std::fs::read_to_string(d.join("kataprint.json")).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(dir) = dir() else { return };
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(text) = serde_json::to_string_pretty(self) {
            // Erst daneben schreiben, damit ein Abbruch nichts zerstört.
            let tmp = dir.join("kataprint.tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(tmp, dir.join("kataprint.json"));
            }
        }
    }

    /// Gedrucktes Etikett nach vorn stellen, ohne doppelte Einträge.
    pub fn remember(&mut self, design: Design) {
        self.history.retain(|d| *d != design);
        self.history.insert(0, design);
        self.history.truncate(HISTORY);
    }

    pub fn use_font(&mut self, font: &str) {
        self.fonts.retain(|f| f != font);
        self.fonts.insert(0, font.into());
        self.fonts.truncate(RECENT_FONTS);
    }
}

/// Legt das Bild verkleinert in Graustufen ab und liefert den Dateinamen.
pub fn import(img: DynamicImage) -> Result<(String, GrayImage), String> {
    let img = if img.width().max(img.height()) > MAX_PICTURE { img.thumbnail(MAX_PICTURE, MAX_PICTURE) } else { img };
    // Durchsichtige Stellen bleiben weiß.
    let rgba = img.to_rgba8();
    let gray = GrayImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0.map(u32::from);
        let light = (r * 299 + g * 587 + b * 114) / 1000;
        Luma([((light * a + 255 * (255 - a)) / 255) as u8])
    });
    let mut hash = DefaultHasher::new();
    (gray.dimensions(), gray.as_raw()).hash(&mut hash);
    let name = format!("{:016x}.png", hash.finish());
    let dir = pictures().ok_or("Kein Ordner für Bilder gefunden")?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| e.to_string())
        .and_then(|()| gray.save(dir.join(&name)).map_err(|e| e.to_string()))
        .map_err(|e| format!("Bild konnte nicht gespeichert werden: {e}"))?;
    Ok((name, gray))
}

pub fn import_file(path: &Path) -> Result<(String, GrayImage), String> {
    let read = || -> image::ImageResult<DynamicImage> {
        let mut decoder = ImageReader::open(path)?.with_guessed_format()?.into_decoder()?;
        let orientation = decoder.orientation()?;
        let mut img = DynamicImage::from_decoder(decoder)?;
        img.apply_orientation(orientation);
        Ok(img)
    };
    import(read().map_err(|_| "Diese Datei ist kein lesbares Bild (JPG, PNG, GIF, BMP, WEBP, TIFF)")?)
}

pub fn picture(name: &str) -> Option<GrayImage> {
    // Nur Dateinamen, keine Pfade.
    let name = Path::new(name).file_name()?;
    image::open(pictures()?.join(name)).ok().map(|i| i.to_luma8())
}
