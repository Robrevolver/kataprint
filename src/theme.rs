//! Optik der frühen Macintosh-Systeme: schwarz auf weiß, Titelleiste mit
//! Streifen, Schließfeld links, graues Schreibtischmuster.

use std::ops::RangeInclusive;
use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, ColorImage, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Id,
    Rect, Response, RichText, Sense, Shadow, Stroke, StrokeKind, TextStyle, TextureHandle, TextureOptions, Ui, Vec2,
    ViewportCommand, pos2, vec2,
};
use egui::viewport::ResizeDirection;

pub const BLACK: Color32 = Color32::BLACK;
pub const WHITE: Color32 = Color32::WHITE;
/// Gesperrte Knöpfe und Nebensächliches.
pub const GREY: Color32 = Color32::from_rgb(0x77, 0x77, 0x77);
/// Markierter Text und gewählter Eintrag.
pub const MARK: Color32 = Color32::from_rgb(0xCC, 0xCC, 0xCC);
pub const LINE: Stroke = Stroke { width: 1.0, color: BLACK };

const ROUND: CornerRadius = CornerRadius::same(6);
const TITLE_HEIGHT: f32 = 24.0;
/// So nah am Fensterrand lässt sich die Größe ändern.
const EDGE: f32 = 5.0;

pub fn apply(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let chicago = FontData::from_static(include_bytes!("../assets/fonts/ChicagoFLF.ttf"));
    fonts.font_data.insert("Chicago".into(), Arc::new(chicago));
    // Fehlende Zeichen kommen weiterhin aus den mitgelieferten Schriften.
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "Chicago".into());
    // Zierzeichen in den Eingabefeldern: Symbolschrift von Windows.
    if let Ok(data) = std::fs::read("C:/Windows/Fonts/seguisym.ttf") {
        fonts.font_data.insert("Symbole".into(), Arc::new(FontData::from_owned(data)));
        fonts.families.entry(FontFamily::Proportional).or_default().insert(1, "Symbole".into());
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Light);

    ctx.all_styles_mut(|s| {
        for (style, size) in
            [(TextStyle::Body, 14.0), (TextStyle::Button, 14.0), (TextStyle::Small, 12.0), (TextStyle::Heading, 15.0)]
        {
            s.text_styles.insert(style, FontId::proportional(size));
        }
        s.animation_time = 0.0;
        s.spacing.button_padding = vec2(10.0, 4.0);
        s.spacing.item_spacing = vec2(8.0, 7.0);
        s.spacing.interact_size.y = 26.0;
        s.spacing.scroll = egui::style::ScrollStyle::solid();
        s.spacing.scroll.foreground_color = true;

        let v = &mut s.visuals;
        *v = egui::Visuals::light();
        v.panel_fill = WHITE;
        v.window_fill = WHITE;
        v.extreme_bg_color = WHITE;
        v.faint_bg_color = WHITE;
        v.window_stroke = LINE;
        v.window_corner_radius = CornerRadius::ZERO;
        v.menu_corner_radius = CornerRadius::ZERO;
        let shadow = Shadow { offset: [2, 2], blur: 0, spread: 0, color: BLACK };
        v.window_shadow = shadow;
        v.popup_shadow = shadow;
        v.selection.bg_fill = MARK;
        v.selection.stroke = Stroke::new(2.0, BLACK);
        v.weak_text_color = Some(GREY);

        let w = &mut v.widgets;
        w.noninteractive.bg_stroke = LINE;
        w.noninteractive.fg_stroke = LINE;
        w.noninteractive.corner_radius = CornerRadius::ZERO;
        colors(w, WHITE, BLACK);
    });
}

/// Ruhefarben; gedrückt wird umgekehrt.
fn colors(w: &mut egui::style::Widgets, fill: Color32, text: Color32) {
    for (state, fill, text) in [
        (&mut w.inactive, fill, text),
        (&mut w.hovered, fill, text),
        (&mut w.open, fill, text),
        (&mut w.active, text, fill),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = LINE;
        state.fg_stroke = Stroke::new(1.0, text);
        state.corner_radius = ROUND;
        state.expansion = 0.0;
    }
}

/// Eckige Rahmen für Eingabefelder, Auswahl und Ankreuzfelder.
pub fn square(ui: &mut Ui) {
    let w = &mut ui.visuals_mut().widgets;
    colors(w, WHITE, BLACK);
    for state in [&mut w.inactive, &mut w.hovered, &mut w.open, &mut w.active] {
        state.corner_radius = CornerRadius::ZERO;
        state.bg_fill = WHITE;
        state.weak_bg_fill = WHITE;
        state.fg_stroke = Stroke::new(1.0, BLACK);
    }
}

/// Umschalter: an ist schwarz, aus ist weiß.
pub fn toggle(ui: &mut Ui, text: RichText, on: bool) -> Response {
    ui.scope(|ui| {
        if on {
            colors(&mut ui.visuals_mut().widgets, BLACK, WHITE);
        }
        ui.button(text)
    })
    .inner
}

/// Hauptknopf mit dem dicken Rahmen.
pub fn default_button(ui: &mut Ui, text: &str) -> Response {
    egui::Frame::new()
        .inner_margin(5)
        .show(ui, |ui| {
            ui.spacing_mut().button_padding = vec2(30.0, 6.0);
            let resp = ui.button(text);
            let color = if resp.enabled() { BLACK } else { GREY };
            ui.painter().rect_stroke(resp.rect.expand(2.0), 9, Stroke::new(3.0, color), StrokeKind::Outside);
            resp
        })
        .inner
}

/// Auswahlfeld mit hartem Schatten.
pub fn popup_button(ui: &mut Ui, text: &str) -> Response {
    ui.scope(|ui| {
        square(ui);
        let size = vec2(ui.available_width() - 2.0, 26.0);
        let shadow = ui.painter().add(egui::Shape::Noop);
        let resp = ui.add_sized(size, egui::Button::new(text));
        ui.painter().set(shadow, egui::Shape::rect_filled(resp.rect.translate(vec2(2.0, 2.0)), 0, BLACK));
        let tip = resp.rect.right_center() - vec2(16.0, -3.0);
        let triangle = vec![tip, tip + vec2(-5.0, -6.0), tip + vec2(5.0, -6.0)];
        ui.painter().add(egui::Shape::convex_polygon(triangle, BLACK, Stroke::NONE));
        resp
    })
    .inner
}

/// Schieberegler: Schiene mit weißem Griff, daneben der Wert.
pub fn slider(ui: &mut Ui, value: &mut u8, range: RangeInclusive<u8>, suffix: &str) -> Response {
    let (lo, hi) = (f32::from(*range.start()), f32::from(*range.end()));
    let (rect, resp) = ui.allocate_exact_size(vec2(170.0, 20.0), Sense::click_and_drag());
    let rail = rect.shrink2(vec2(6.0, 0.0));
    if let Some(p) = resp.interact_pointer_pos() {
        let t = ((p.x - rail.left()) / rail.width()).clamp(0.0, 1.0);
        *value = (lo + t * (hi - lo)).round() as u8;
    }
    let x = rail.left() + (f32::from(*value) - lo) / (hi - lo) * rail.width();
    let line = Rect::from_center_size(rect.center(), vec2(rect.width(), 5.0));
    ui.painter().rect(line, 0, MARK, LINE, StrokeKind::Inside);
    let knob = Rect::from_center_size(pos2(x, rect.center().y), vec2(11.0, 18.0));
    let fill = if resp.dragged() { BLACK } else { WHITE };
    ui.painter().rect(knob, 0, fill, LINE, StrokeKind::Inside);
    ui.label(format!("{value}{suffix}"));
    resp
}

/// Hinweis weiß auf schwarz, damit er ohne Farbe auffällt.
pub fn alert(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(format!(" {text} ")).color(WHITE).background_color(BLACK));
}

/// Graues Schreibtischmuster aus einzelnen Punkten.
pub struct Desktop(TextureHandle);

impl Desktop {
    pub fn new(ctx: &egui::Context) -> Self {
        let image = ColorImage::new([2, 2], vec![BLACK, WHITE, WHITE, BLACK]);
        Self(ctx.load_texture("schreibtisch", image, TextureOptions::NEAREST_REPEAT))
    }

    pub fn paint(&self, ui: &Ui, rect: Rect) {
        // Ganze Bildpunkte je Musterpunkt, sonst flimmert es.
        let scale = ui.ctx().pixels_per_point();
        let dot = scale.round().max(1.0);
        let uv = Rect::from_min_size(pos2(0.0, 0.0), rect.size() * scale / (2.0 * dot));
        ui.painter().image(self.0.id(), rect, uv, WHITE);
    }
}

/// Titelleiste: Schließfeld links, Zoomfeld rechts, dazwischen Streifen zum Verschieben.
pub fn title_bar(ui: &mut Ui, title: &str) {
    let (rect, bar) = ui.allocate_exact_size(vec2(ui.available_width(), TITLE_HEIGHT), Sense::click_and_drag());
    let paint = ui.painter().clone();
    paint.rect_filled(rect, 0, WHITE);
    for i in 0..6 {
        let y = rect.top() + 6.5 + i as f32 * 2.0;
        paint.hline(rect.left() + 3.0..=rect.right() - 3.0, y, LINE);
    }
    paint.hline(rect.x_range(), rect.bottom() - 0.5, LINE);
    let text = paint.layout_no_wrap(title.into(), FontId::proportional(14.0), BLACK);
    paint.rect_filled(Rect::from_center_size(rect.center(), vec2(text.size().x + 16.0, TITLE_HEIGHT - 4.0)), 0, WHITE);
    paint.text(rect.center(), Align2::CENTER_CENTER, title, FontId::proportional(14.0), BLACK);

    let ctx = ui.ctx().clone();
    let field = |x: f32, name: &str, hint: &str| {
        let area = Rect::from_center_size(pos2(x, rect.center().y - 0.5), Vec2::splat(12.0));
        let resp = ui.interact(area.expand(3.0), ui.scope_id().with(name), Sense::click()).on_hover_text(hint);
        paint.rect_filled(area.expand2(vec2(2.0, 0.0)), 0, WHITE);
        let fill = if resp.is_pointer_button_down_on() { BLACK } else { WHITE };
        paint.rect(area, 0, fill, LINE, StrokeKind::Inside);
        if name == "zoom" {
            paint.rect_stroke(Rect::from_min_size(area.min, Vec2::splat(7.0)), 0, LINE, StrokeKind::Inside);
        }
        resp.clicked()
    };
    let close = field(rect.left() + 18.0, "close", "Schließen");
    let zoom = field(rect.right() - 18.0, "zoom", "Vergrößern oder zurück");
    if close {
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
    if zoom {
        let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!max));
    }
    if bar.double_clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
    } else if bar.drag_started() {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

/// Schwarzer Fensterrand, an dem sich die Größe ändern lässt.
pub fn window_edges(ctx: &egui::Context) {
    let rect = ctx.content_rect();
    let layer = egui::LayerId::new(egui::Order::Foreground, Id::unique("fensterrand"));
    ctx.layer_painter(layer).rect_stroke(rect, 0, LINE, StrokeKind::Inside);
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let Some(p) = ctx.pointer_hover_pos().filter(|_| !ctx.egui_is_using_pointer()) else { return };
    let (w, e) = (p.x < rect.left() + EDGE, p.x > rect.right() - EDGE);
    let (n, s) = (p.y < rect.top() + EDGE - 1.0, p.y > rect.bottom() - EDGE);
    let (direction, cursor) = match (n, s, w, e) {
        (true, _, true, _) => (ResizeDirection::NorthWest, CursorIcon::ResizeNwSe),
        (true, _, _, true) => (ResizeDirection::NorthEast, CursorIcon::ResizeNeSw),
        (_, true, true, _) => (ResizeDirection::SouthWest, CursorIcon::ResizeNeSw),
        (_, true, _, true) => (ResizeDirection::SouthEast, CursorIcon::ResizeNwSe),
        (true, ..) => (ResizeDirection::North, CursorIcon::ResizeVertical),
        (_, true, ..) => (ResizeDirection::South, CursorIcon::ResizeVertical),
        (_, _, true, _) => (ResizeDirection::West, CursorIcon::ResizeHorizontal),
        (_, _, _, true) => (ResizeDirection::East, CursorIcon::ResizeHorizontal),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
    }
}

/// Größenfeld unten rechts, wie bei jedem Mac-Fenster.
pub fn grow_box(ui: &Ui, corner: egui::Pos2) {
    let area = Rect::from_min_max(corner - Vec2::splat(17.0), corner);
    let p = ui.painter();
    p.rect(area, 0, WHITE, LINE, StrokeKind::Inside);
    p.rect_stroke(Rect::from_min_size(area.min + Vec2::splat(6.0), Vec2::splat(8.0)), 0, LINE, StrokeKind::Inside);
    p.rect(Rect::from_min_size(area.min + Vec2::splat(3.0), Vec2::splat(7.0)), 0, WHITE, LINE, StrokeKind::Inside);
}
