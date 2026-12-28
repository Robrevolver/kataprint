#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Kataprint – Etiketten auf dem Katasymbol T50M Pro drucken.
//!
//! Zeilen tippen und gestalten, Format wählen, drucken. Der Text füllt das Etikett
//! von selbst, umgebrochen wird nur mit Enter. Bild oder QR-Code stehen daneben. Nichts muss von Hand platziert werden.

mod bitmap;
mod label;
mod printer;
mod protocol;
mod render;
mod store;
mod theme;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Color32, ColorImage, Id, Key, Modifiers, Rect, RichText, Sense, Stroke, TextureHandle, TextureOptions, Ui,
    Vec2, pos2, vec2,
};
use image::{DynamicImage, GrayImage, RgbaImage};

use bitmap::Bitmap;
use printer::{Event, Job, Status};
use render::{Design, Extra, Line, ORNAMENTS, Renderer, Side};
use store::Store;

const PRINT_KEY: Modifiers = Modifiers::CTRL;
const SAVE_EVERY: Duration = Duration::from_secs(2);
const FONT_ROW: Vec2 = vec2(270.0, 28.0);

fn main() -> eframe::Result {
    let demo = std::env::args().any(|a| a == "--demo");
    store::DEMO.store(demo, Ordering::Relaxed);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(if demo { "Kataprint (Demo ohne Drucker)" } else { "Kataprint" })
            // Die Titelleiste zeichnet Kataprint selbst.
            .with_decorations(false)
            .with_inner_size([980.0, 760.0])
            .with_min_inner_size([760.0, 600.0])
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
                    .expect("Icon ist ein gültiges PNG"),
            ),
        ..Default::default()
    };
    eframe::run_native(
        "kataprint",
        options,
        Box::new(move |cc| {
            theme::apply(&cc.egui_ctx);
            Ok(Box::new(App::new(&cc.egui_ctx, demo)))
        }),
    )
}

/// Fertig gesetztes Etikett samt Textur für die Anzeige.
struct Preview {
    design: Design,
    label: label::Label,
    out: render::Rendered,
    texture: TextureHandle,
}

struct App {
    renderer: Renderer,
    store: Store,
    saved: (Design, u8),
    saved_at: Instant,
    /// Geladenes Bild zum Dateinamen im Entwurf.
    picture: Option<(String, Option<GrayImage>)>,
    preview: Option<Preview>,
    thumbs: Vec<TextureHandle>,
    samples: HashMap<String, TextureHandle>,
    font_search: String,
    desktop: theme::Desktop,
    title: &'static str,
    /// Zeile, die gerade gestaltet wird.
    line: usize,

    jobs: Sender<Job>,
    events: Receiver<Event>,
    status: Result<Status, String>,
    /// Laufender Auftrag: aktuelles Etikett und Gesamtzahl.
    printing: Option<(u16, u16)>,
    cancel: Arc<AtomicBool>,
    copies: u16,
    /// Meldung und ob sie ein Fehler ist.
    message: Option<(String, bool)>,
    first_frame: bool,
}

impl App {
    fn new(ctx: &egui::Context, demo: bool) -> Self {
        let (jobs, events) = if demo { printer::demo(ctx.clone()) } else { printer::start(ctx.clone()) };
        let store = Store::load();
        let mut app = Self {
            renderer: Renderer::new(),
            saved: (store.design.clone(), store.density),
            saved_at: Instant::now(),
            store,
            picture: None,
            preview: None,
            thumbs: Vec::new(),
            samples: HashMap::new(),
            font_search: String::new(),
            desktop: theme::Desktop::new(ctx),
            title: if demo { "Kataprint (Demo)" } else { "Kataprint" },
            line: 0,
            jobs,
            events,
            status: Err("Drucker wird gesucht …".into()),
            printing: None,
            cancel: Arc::default(),
            copies: 1,
            message: None,
            first_frame: true,
        };
        app.make_thumbs(ctx);
        app
    }

    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Offline(why) => self.status = Err(why),
                Event::Online(status, roll) => {
                    self.status = Ok(status);
                    if let Some(roll) = roll.filter(|r| *r != self.store.label) {
                        self.store.label = roll;
                        self.store.save();
                        self.make_thumbs(ctx);
                    }
                }
                Event::Progress(n) => {
                    if let Some(p) = &mut self.printing {
                        p.0 = n;
                    }
                }
                Event::Done(result) => {
                    let count = self.printing.take().map_or(1, |p| p.1);
                    self.message = Some(match result {
                        Ok(()) if count == 1 => ("Gedruckt".into(), false),
                        Ok(()) => (format!("{count} Etiketten gedruckt"), false),
                        Err(e) => (e, true),
                    });
                }
            }
        }
    }

    fn load_picture(&mut self, name: &str) -> Option<&GrayImage> {
        if self.picture.as_ref().is_none_or(|p| p.0 != name) {
            self.picture = Some((name.into(), store::picture(name)));
        }
        self.picture.as_ref()?.1.as_ref()
    }

    /// Vorschau nur dann neu setzen, wenn sich etwas geändert hat.
    fn update_preview(&mut self, ctx: &egui::Context) {
        let (design, label) = (&self.store.design, self.store.label);
        if self.preview.as_ref().is_some_and(|p| p.design == *design && p.label == label) {
            return;
        }
        let design = design.clone();
        self.load_picture(&design.picture);
        let picture = self.picture.as_ref().and_then(|p| p.1.as_ref());
        let out = self.renderer.render(&design, &label, picture);
        let texture = texture(ctx, "vorschau", &out.page);
        self.preview = Some(Preview { design, label, out, texture });
    }

    fn make_thumbs(&mut self, ctx: &egui::Context) {
        self.thumbs = self
            .store
            .history
            .iter()
            .map(|d| {
                let picture = if d.extra == Extra::Picture { store::picture(&d.picture) } else { None };
                texture(ctx, "verlauf", &self.renderer.render(d, &self.store.label, picture.as_ref()).page)
            })
            .collect();
    }

    fn blocked(&self) -> Option<String> {
        match &self.status {
            Err(why) => Some(why.clone()),
            Ok(s) => s.error.map(Into::into),
        }
    }

    fn can_print(&self) -> bool {
        self.printing.is_none() && self.blocked().is_none() && !self.store.design.is_empty()
    }

    fn print(&mut self, ctx: &egui::Context) {
        self.update_preview(ctx);
        let Some(preview) = self.preview.as_ref().filter(|_| self.can_print()) else { return };
        self.cancel = Arc::default();
        let job = Job {
            page: preview.out.page.clone(),
            label: self.store.label,
            landscape: self.store.design.landscape,
            density: self.store.density,
            copies: self.copies,
            cancel: self.cancel.clone(),
        };
        if self.jobs.send(job).is_err() {
            self.message = Some(("Die Verbindung zum Drucker ist beendet. Bitte Kataprint neu starten.".into(), true));
            return;
        }
        self.printing = Some((1, self.copies));
        self.message = None;
        // Rückwärts, damit die Schrift der ersten Zeile vorne steht.
        for line in self.store.design.lines.clone().iter().rev() {
            self.store.use_font(&line.font);
        }
        self.store.remember(self.store.design.clone());
        self.store.save();
        self.make_thumbs(ctx);
        self.copies = 1;
        // Erste beschriebene Zeile markieren: Lostippen beginnt das nächste Etikett.
        let lines = &self.store.design.lines;
        self.line = lines.iter().position(|l| !l.text.trim().is_empty()).unwrap_or(0);
        focus_line(ctx, self.line, 0, lines[self.line].text.chars().count());
    }

    fn use_picture(&mut self, result: Result<(String, GrayImage), String>) {
        match result {
            Ok((name, img)) => {
                self.store.design.extra = Extra::Picture;
                self.store.design.picture.clone_from(&name);
                self.picture = Some((name, Some(img)));
                self.message = None;
            }
            Err(e) => self.message = Some((e, true)),
        }
    }

    /// Bilder per Strg+V oder Ziehen ins Fenster, Tastenkürzel.
    fn input(&mut self, ctx: &egui::Context) {
        let pasted = ctx.input(|i| {
            i.events.iter().find_map(|e| if let egui::Event::PasteImage(img) = e { Some(img.clone()) } else { None })
        });
        if let Some(img) = pasted {
            let bytes = img.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
            let img = RgbaImage::from_raw(img.width() as u32, img.height() as u32, bytes);
            self.use_picture(
                img.ok_or("Bild aus der Zwischenablage ist unlesbar".to_owned())
                    .and_then(|i| store::import(DynamicImage::ImageRgba8(i))),
            );
        }
        let dropped = ctx.input(|i| i.raw.dropped_files.iter().next().map(|f| f.path().to_path_buf()));
        if let Some(path) = dropped {
            self.use_picture(store::import_file(&path));
        }
        if ctx.input_mut(|i| i.consume_key(PRINT_KEY, Key::Enter)) {
            self.print(ctx);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::D)) {
            self.store.design.landscape ^= true;
        }
        self.line = self.line.min(self.store.design.lines.len() - 1);
        self.line_keys(ctx);
    }

    /// Eine noch unberührte Zeile übernimmt die Gestaltung der Zeile darüber.
    fn enter_line(&mut self, i: usize) {
        self.line = i;
        let lines = &mut self.store.design.lines;
        if i > 0 && lines[i] == Line::default() {
            lines[i] = lines[i - 1].with_text(String::new());
        }
    }

    /// Markierter Bereich einer Zeile, sonst zweimal die Stelle des Cursors.
    fn selection(&self, ctx: &egui::Context, i: usize) -> (usize, usize) {
        let count = self.store.design.lines[i].text.chars().count();
        let range = egui::text_edit::TextEditState::load(ctx, line_id(i)).and_then(|s| s.cursor.char_range());
        range.map_or((count, count), |r| {
            let (a, b) = (usize::from(r.primary.index), usize::from(r.secondary.index));
            (a.min(b).min(count), a.max(b).min(count))
        })
    }

    /// Setzt Text an die Stelle des Cursors in der gewählten Zeile.
    fn insert(&mut self, ctx: &egui::Context, text: &str) {
        let (from, to) = self.selection(ctx, self.line);
        let line = &mut self.store.design.lines[self.line].text;
        let before: String = line.chars().take(from).collect();
        let after: String = line.chars().skip(to).collect();
        *line = format!("{before}{text}{after}");
        let at = from + text.chars().count();
        focus_line(ctx, self.line, at, at);
    }

    /// Enter geht in die nächste Zeile oder teilt, Rücktaste am Zeilenanfang verbindet,
    /// Pfeile wechseln die Zeile.
    fn line_keys(&mut self, ctx: &egui::Context) {
        let i = self.line;
        if ctx.memory(|m| m.focused()) != Some(line_id(i)) {
            return;
        }
        let (from, to) = self.selection(ctx, i);
        let lines = &mut self.store.design.lines;
        let count = lines[i].text.chars().count();
        // Mehrzeiliges Einfügen behält seine Umbrüche.
        let pasted = ctx.input_mut(|input| {
            let at = input.events.iter().position(|e| matches!(e, egui::Event::Paste(t) if t.trim_end().contains('\n')))?;
            match input.events.remove(at) {
                egui::Event::Paste(text) => Some(text.trim_end().replace('\r', "")),
                _ => None,
            }
        });
        let enter = ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        if enter && from == count && lines.get(i + 1).is_none_or(|l| l.text.is_empty()) {
            // Darunter ist frei: einfach weitergehen.
            if i + 1 < lines.len() {
                self.enter_line(i + 1);
                focus_line(ctx, i + 1, 0, 0);
            }
        } else if let Some(insert) = pasted.or(enter.then(|| "\n".into())) {
            let before: String = lines[i].text.chars().take(from).collect();
            let after: String = lines[i].text.chars().skip(to).collect();
            let new: Vec<Line> =
                format!("{before}{insert}{after}").split('\n').map(|t| lines[i].with_text(t.into())).collect();
            let last = i + new.len() - 1;
            let end = new[new.len() - 1].text.chars().count() - (count - to);
            let mut all = lines.clone();
            all.splice(i..=i, new);
            // Platz schaffen, indem freie Zeilen am Ende wegfallen.
            while all.len() > lines.len() && all.last().is_some_and(|l| l.text.is_empty()) {
                all.pop();
            }
            if all.len() > lines.len() {
                self.message = Some((format!("Kein Platz: Das Etikett hat {} Zeilen", lines.len()), true));
                return;
            }
            // Wurden beim Kürzen eingefügte Leerzeilen am Ende entfernt, bleibt der Cursor in der letzten.
            self.line = last.min(all.len() - 1);
            *lines = all;
            self.message = None;
            focus_line(ctx, self.line, end, end);
        } else if i > 0 && to == 0 && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Backspace)) {
            let removed = lines.remove(i);
            // Die Zeilenzahl bleibt gleich, unten kommt eine freie nach.
            lines.push(Line::default());
            self.line = i - 1;
            let end = lines[i - 1].text.chars().count();
            lines[i - 1].text.push_str(&removed.text);
            focus_line(ctx, i - 1, end, end);
        } else {
            let up = i > 0 && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::ArrowUp));
            let down =
                i + 1 < lines.len() && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::ArrowDown));
            if up || down {
                self.enter_line(if up { i - 1 } else { i + 1 });
                let at = from.min(self.store.design.lines[self.line].text.chars().count());
                focus_line(ctx, self.line, at, at);
            }
        }
    }

    /// Ein Eingabefeld je Zeile. Die angeklickte Zeile wird darunter gestaltet.
    fn line_list(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            heading(ui, "Zeilen");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Leeren").on_hover_text("Alle Texte löschen, die Gestaltung bleibt").clicked() {
                    self.store.design.lines.iter_mut().for_each(|l| l.text.clear());
                    self.line = 0;
                    focus_line(ui.ctx(), 0, 0, 0);
                }
                self.ornaments(ui);
            });
        });
        let empty = !self.store.design.has_text();
        let mut entered = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            for (i, line) in self.store.design.lines.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    theme::square(ui);
                    if i == self.line {
                        ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::new(2.0, theme::BLACK);
                    }
                    ui.add_sized([12.0, 26.0], egui::Label::new((i + 1).to_string()));
                    let edit = egui::TextEdit::singleline(&mut line.text)
                        .id(line_id(i))
                        .hint_text(if empty && i == 0 { "Hier tippen, Enter für nächste Zeile" } else { "" })
                        .desired_width(f32::INFINITY);
                    let resp = ui.add(edit);
                    if self.first_frame && i == 0 {
                        resp.request_focus();
                    }
                    if resp.gained_focus() {
                        entered = Some(i);
                    }
                });
            }
        });
        if let Some(i) = entered {
            self.enter_line(i);
        }
    }

    /// Auswahl von Zierzeichen; bleibt offen, damit mehrere nacheinander gehen.
    fn ornaments(&mut self, ui: &mut Ui) {
        const ROW: usize = 9;
        const READY: [&str; 4] = ["★ ★ ★", "– ❦ –", "● ● ●", "❧ ☙"];
        let button = ui.button("★ Zierzeichen").on_hover_text("An der Stelle des Cursors einfügen");
        let mut chosen = None;
        egui::Popup::menu(&button).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            theme::square(ui);
            ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
            let signs: Vec<String> = ORNAMENTS.chars().map(Into::into).collect();
            for row in signs.chunks(ROW) {
                ui.horizontal(|ui| {
                    for sign in row {
                        if ui.add_sized([30.0, 28.0], egui::Button::new(RichText::new(sign).size(17.0))).clicked() {
                            chosen = Some(sign.clone());
                        }
                    }
                });
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                for text in READY {
                    if ui.button(text).clicked() {
                        chosen = Some(text.into());
                    }
                }
            });
        });
        if let Some(text) = chosen {
            self.insert(ui.ctx(), &text);
        }
    }

    fn editor(&mut self, ui: &mut Ui) {
        self.line_list(ui);

        ui.add_space(10.0);
        heading(ui, &format!("Zeile {} gestalten", self.line + 1));
        self.font_picker(ui);
        let used = self.preview.as_ref().and_then(|p| p.out.sizes_pt.get(self.line).copied()).unwrap_or(20.0);
        let line = &mut self.store.design.lines[self.line];
        let faces = self.renderer.families.get(&line.font).copied().unwrap_or_default();
        ui.horizontal(|ui| {
            let missing = "Diese Schrift hat dafür keinen eigenen Schnitt";
            ui.add_enabled_ui(faces.bold, |ui| {
                line.bold ^= theme::toggle(ui, "Fett".into(), line.bold && faces.bold)
                    .on_disabled_hover_text(missing)
                    .clicked();
            });
            ui.add_enabled_ui(faces.italic, |ui| {
                line.italic ^= theme::toggle(ui, "Kursiv".into(), line.italic && faces.italic)
                    .on_disabled_hover_text(missing)
                    .clicked();
            });
            ui.add_space(6.0);
            for (side, text) in [(Side::Left, "Links"), (Side::Center, "Mitte"), (Side::Right, "Rechts")] {
                if theme::toggle(ui, text.into(), line.side == side).clicked() {
                    line.side = side;
                }
            }
        });
        ui.horizontal(|ui| {
            if theme::toggle(ui, "Größe automatisch".into(), line.size_pt.is_none())
                .on_hover_text("So groß, wie das Etikett es zulässt. Alle automatischen Zeilen sind gleich groß.")
                .clicked()
            {
                line.size_pt = if line.size_pt.is_none() { Some(used.round()) } else { None };
            }
            let mut size = line.size_pt.unwrap_or(used);
            let drag = egui::DragValue::new(&mut size).range(4.0..=200.0).speed(0.3).max_decimals(0).suffix(" pt");
            if ui.add(drag).on_hover_text("Ziehen oder anklicken und eintippen").changed() {
                line.size_pt = Some(size);
            }
        });
        if ui.button("Für alle Zeilen übernehmen").clicked() {
            let style = self.store.design.lines[self.line].clone();
            for line in &mut self.store.design.lines {
                *line = style.with_text(std::mem::take(&mut line.text));
            }
        }
        let has_text = self.store.design.has_text();
        let d = &mut self.store.design;

        ui.add_space(10.0);
        heading(ui, "Dazu");
        ui.horizontal(|ui| {
            for (extra, text) in [(Extra::None, "Nichts"), (Extra::Picture, "Bild"), (Extra::Qr, "QR-Code")] {
                if theme::toggle(ui, text.into(), d.extra == extra).clicked() {
                    d.extra = extra;
                }
            }
        });
        let mut open = false;
        match d.extra {
            Extra::None => {}
            Extra::Picture => {
                ui.horizontal(|ui| {
                    open = ui.button("Bild öffnen …").clicked();
                    theme::square(ui);
                    ui.checkbox(&mut d.photo, "Foto").on_hover_text("Graustufen als Punktmuster. Für Logos ausschalten.");
                });
                ui.label(RichText::new("Oder ein Bild ins Fenster ziehen oder mit Strg+V einfügen.").small());
            }
            Extra::Qr => {
                ui.scope(|ui| {
                    theme::square(ui);
                    ui.add(
                        egui::TextEdit::singleline(&mut d.qr)
                            .hint_text("Adresse oder Text für den QR-Code")
                            .desired_width(f32::INFINITY),
                    );
                });
            }
        }
        if d.extra != Extra::None && has_text {
            ui.horizontal(|ui| {
                ui.label("Anteil");
                theme::slider(ui, &mut d.extra_percent, 20..=80, " %");
            });
        }
        if open
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("Bilder", &["png", "jpg", "jpeg", "gif", "bmp", "webp", "tif", "tiff"])
                .pick_file()
        {
            self.use_picture(store::import_file(&path));
        }

        ui.scope(|ui| {
            theme::square(ui);
            ui.checkbox(&mut self.store.design.frame, "Zierlinie").on_hover_text("Feiner Rahmen mit runden Ecken");
        });

        ui.add_space(10.0);
        heading(ui, "Druckstärke");
        ui.horizontal(|ui| {
            theme::slider(ui, &mut self.store.density, 1..=9, "").on_hover_text("Höher druckt dunkler. Normal ist 4.");
        });
    }

    fn font_picker(&mut self, ui: &mut Ui) {
        ui.scope(|ui| {
            let button = theme::popup_button(ui, &self.store.design.lines[self.line].font);
            #[cfg(test)]
            ui.data_mut(|d| d.insert_temp(Id::unique("schriftfeld"), button.rect));
            let popup = egui::Popup::menu(&button).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
            if button.clicked() {
                self.font_search.clear();
            }
            popup.show(|ui| self.font_list(ui, button.clicked()));
        });
    }

    fn font_list(&mut self, ui: &mut Ui, opened: bool) {
        ui.set_width(FONT_ROW.x + 20.0);
        let search = ui.add(
            egui::TextEdit::singleline(&mut self.font_search).hint_text("Schrift suchen …").desired_width(f32::INFINITY),
        );
        if opened {
            search.request_focus();
        }
        let query = self.font_search.to_lowercase();
        let mut names: Vec<String> = Vec::new();
        if query.is_empty() {
            // Zuletzt benutzte zuerst.
            names.extend(self.store.fonts.iter().filter(|f| self.renderer.families.contains_key(*f)).cloned());
        }
        let recent = names.len();
        names.extend(self.renderer.families.keys().filter(|f| f.to_lowercase().contains(&query)).cloned());
        if names.is_empty() {
            ui.label("Keine Schrift mit diesem Namen");
        }
        let enter = !query.is_empty() && ui.input(|i| i.key_pressed(Key::Enter));
        let mut chosen = names.first().filter(|_| enter).cloned();
        egui::ScrollArea::vertical().max_height(380.0).auto_shrink([false, true]).show_rows(
            ui,
            FONT_ROW.y,
            names.len(),
            |ui, rows| {
                for i in rows {
                    let name = &names[i];
                    let (rect, resp) = ui.allocate_exact_size(FONT_ROW, Sense::click());
                    let tint = if resp.hovered() { theme::WHITE } else { theme::BLACK };
                    if resp.hovered() {
                        ui.painter().rect_filled(rect, 0, theme::BLACK);
                    } else if *name == self.store.design.lines[self.line].font {
                        ui.painter().rect_filled(rect, 0, theme::MARK);
                    }
                    let tex = self.sample(ui.ctx(), name);
                    ui.painter().image(tex, rect.shrink2(vec2(6.0, 0.0)), full_uv(), tint);
                    if i + 1 == recent {
                        ui.painter().hline(rect.x_range(), rect.bottom() + 3.0, theme::LINE);
                    }
                    if resp.on_hover_text(name).clicked() {
                        chosen = Some(name.clone());
                    }
                }
            },
        );
        if let Some(name) = chosen {
            self.store.design.lines[self.line].font = name;
            egui::Popup::close_all(ui.ctx());
        }
    }

    /// Schriftname in der eigenen Schrift, beim ersten Anzeigen erzeugt.
    fn sample(&mut self, ctx: &egui::Context, name: &str) -> egui::TextureId {
        if let Some(t) = self.samples.get(name) {
            return t.id();
        }
        let scale = ctx.pixels_per_point();
        let (w, h) = (((FONT_ROW.x - 12.0) * scale) as usize, (FONT_ROW.y * scale) as usize);
        let alpha = self.renderer.sample(name, w, h, 17.0 * scale);
        let pixels = alpha.into_iter().map(Color32::from_white_alpha).collect();
        let tex = ctx.load_texture(name, ColorImage::new([w, h], pixels), TextureOptions::LINEAR);
        let id = tex.id();
        self.samples.insert(name.into(), tex);
        id
    }

    fn format_row(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let d = &mut self.store.design;
            for (landscape, text) in [(true, "Querformat"), (false, "Hochformat")] {
                let resp = theme::toggle(ui, text.into(), d.landscape == landscape);
                if resp.on_hover_text("Umschalten mit Strg+D").clicked() {
                    d.landscape = landscape;
                }
            }
            let (w, h) = self.store.label.size_mm(d.landscape);
            let note = if self.status.is_ok() { "" } else { " (zuletzt benutzt)" };
            ui.label(format!("Etikett {w} × {h} mm{note}"));
        });
    }

    /// Das Etikett liegt auf dem Schreibtisch.
    fn stage(&mut self, ui: &mut Ui) {
        let area = ui.max_rect();
        self.desktop.paint(ui, area);
        let Some(p) = &self.preview else { return };
        let dots = vec2(p.out.page.w as f32, p.out.page.h as f32);
        let room = area.shrink(24.0).size();
        let rect = Rect::from_center_size(area.center(), dots * (room.x / dots.x).min(room.y / dots.y));
        let radius = if p.label.round { rect.width().min(rect.height()) / 2.0 } else { 6.0 };
        let painter = ui.painter();
        painter.rect_filled(rect.translate(vec2(3.0, 3.0)), radius, theme::BLACK);
        painter.rect_filled(rect, radius, theme::WHITE);
        painter.image(p.texture.id(), rect, full_uv(), Color32::WHITE);
        painter.rect_stroke(rect, radius, theme::LINE, egui::StrokeKind::Outside);
    }

    fn print_row(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.set_min_height(42.0);
            if let Some((n, total)) = self.printing {
                if ui.button("Abbrechen").clicked() {
                    self.cancel.store(true, Ordering::Relaxed);
                }
                ui.label(format!("Etikett {n} von {total} wird gedruckt …"));
                return;
            }
            ui.label("Anzahl");
            ui.scope(|ui| {
                theme::square(ui);
                ui.add(egui::DragValue::new(&mut self.copies).range(1..=500).speed(0.1));
            });
            let hint = self.blocked().unwrap_or_else(|| "Erst etwas eingeben".into());
            let print = ui
                .add_enabled_ui(self.can_print(), |ui| {
                    theme::default_button(ui, "Drucken").on_hover_text("Strg+Enter").on_disabled_hover_text(hint)
                })
                .inner;
            if print.clicked() {
                self.print(ui.ctx());
            }
        });
        // Feste Höhe, damit beim Tippen nichts springt.
        let problem = self.preview.as_ref().and_then(|p| p.out.problem.as_deref());
        match (problem, &self.message) {
            (Some(text), _) => theme::alert(ui, text),
            (None, Some((text, true))) => theme::alert(ui, text),
            (None, Some((text, false))) => _ = ui.label(text),
            (None, None) => _ = ui.label(" "),
        }
    }

    fn history(&mut self, ui: &mut Ui) {
        if self.thumbs.is_empty() {
            return;
        }
        ui.label("Zuletzt gedruckt").on_hover_text("Anklicken zum Übernehmen, Rechtsklick zum Entfernen");
        let mut remove = None;
        egui::ScrollArea::horizontal().show(ui, |ui| {
            ui.horizontal(|ui| {
                for (i, tex) in self.thumbs.iter().enumerate() {
                    let size = tex.resolution_vec2() * (80.0 / tex.resolution_vec2().y);
                    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
                    ui.painter().image(tex.id(), rect, full_uv(), Color32::WHITE);
                    let line = if resp.hovered() { Stroke::new(3.0, theme::BLACK) } else { theme::LINE };
                    ui.painter().rect_stroke(rect, 0, line, egui::StrokeKind::Inside);
                    if resp.clicked() {
                        self.store.design = self.store.history[i].clone();
                        self.line = 0;
                    }
                    resp.context_menu(|ui| {
                        if ui.button("Aus dem Verlauf entfernen").clicked() {
                            remove = Some(i);
                            ui.close();
                        }
                    });
                }
            });
        });
        if let Some(i) = remove {
            self.store.history.remove(i);
            drop(self.thumbs.remove(i));
            self.store.save();
        }
    }

    fn status_bar(&self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let (ready, text) = match &self.status {
                Err(why) => (false, why.clone()),
                Ok(Status { error: Some(e), .. }) => (false, (*e).into()),
                Ok(Status { warning: Some(w), .. }) => (true, format!("Bereit – {w}")),
                Ok(_) => (true, "Drucker bereit".into()),
            };
            // Ausgefüllt heißt bereit.
            let (rect, _) = ui.allocate_exact_size(vec2(11.0, 11.0), Sense::hover());
            let fill = if ready { theme::BLACK } else { theme::WHITE };
            ui.painter().circle(rect.center(), 4.5, fill, theme::LINE);
            ui.label(text);
        });
    }

    fn save_if_needed(&mut self, ctx: &egui::Context) {
        if self.saved.0 == self.store.design && self.saved.1 == self.store.density {
            return;
        }
        if self.saved_at.elapsed() >= SAVE_EVERY {
            self.store.save();
            self.saved = (self.store.design.clone(), self.store.density);
            self.saved_at = Instant::now();
        } else {
            ctx.request_repaint_after(SAVE_EVERY);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.store.save();
    }
}

impl App {
    fn draw(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.receive(&ctx);
        self.input(&ctx);
        let white = |x, y| egui::Frame::new().fill(theme::WHITE).inner_margin(egui::Margin::symmetric(x, y));
        egui::Panel::top("titel").frame(white(0, 0)).show_separator_line(false).show(ui, |ui| {
            theme::title_bar(ui, self.title);
        });
        egui::Panel::bottom("status").frame(white(16, 0)).show(ui, |ui| self.status_bar(ui));
        egui::Panel::left("eingabe").frame(white(16, 12)).resizable(false).exact_size(388.0).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| self.editor(ui));
        });
        self.update_preview(&ctx);
        egui::Panel::top("format").frame(white(16, 8)).show(ui, |ui| self.format_row(ui));
        egui::Panel::bottom("druck").frame(white(16, 8)).show(ui, |ui| {
            self.print_row(ui);
            self.history(ui);
        });
        egui::CentralPanel::no_frame().show(ui, |ui| self.stage(ui));
        theme::grow_box(ui, ctx.content_rect().max);
        theme::window_edges(&ctx);
        self.first_frame = false;
        self.save_if_needed(&ctx);
    }
}

fn heading(ui: &mut Ui, text: &str) {
    ui.heading(text);
}

fn full_uv() -> Rect {
    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))
}

/// Schwarze Punkte auf durchsichtigem Grund.
fn texture(ctx: &egui::Context, name: &str, page: &Bitmap) -> TextureHandle {
    let pixels = page.data.iter().map(|&v| if v == 0 { Color32::TRANSPARENT } else { Color32::BLACK }).collect();
    ctx.load_texture(name, ColorImage::new([page.w, page.h], pixels), TextureOptions::LINEAR)
}

fn line_id(i: usize) -> Id {
    Id::unique(("etikett-zeile", i))
}

/// Setzt den Cursor in eine Zeile und markiert von `from` bis `to`.
fn focus_line(ctx: &egui::Context, i: usize, from: usize, to: usize) {
    use egui::text::{CCursor, CCursorRange};
    let id = line_id(i);
    let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(from), CCursor::new(to))));
    state.store(ctx, id);
    ctx.memory_mut(|m| m.request_focus(id));
}

#[cfg(test)]
mod tests {
    use super::*;
    use render::LINES;

    fn step(ctx: &egui::Context, app: &mut App, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 680.0))),
            events,
            ..Default::default()
        };
        // Zweites Bild ohne Eingabe, damit Folgen der Eingabe sichtbar werden.
        for input in [input.clone(), egui::RawInput { events: Vec::new(), ..input }] {
            ctx.run_ui(input, |ui| app.draw(ui)).textures_delta.clear();
        }
    }

    fn key(key: Key, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    fn demo_app(ctx: &egui::Context) -> App {
        store::DEMO.store(true, Ordering::Relaxed);
        theme::apply(ctx);
        let mut app = App::new(ctx, true);
        app.store = Store::default();
        app.thumbs.clear();
        step(ctx, &mut app, vec![]);
        app
    }

    #[test]
    fn schrift_suchen_und_mit_enter_waehlen() {
        let ctx = egui::Context::default();
        let mut app = demo_app(&ctx);
        let pos = ctx.data(|d| d.get_temp::<Rect>(Id::unique("schriftfeld"))).unwrap().center();
        let click = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        step(&ctx, &mut app, vec![egui::Event::PointerMoved(pos)]);
        step(&ctx, &mut app, vec![click(true)]);
        step(&ctx, &mut app, vec![click(false)]);
        assert!(egui::Popup::is_any_open(&ctx));
        assert!(app.samples.len() > 5, "Schriftproben fehlen");
        step(&ctx, &mut app, vec![egui::Event::Text("georgia".into())]);
        step(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(app.store.design.lines[0].font, "Georgia");
        assert!(!egui::Popup::is_any_open(&ctx));
        assert_eq!(app.store.design.lines[0].text, "");
    }

    fn texts(app: &App) -> Vec<&str> {
        let lines = &app.store.design.lines;
        assert_eq!(lines.len(), LINES);
        let used = lines.iter().rposition(|l| !l.text.is_empty()).map_or(0, |i| i + 1);
        lines[..used].iter().map(|l| l.text.as_str()).collect()
    }

    #[test]
    fn zeilen_umbrechen_verbinden_einfuegen() {
        let ctx = egui::Context::default();
        let mut app = demo_app(&ctx);
        let text = |t: &str| egui::Event::Text(t.into());
        app.store.design.lines[0].bold = true;
        step(&ctx, &mut app, vec![text("Schrauben")]);
        step(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)]);
        step(&ctx, &mut app, vec![text("M4")]);
        assert_eq!((texts(&app), app.line), (vec!["Schrauben", "M4"], 1));
        assert!(app.store.design.lines[1].bold, "neue Zeile übernimmt die Gestaltung");

        // Pfeil hoch behält die Spalte, Enter teilt dort.
        step(&ctx, &mut app, vec![key(Key::ArrowUp, Modifiers::NONE)]);
        assert_eq!(app.line, 0);
        step(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!((texts(&app), app.line), (vec!["Sc", "hrauben", "M4"], 1));
        // Rücktaste am Anfang verbindet wieder, der Cursor steht an der Nahtstelle.
        step(&ctx, &mut app, vec![key(Key::Backspace, Modifiers::NONE)]);
        step(&ctx, &mut app, vec![text("-")]);
        assert_eq!((texts(&app), app.line), (vec!["Sc-hrauben", "M4"], 0));

        step(&ctx, &mut app, vec![key(Key::ArrowDown, Modifiers::NONE)]);
        step(&ctx, &mut app, vec![egui::Event::Paste("a\r\nb\r\n".into())]);
        assert_eq!((texts(&app).len(), app.line), (3, 2));

        // Enter überspringt freie Zeilen, so entstehen Leerzeilen.
        for _ in 0..2 {
            step(&ctx, &mut app, vec![key(Key::Enter, Modifiers::NONE)]);
        }
        step(&ctx, &mut app, vec![text("Ende")]);
        assert_eq!((texts(&app)[3..].to_vec(), app.line), (vec!["", "Ende"], 4));

        app.insert(&ctx, "★");
        step(&ctx, &mut app, vec![text("!")]);
        assert_eq!(texts(&app)[4], "Ende★!");

        // Mehr als acht Zeilen: ablehnen statt Text zu verlieren.
        let before = app.store.design.clone();
        step(&ctx, &mut app, vec![egui::Event::Paste("1\n2\n3\n4\n5".into())]);
        assert_eq!(app.store.design, before);
        assert!(app.message.as_ref().is_some_and(|m| m.1));
    }

    /// Tippen, drehen, drucken, lostippen: ohne einen einzigen Mausklick.
    #[test]
    fn bedienung_nur_mit_tastatur() {
        let ctx = egui::Context::default();
        let mut app = demo_app(&ctx);
        assert!(!app.can_print(), "leeres Etikett");
        step(&ctx, &mut app, vec![egui::Event::Text("Büro".into())]);
        assert_eq!(app.store.design.lines[0].text, "Büro");
        assert!(app.can_print());

        step(&ctx, &mut app, vec![key(Key::D, Modifiers::CTRL)]);
        let page = &app.preview.as_ref().unwrap().out.page;
        assert_eq!((page.w, page.h), (240, 320));

        step(&ctx, &mut app, vec![key(Key::Enter, Modifiers::CTRL)]);
        assert_eq!(app.printing, Some((1, 1)));
        assert_eq!(app.store.history.len(), 1);
        assert_eq!(app.store.design.lines[0].text, "Büro", "Strg+Enter darf keine neue Zeile einfügen");

        step(&ctx, &mut app, vec![egui::Event::Text("Keller".into())]);
        assert_eq!(app.store.design.lines[0].text, "Keller");

        std::thread::sleep(Duration::from_millis(1000));
        step(&ctx, &mut app, vec![]);
        assert_eq!(app.message, Some(("Gedruckt".into(), false)));
    }
}
