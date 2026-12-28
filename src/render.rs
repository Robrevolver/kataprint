//! Setzt Text, Bild und QR-Code auf ein Etikett, Punkt für Punkt wie gedruckt.

use std::collections::BTreeMap;

use cosmic_text::{
    Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, Style, SwashCache, Weight, Wrap,
};
use image::{GrayImage, Luma, imageops};
use serde::{Deserialize, Serialize};

use crate::bitmap::Bitmap;
use crate::label::{DOTS_PER_MM, Label};

/// Freier Rand rundum in mm.
const MARGIN_MM: f32 = 1.5;
/// Abstand zwischen Bild und Text in mm.
const GAP_MM: f32 = 1.5;
/// Zierlinie: Stärke, Eckenradius und Abstand zum Inhalt in mm.
const FRAME_MM: f32 = 0.4;
const FRAME_RADIUS_MM: f32 = 2.0;
const FRAME_GAP_MM: f32 = 1.1;
/// Mindestabstand der Zierlinie zum Streifen, den der Druckkopf nicht erreicht.
const FRAME_SAFE_MM: f32 = 0.25;
/// So viele Zeilen hat ein Etikett.
pub const LINES: usize = 8;
/// Zierzeichen zum Einfügen. Gesetzt werden sie immer aus `ORNAMENT_FONT`,
/// sonst nähme Windows für manche die bunte Emoji-Schrift.
pub const ORNAMENTS: &str = "★☆✦✧✿❀❁❦❧☙♥♡♦♣♠◆◇■□●○✓✗☞☎✉✂☀☁☂☕♫⚠⚡←→↑↓";
const ORNAMENT_FONT: &str = "Segoe UI Symbol";
const LINE_HEIGHT: f32 = 1.15;
const DOTS_PER_PT: f32 = 25.4 / 72.0 * DOTS_PER_MM;
const MIN_PT: f32 = 4.0;

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Side {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Extra {
    None,
    Picture,
    Qr,
}

/// Eine Zeile mit eigener Gestaltung. Umgebrochen wird nie von selbst.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    pub text: String,
    pub font: String,
    pub bold: bool,
    pub italic: bool,
    pub side: Side,
    /// Feste Schriftgröße in Punkt, sonst so groß wie möglich.
    pub size_pt: Option<f32>,
}

impl Default for Line {
    fn default() -> Self {
        Self { text: String::new(), font: "Arial".into(), bold: false, italic: false, side: Side::Center, size_pt: None }
    }
}

impl Line {
    /// Gleiche Gestaltung, anderer Text.
    pub fn with_text(&self, text: String) -> Self {
        Self { text, ..self.clone() }
    }
}

/// Alles, was ein Etikett ausmacht. Wird so auch gespeichert.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(from = "SavedDesign")]
pub struct Design {
    /// Mindestens `LINES` Zeilen, auch leere.
    pub lines: Vec<Line>,
    pub landscape: bool,
    pub extra: Extra,
    /// Dateiname im eigenen Bilderordner.
    pub picture: String,
    /// Foto (Graustufen als Punktmuster) statt Logo (reines Schwarz-Weiß).
    pub photo: bool,
    pub qr: String,
    /// Anteil von Bild oder QR-Code am Etikett in Prozent.
    pub extra_percent: u8,
    /// Zierlinie rundum.
    pub frame: bool,
}

/// Gespeicherte Form. Die erste Version kannte nur einen Text für das ganze Etikett,
/// dessen Felder hier noch in `old` landen.
#[derive(Deserialize)]
#[serde(default)]
struct SavedDesign {
    lines: Vec<Line>,
    #[serde(flatten)]
    old: Line,
    landscape: bool,
    extra: Extra,
    picture: String,
    photo: bool,
    qr: String,
    extra_percent: u8,
    frame: bool,
}

impl Default for SavedDesign {
    fn default() -> Self {
        Self {
            lines: Vec::new(),
            old: Line::default(),
            landscape: true,
            extra: Extra::None,
            picture: String::new(),
            photo: false,
            qr: String::new(),
            extra_percent: 40,
            frame: false,
        }
    }
}

impl From<SavedDesign> for Design {
    fn from(s: SavedDesign) -> Self {
        let mut lines: Vec<Line> = if s.lines.is_empty() {
            s.old.text.split('\n').map(|t| s.old.with_text(t.into())).collect()
        } else {
            s.lines
        };
        if lines.len() < LINES {
            lines.resize(LINES, Line::default());
        }
        Self {
            lines,
            landscape: s.landscape,
            extra: s.extra,
            picture: s.picture,
            photo: s.photo,
            qr: s.qr,
            extra_percent: s.extra_percent,
            frame: s.frame,
        }
    }
}

impl Default for Design {
    fn default() -> Self {
        SavedDesign::default().into()
    }
}

impl Design {
    pub fn has_text(&self) -> bool {
        self.lines.iter().any(|l| !l.text.trim().is_empty())
    }

    pub fn is_empty(&self) -> bool {
        !self.has_text()
            && match self.extra {
                Extra::None => true,
                Extra::Picture => self.picture.is_empty(),
                Extra::Qr => self.qr.trim().is_empty(),
            }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Faces {
    pub bold: bool,
    pub italic: bool,
}

pub struct Rendered {
    pub page: Bitmap,
    /// Verwendete Schriftgröße jeder Zeile in Punkt.
    pub sizes_pt: Vec<f32>,
    pub problem: Option<String>,
}

#[derive(Clone, Copy)]
struct Area {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

pub struct Renderer {
    fonts: FontSystem,
    glyphs: SwashCache,
    /// Installierte Schriften, alphabetisch.
    pub families: BTreeMap<String, Faces>,
}

impl Renderer {
    pub fn new() -> Self {
        let fonts = FontSystem::new();
        let mut families: BTreeMap<String, Faces> = BTreeMap::new();
        for face in fonts.db().faces() {
            let Some((name, _)) = face.families.first() else { continue };
            // Reine Symbolschriften ergeben mit normalem Text nur Kästchen.
            let symbols = ["Marlett", "Webdings", "Wingdings", "Symbol", "Segoe MDL2", "Segoe Fluent Icons", "HoloLens"];
            if name.starts_with('@') || symbols.iter().any(|s| name.starts_with(s)) {
                continue;
            }
            let f = families.entry(name.clone()).or_default();
            f.bold |= face.weight.0 >= 600;
            f.italic |= face.style != cosmic_text::Style::Normal;
        }
        Self { fonts, glyphs: SwashCache::new(), families }
    }

    /// Setzt eine Zeile ohne Umbruch.
    fn layout(&mut self, line: &Line, px: f32) -> Buffer {
        let faces = self.families.get(&line.font).copied().unwrap_or_default();
        let attrs = Attrs::new()
            .family(Family::Name(&line.font))
            .weight(if line.bold && faces.bold { Weight::BOLD } else { Weight::NORMAL })
            .style(if line.italic && faces.italic { Style::Italic } else { Style::Normal });
        let mut b = Buffer::new_empty(Metrics::relative(px, LINE_HEIGHT));
        b.set_wrap(Wrap::None);
        b.set_size(None, None);
        let ornament = Attrs::new().family(Family::Name(ORNAMENT_FONT));
        // Abschnitte aus Zierzeichen und aus normalem Text abwechselnd.
        let spans = line.text.trim_end().split_inclusive(|c| ORNAMENTS.contains(c)).flat_map(|part| {
            let at = part.char_indices().last().filter(|(_, c)| ORNAMENTS.contains(*c)).map_or(part.len(), |(i, _)| i);
            let (text, sign) = part.split_at(at);
            [(text, attrs.clone()), (sign, ornament.clone())]
        });
        b.set_rich_text(spans.filter(|s| !s.0.is_empty()), &attrs, Shaping::Advanced, None);
        b.shape_until_scroll(&mut self.fonts, false);
        b
    }

    fn width(b: &Buffer) -> f32 {
        b.layout_runs().fold(0.0, |w, r| r.line_w.max(w))
    }

    /// Gemeinsame Größe aller Zeilen ohne feste Größe: so groß, dass die breiteste
    /// in die Breite und alle zusammen in die Höhe passen.
    fn auto_size(&mut self, lines: &[Line], area: Area) -> f32 {
        const PROBE: f32 = 100.0;
        let fixed: f32 = lines.iter().filter_map(|l| l.size_pt).map(|pt| pt * DOTS_PER_PT * LINE_HEIGHT).sum();
        let auto: Vec<&Line> = lines.iter().filter(|l| l.size_pt.is_none()).collect();
        let widest = auto.iter().map(|l| Self::width(&self.layout(l, PROBE))).fold(1.0, f32::max);
        let by_width = area.w as f32 / widest * PROBE;
        let by_height = (area.h as f32 - fixed) / (auto.len().max(1) as f32 * LINE_HEIGHT);
        // Knapp darunter bleiben, damit Rundungen nichts abschneiden.
        by_width.min(by_height) * 0.995
    }

    /// Zeichnet die Zeilen und liefert ihre Größen in Punkt und was nicht passt.
    fn text(&mut self, lines: &[Line], area: Area, page: &mut Bitmap) -> (Vec<f32>, Option<String>) {
        // Leere Zeilen davor und danach zählen nicht, dazwischen geben sie Abstand.
        let filled = |l: &Line| !l.text.trim().is_empty();
        let start = lines.iter().position(filled).unwrap_or(0);
        let used = start..lines.iter().rposition(filled).map_or(start, |i| i + 1);
        let auto = self.auto_size(&lines[used.clone()], area);
        let min = MIN_PT * DOTS_PER_PT;
        let mut problem = None;
        if auto < min && lines[used.clone()].iter().any(|l| l.size_pt.is_none()) {
            problem = Some("Der Text passt nicht: Zeile umbrechen oder feste Größen verkleinern".to_owned());
        }
        let px_of = |l: &Line| l.size_pt.map_or(auto.max(min), |pt| pt * DOTS_PER_PT);

        let mut dots = Vec::new();
        let mut top = 0.0;
        for (i, line) in lines.iter().enumerate().take(used.end).skip(used.start) {
            let px = px_of(line);
            let buffer = self.layout(line, px);
            let free = area.w as f32 - Self::width(&buffer);
            if free < 0.0 {
                problem.get_or_insert_with(|| format!("Zeile {} ist zu breit für das Etikett", i + 1));
            }
            let left = match line.side {
                Side::Left => 0.0,
                Side::Center => free / 2.0,
                Side::Right => free,
            };
            for run in buffer.layout_runs() {
                for glyph in run.glyphs {
                    let g = glyph.physical((left, top + run.line_y), 1.0);
                    self.glyphs.with_pixels(&mut self.fonts, g.cache_key, Color::rgb(0, 0, 0), |x, y, c| {
                        // Farbige Zeichen (Emojis) nur dort drucken, wo sie dunkel sind.
                        let light = (u32::from(c.r()) * 3 + u32::from(c.g()) * 6 + u32::from(c.b())) / 10;
                        if c.a() >= 128 && light < 160 {
                            dots.push((g.x + x, g.y + y));
                        }
                    });
                }
            }
            top += px * LINE_HEIGHT;
        }
        // Senkrecht nach der sichtbaren Schrift mitteln, nicht nach der Zeilenhöhe.
        let first = dots.iter().map(|d| d.1).min().unwrap_or(0);
        let last = dots.iter().map(|d| d.1).max().unwrap_or(0);
        let height = last - first + 1;
        if height > area.h as i32 {
            problem.get_or_insert_with(|| "Die Zeilen sind zusammen zu hoch für das Etikett".into());
        }
        let shift = (area.h as i32 - height) / 2 - first;
        for (x, y) in dots {
            let (x, y) = (x + area.x as i32, y + shift + area.y as i32);
            // Einzelne Buchstaben ragen etwas über ihre Breite hinaus, der freie Rand fängt das auf.
            if x >= 0 && y >= 0 && (x as usize) < page.w && (y as usize) < page.h {
                page.data[y as usize * page.w + x as usize] = 1;
            }
        }
        (lines.iter().map(|l| px_of(l) / DOTS_PER_PT).collect(), problem)
    }

    pub fn render(&mut self, d: &Design, label: &Label, picture: Option<&GrayImage>) -> Rendered {
        let (w, h) = label.size_dots(d.landscape);
        let mut page = Bitmap::new(w, h);
        let (ux, uy) = label.unreachable_mm(d.landscape);
        // Bei runden Etiketten zählt das größte Quadrat im Kreis.
        let round = if label.round { 0.147 * w.min(h) as f32 } else { 0.0 };
        let (mut mx, mut my) = (ux + MARGIN_MM, uy + MARGIN_MM);
        if d.frame {
            // Rundum gleicher Abstand zum Etikettenrand, damit die Linie dessen Form folgt.
            // Nur wo der Druckkopf nicht hinkommt, rückt sie auf allen Seiten weiter nach innen.
            let inset = MARGIN_MM.max(ux.max(uy) + FRAME_SAFE_MM);
            draw_frame(&mut page, inset * DOTS_PER_MM, label.round);
            mx = inset + FRAME_MM + FRAME_GAP_MM;
            my = mx;
        }
        let mx = (mx * DOTS_PER_MM + round) as usize;
        let my = (my * DOTS_PER_MM + round) as usize;
        let area = Area { x: mx, y: my, w: w.saturating_sub(2 * mx).max(8), h: h.saturating_sub(2 * my).max(8) };

        let has_text = d.has_text();
        let share = |n: usize| if has_text { n * usize::from(d.extra_percent.clamp(10, 90)) / 100 } else { n };
        // Quer: Bild links neben dem Text. Hoch: Bild über dem Text.
        let slot = if d.landscape { Area { w: share(area.w), ..area } } else { Area { h: share(area.h), ..area } };

        let mut problem = None;
        let used = match (d.extra, picture) {
            (Extra::Picture, Some(img)) => Some(draw_picture(img, d.photo, slot, &mut page)),
            (Extra::Picture, None) if !d.picture.is_empty() => {
                problem = Some("Das Bild ist nicht mehr vorhanden".to_owned());
                None
            }
            (Extra::Qr, _) if !d.qr.trim().is_empty() => {
                let used = draw_qr(d.qr.trim(), slot, &mut page);
                if used.is_none() {
                    problem = Some("Der QR-Code braucht mehr Platz: Anteil vergrößern oder Inhalt kürzen".to_owned());
                }
                used
            }
            _ => None,
        };

        let mut sizes_pt = Vec::new();
        if has_text {
            let gap = (GAP_MM * DOTS_PER_MM) as usize;
            let area = match used {
                Some((uw, _)) if d.landscape => {
                    // Bild an den linken Rand rücken, der Text bekommt den Rest.
                    let off = uw + gap;
                    Area { x: area.x + off, w: area.w.saturating_sub(off).max(8), ..area }
                }
                Some((_, uh)) => {
                    let off = uh + gap;
                    Area { y: area.y + off, h: area.h.saturating_sub(off).max(8), ..area }
                }
                None => area,
            };
            let (sizes, too_big) = self.text(&d.lines, area, &mut page);
            sizes_pt = sizes;
            problem = problem.or(too_big);
        }
        Rendered { page, sizes_pt, problem }
    }

    /// Schriftname in der eigenen Schrift, als Deckkraft je Bildpunkt.
    pub fn sample(&mut self, family: &str, w: usize, h: usize, px: f32) -> Vec<u8> {
        let mut out = vec![0; w * h];
        let line = Line { text: family.into(), font: family.into(), ..Line::default() };
        let buffer = self.layout(&line, px);
        let top = (h as f32 - px * LINE_HEIGHT) / 2.0;
        for run in buffer.layout_runs() {
            for glyph in run.glyphs {
                let g = glyph.physical((1.0, run.line_y + top), 1.0);
                self.glyphs.with_pixels(&mut self.fonts, g.cache_key, Color::rgb(0, 0, 0), |x, y, c| {
                    let (x, y) = (g.x + x, g.y + y);
                    if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
                        let p = &mut out[y as usize * w + x as usize];
                        *p = (*p).max(c.a());
                    }
                });
            }
        }
        out
    }
}

/// Zeichnet die Zierlinie mit runden Ecken, auf runden Etiketten als Kreis.
fn draw_frame(page: &mut Bitmap, inset: f32, round: bool) {
    let (cx, cy) = (page.w as f32 / 2.0, page.h as f32 / 2.0);
    let (hw, hh) = (cx - inset, cy - inset);
    let radius = if round { hw.min(hh) } else { FRAME_RADIUS_MM * DOTS_PER_MM };
    let width = FRAME_MM * DOTS_PER_MM;
    for y in 0..page.h {
        for x in 0..page.w {
            // Abstand zur Außenkante des abgerundeten Rechtecks, innen negativ.
            let dx = (x as f32 + 0.5 - cx).abs() - hw + radius;
            let dy = (y as f32 + 0.5 - cy).abs() - hh + radius;
            let edge = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
            if edge <= 0.0 && edge > -width {
                page.data[y * page.w + x] = 1;
            }
        }
    }
}

/// Zeichnet das Bild so groß wie möglich in den Bereich; liefert die belegte Größe.
fn draw_picture(img: &GrayImage, photo: bool, slot: Area, page: &mut Bitmap) -> (usize, usize) {
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    let scale = (slot.w as f32 / iw).min(slot.h as f32 / ih);
    let w = ((iw * scale) as usize).clamp(1, slot.w);
    let h = ((ih * scale) as usize).clamp(1, slot.h);
    let mut small = imageops::resize(img, w as u32, h as u32, imageops::FilterType::Triangle);
    if photo {
        imageops::dither(&mut small, &imageops::BiLevel);
    }
    let (x0, y0) = (slot.x + centered(slot.w, w), slot.y + centered(slot.h, h));
    for (x, y, Luma([v])) in small.enumerate_pixels() {
        if *v < 128 {
            page.data[(y0 + y as usize) * page.w + x0 + x as usize] = 1;
        }
    }
    // Das Bild steht mittig im Bereich, daher gilt für den Text dessen ganze Seite bis zum Bildrand.
    (centered(slot.w, w) + w, centered(slot.h, h) + h)
}

/// Zeichnet den QR-Code mit ganzen Druckpunkten je Modul, damit er lesbar bleibt.
fn draw_qr(content: &str, slot: Area, page: &mut Bitmap) -> Option<(usize, usize)> {
    let code = qrcode::QrCode::new(content.as_bytes()).ok()?;
    let n = code.width();
    // Zwei freie Module rundum, dazu kommt der Rand des Etiketts.
    let module = slot.w.min(slot.h) / (n + 4);
    if module < 2 {
        return None;
    }
    let size = n * module;
    let (dx, dy) = (centered(slot.w, size), centered(slot.h, size));
    for (i, color) in code.to_colors().into_iter().enumerate() {
        if color == qrcode::Color::Dark {
            for y in 0..module {
                let row = (slot.y + dy + i / n * module + y) * page.w;
                let x = row + slot.x + dx + i % n * module;
                page.data[x..x + module].fill(1);
            }
        }
    }
    Some((dx + size + 2 * module, dy + size + 2 * module))
}

fn centered(outer: usize, inner: usize) -> usize {
    outer.saturating_sub(inner) / 2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ink(p: &Bitmap) -> (usize, usize, usize, usize) {
        let (mut x0, mut y0, mut x1, mut y1) = (p.w, p.h, 0, 0);
        for i in (0..p.data.len()).filter(|&i| p.data[i] == 1) {
            let (x, y) = (i % p.w, i / p.w);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        (x0, y0, x1, y1)
    }

    fn lines(texts: &[&str]) -> Vec<Line> {
        texts.iter().map(|t| Line::default().with_text((*t).into())).collect()
    }

    #[test]
    fn text_fuellt_das_etikett_und_bleibt_drin() {
        let mut r = Renderer::new();
        for landscape in [true, false] {
            for text in [&["Büro"][..], &["Schrauben M4 × 20", "Edelstahl"], &["Eins", "", "Drei", "Vier", ""]] {
                let d = Design { lines: lines(text), landscape, ..Design::default() };
                let out = r.render(&d, &Label::DEFAULT, None);
                assert_eq!(out.problem, None);
                assert_eq!(out.sizes_pt.len(), text.len());
                let (x0, y0, x1, y1) = ink(&out.page);
                assert!(x0 >= 8 && y0 >= 8 && x1 < out.page.w - 8 && y1 < out.page.h - 8, "{text:?}: {x0} {y0} {x1} {y1}");
                assert!((x1 - x0) * 2 > out.page.w || (y1 - y0) * 2 > out.page.h, "{text:?}: zu klein");
            }
        }
    }

    /// Feste Zeilen behalten ihre Größe, die übrigen nutzen den restlichen Platz.
    #[test]
    fn zeilen_mit_eigener_groesse_und_ausrichtung() {
        let mut r = Renderer::new();
        let mut l = lines(&["A", "B"]);
        l[0].size_pt = Some(12.0);
        l[0].side = Side::Left;
        let d = Design { lines: l, ..Design::default() };
        let out = r.render(&d, &Label::DEFAULT, None);
        assert_eq!((out.sizes_pt[0].round(), out.problem), (12.0, None));
        assert!(out.sizes_pt[1] > 40.0);
        assert!(ink(&out.page).0 < 20, "erste Zeile steht nicht links");
    }

    #[test]
    fn zu_grosse_zeile_wird_genannt() {
        let mut l = lines(&["a", "Viel zu groß"]);
        l[1].size_pt = Some(60.0);
        let out = Renderer::new().render(&Design { lines: l, ..Design::default() }, &Label::DEFAULT, None);
        assert!(out.problem.is_some());
        let mut l = lines(&["Viel zu breit"]);
        l[0].size_pt = Some(40.0);
        let out = Renderer::new().render(&Design { lines: l, ..Design::default() }, &Label::DEFAULT, None);
        assert_eq!(out.problem.unwrap(), "Zeile 1 ist zu breit für das Etikett");
    }

    #[test]
    fn alte_etiketten_werden_uebernommen() {
        let old = r#"{"text":"Schrauben\nM4","font":"Georgia","bold":true,"heading":true,"side":"Left","size_pt":null,"landscape":false,"extra_percent":55}"#;
        let d: Design = serde_json::from_str(old).unwrap();
        assert_eq!(d.lines.len(), LINES);
        assert_eq!(d.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>()[..3], ["Schrauben", "M4", ""]);
        assert!(d.lines[..2].iter().all(|l| l.font == "Georgia" && l.bold && l.side == Side::Left));
        assert!(!d.landscape && d.extra_percent == 55);
        let again: Design = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert_eq!(again, d);
    }

    /// QR-Code und Text dürfen sich in keiner Ausrichtung berühren.
    #[test]
    fn qr_code_und_text_getrennt() {
        let mut r = Renderer::new();
        for landscape in [true, false] {
            let both = Design {
                extra: Extra::Qr,
                qr: "https://example.com".into(),
                lines: lines(&["Text"]),
                landscape,
                extra_percent: 55,
                ..Design::default()
            };
            let out = r.render(&both, &Label::DEFAULT, None);
            assert_eq!(out.problem, None);
            let only_text = Design { extra: Extra::None, ..both };
            assert!(r.render(&only_text, &Label::DEFAULT, None).sizes_pt[0] > out.sizes_pt[0]);
        }
    }

    #[test]
    fn langer_qr_code_wird_gemeldet() {
        let d = Design { extra: Extra::Qr, qr: "x".repeat(900), lines: lines(&["a"]), ..Design::default() };
        assert!(Renderer::new().render(&d, &Label::DEFAULT, None).problem.is_some());
    }

    /// Die Linie liegt am freien Rand, hat runde Ecken und Abstand zum Text.
    #[test]
    fn zierlinie_rundum_mit_abstand() {
        let mut r = Renderer::new();
        // 50 und 60 mm sind breiter als der Druckkopf: Die Linie muss trotzdem ganz gedruckt werden.
        let wide = Label { length_mm: 50, width_mm: 80, ..Label::DEFAULT };
        let wider = Label { length_mm: 60, width_mm: 80, ..Label::DEFAULT };
        for (label, side, landscape) in
            [(Label::DEFAULT, 12, true), (wide, 12, false), (wide, 12, true), (wider, 50, false), (wider, 50, true)]
        {
            let d = Design { lines: lines(&["Hallo"]), landscape, frame: true, ..Design::default() };
            let page = r.render(&d, &label, None).page;
            let at = |x: usize, y: usize| page.data[y * page.w + x];
            assert_eq!(ink(&page), (side, side, page.w - side - 1, page.h - side - 1), "ungleicher Abstand");
            let (ux, uy) = label.unreachable_mm(landscape);
            assert!(side as f32 >= ux.max(uy) * DOTS_PER_MM, "Linie wird abgeschnitten");
            assert_eq!(at(side, side), 0, "Ecke ist nicht rund");
            let (mid, inside) = (page.h / 2, side + 3);
            assert!((side..inside).all(|x| at(x, mid) == 1));
            for y in side + 28..page.h - side - 28 {
                assert!((inside..inside + 6).all(|x| at(x, y) == 0), "Text berührt die Linie");
            }
        }
    }

    #[test]
    fn leerzeilen_am_rand_aendern_nichts() {
        let mut r = Renderer::new();
        let mut page = |t: &[&str]| r.render(&Design { lines: lines(t), ..Design::default() }, &Label::DEFAULT, None).page;
        let plain = page(&["Eins", "Zwei"]);
        assert_eq!(plain, page(&["", "", "Eins", "Zwei", "", ""]));
        assert_ne!(plain, page(&["Eins", "", "Zwei"]));
    }

    /// Jedes Zierzeichen muss wirklich gedruckt werden, egal in welcher Schrift die Zeile steht.
    #[test]
    fn alle_zierzeichen_druckbar() {
        let mut r = Renderer::new();
        let mut seen: Vec<Bitmap> = Vec::new();
        for c in ORNAMENTS.chars() {
            let line = Line { font: "Georgia".into(), bold: true, ..Line::default() }.with_text(c.into());
            let page = r.render(&Design { lines: vec![line], ..Design::default() }, &Label::DEFAULT, None).page;
            assert!(page.data.iter().filter(|&&v| v == 1).count() > 300, "{c} fehlt");
            assert!(!seen.contains(&page), "{c} sieht aus wie ein anderes Zeichen (Kästchen?)");
            seen.push(page);
        }
    }

    #[test]
    fn bild_wird_gezeichnet() {
        let img = GrayImage::from_pixel(100, 50, Luma([0]));
        let d = Design { extra: Extra::Picture, picture: "x".into(), ..Design::default() };
        let out = Renderer::new().render(&d, &Label::DEFAULT, Some(&img));
        let (x0, _, x1, _) = ink(&out.page);
        assert_eq!((x0, x1), (12, 307));
    }
}
