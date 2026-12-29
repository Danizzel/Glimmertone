//! Leiste am unteren Rand: Titel, Musiksteuerung, Vorschaubilder und Knöpfe. Sie erscheint, sobald sich die Maus bewegt.

use egui::{
    Align, Align2, Color32, FontId, Id, Layout, Painter, Pos2, Rect, Response, Role, ScrollArea, Sense,
    Shape, Stroke, StrokeKind, TextureHandle, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};

use super::{
    media::{Command, Controls},
    menu::{Action, Panel},
    title::Title,
};
use crate::{
    Mode, modes,
    overlay::{self, SEMIBOLD},
};

const HEIGHT: f32 = 92.0;
const MARGIN: f32 = 26.0;
/// Seite der Knöpfe.
const SIDE: f32 = 44.0;
const COVER: f32 = 62.0;
const GAP: f32 = 8.0;
const THUMB_WIDTH: std::ops::RangeInclusive<f32> = 56.0..=116.0;
/// Schmalere Leisten zeigen erst Titel und Interpret nicht mehr, dann auch das Cover.
const ROOM_FOR_TITLE: f32 = 1_250.0;
const ROOM_FOR_COVER: f32 = 760.0;

const FADE_IN: f32 = 0.12;
const FADE_OUT: f32 = 0.35;
/// So lange bleibt die Leiste, wenn die Maus ruht: über dem Bild, über der Leiste und mit offener Tafel.
const REST: [f32; 3] = [2.5, 5.0, 20.0];

pub const FILL: Color32 = Color32::from_rgba_premultiplied(17, 15, 18, 238);
const ON_ACCENT: Color32 = Color32::from_rgb(29, 16, 9);
const TEXT: Color32 = Color32::from_rgb(242, 239, 236);
const WEAK: Color32 = Color32::from_rgb(181, 174, 170);

/// Kleine Bilder der Modi, einmal mit dem Programm `bild` erzeugt.
const PICTURES: [(&str, &[u8]); modes::KEYED] = [
    ("ring", include_bytes!("../vorschau/ring.png")),
    ("spektrogramm", include_bytes!("../vorschau/spektrogramm.png")),
    ("wasserfall", include_bytes!("../vorschau/wasserfall.png")),
    ("stereofeld", include_bytes!("../vorschau/stereofeld.png")),
    ("vektorskop", include_bytes!("../vorschau/vektorskop.png")),
    ("wellenform", include_bytes!("../vorschau/wellenform.png")),
    ("partikel", include_bytes!("../vorschau/partikel.png")),
    ("kugel", include_bytes!("../vorschau/kugel.png")),
    ("figuren", include_bytes!("../vorschau/figuren.png")),
    ("feuerwerk", include_bytes!("../vorschau/feuerwerk.png")),
    ("cover", include_bytes!("../vorschau/cover.png")),
];

/// Vorschaubilder in der Reihenfolge der Modi.
pub fn thumbnails(context: &egui::Context, modes: &[Box<dyn Mode>]) -> Vec<TextureHandle> {
    let load = |id: &str| {
        let data = PICTURES.iter().find(|picture| picture.0 == id)?.1;
        let mut reader = png::Decoder::new(std::io::Cursor::new(data)).read_info().ok()?;
        let mut pixels = vec![0; reader.output_buffer_size()?];
        let info = reader.next_frame(&mut pixels).ok()?;
        let size = [info.width as usize, info.height as usize];
        let image = egui::ColorImage::from_rgb(size, &pixels[..info.buffer_size()]);
        Some(context.load_texture(id, image, egui::TextureOptions::LINEAR))
    };
    modes.iter().take(modes::KEYED).filter_map(|mode| load(mode.info().id)).collect()
}

/// Was die Leiste anzeigt.
pub struct Content<'a> {
    pub modes: &'a [Box<dyn Mode>],
    pub thumbnails: &'a [TextureHandle],
    pub current: usize,
    pub title: Option<&'a Title>,
    /// Fehlt, wenn kein Player angemeldet ist.
    pub controls: Option<Controls>,
    pub fullscreen: bool,
    /// Die Szene liegt auf dem Desktop und wird gerade angeordnet.
    pub desktop: bool,
}

#[derive(Default)]
pub struct Bar {
    panel: Option<Panel>,
    /// Sekunden seit der letzten Mausbewegung.
    still: f32,
    alpha: f32,
}

impl Bar {
    pub fn touched(&mut self) {
        self.still = 0.0;
    }

    pub fn panel(&self) -> Option<Panel> {
        self.panel
    }

    /// Öffnet die Tafel, oder schließt sie, wenn sie schon offen ist.
    pub fn toggle(&mut self, panel: Panel) {
        self.panel = (self.panel != Some(panel)).then_some(panel);
        self.touched();
    }

    pub fn close_panel(&mut self) {
        self.panel = None;
    }

    pub fn hide(&mut self) {
        *self = Self { still: f32::INFINITY, ..Self::default() };
    }

    /// Deckkraft, 0 heißt ausgeblendet.
    pub fn alpha(&self) -> f32 {
        self.alpha
    }

    pub fn is_visible(&self) -> bool {
        self.alpha > 0.0
    }

    /// Oberkante der Leiste in Punkten.
    pub fn top(context: &egui::Context) -> f32 {
        place(context).top()
    }

    pub fn advance(&mut self, dt: f32, context: &egui::Context) {
        let [picture, bar, panel] = REST;
        let limit = if context.egui_is_using_pointer() || context.text_edit_focused() {
            f32::INFINITY
        } else if self.panel.is_some() {
            panel
        } else if self.is_visible() && context.is_pointer_over_egui() {
            bar
        } else {
            picture
        };
        self.still += dt;
        let step = if self.still < limit { dt / FADE_IN } else { -dt / FADE_OUT };
        self.alpha = (self.alpha + step).clamp(0.0, 1.0);
        if self.alpha == 0.0 {
            self.panel = None;
        }
    }

    pub fn show(&mut self, context: &egui::Context, content: &Content) -> Vec<Action> {
        let mut actions = Vec::new();
        if !self.is_visible() {
            return actions;
        }
        let place = place(context);
        egui::Area::new(Id::unique("leiste")).fixed_pos(place.min).show(context, |ui| {
            ui.multiply_opacity(self.alpha);
            // Klicks zwischen den Knöpfen sollen nicht das Bild darunter treffen.
            let (place, _) = ui.allocate_exact_size(place.size(), Sense::click_and_drag());
            ui.painter().rect_filled(place, 18.0, FILL);
            let inner = place.shrink2(vec2((0.014 * place.width()).min(18.0), 0.0));
            let mut hint = None;

            let builder = UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center));
            let mut right = ui.new_child(builder);
            right.spacing_mut().item_spacing.x = GAP;
            self.buttons(&mut right, content, &mut actions, &mut hint);

            let builder = UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center));
            let mut left = ui.new_child(builder);
            left.spacing_mut().item_spacing.x = GAP;
            music(&mut left, content, place.width(), &mut actions, &mut hint);

            let from =
                if content.controls.is_some() { left.min_rect().right() + 2.0 * GAP } else { inner.left() };
            let between = Rect::from_min_max(
                pos2(from, inner.top()),
                pos2(right.min_rect().left() - 2.0 * GAP, inner.bottom()),
            );
            strip(ui, between, content, &mut actions, &mut hint);

            // Neben einer offenen Tafel braucht niemand die Namen der Knöpfe.
            let hint = hint.filter(|_| self.panel.is_none());
            if let Some((x, text)) = hint {
                bubble(ui.painter(), place, x, &text);
            }
        });
        actions
    }

    /// Rechte Seite, von rechts nach links.
    fn buttons(&mut self, ui: &mut Ui, content: &Content, actions: &mut Vec<Action>, hint: &mut Hint) {
        if content.desktop {
            if button(ui, "Fertig", "Esc", Look::Active, hint, check_icon).clicked() {
                actions.push(Action::DesktopDone);
            }
            if button(ui, "Zurück ins Fenster", "D", Look::Plain, hint, window_icon).clicked() {
                actions.push(Action::Desktop(false));
            }
        } else {
            let name = if content.fullscreen { "Vollbild verlassen" } else { "Vollbild" };
            if button(ui, name, "F", Look::Plain, hint, |p| fullscreen_icon(p, content.fullscreen)).clicked()
            {
                actions.push(Action::Fullscreen(!content.fullscreen));
            }
            if button(ui, "Szene auf den Desktop", "D", Look::Plain, hint, desktop_icon).clicked() {
                actions.push(Action::Desktop(true));
            }
        }
        let panels: [(Panel, &str, Icon); 3] = [
            (Panel::Settings, "", gear_icon),
            (Panel::Adjust, "M", sliders_icon),
            (Panel::Colors, "", drop_icon),
        ];
        for (panel, key, icon) in panels {
            let look = if self.panel == Some(panel) { Look::Active } else { Look::Plain };
            if button(ui, panel.name(), key, look, hint, icon).clicked() {
                self.toggle(panel);
            }
        }
    }
}

fn place(context: &egui::Context) -> Rect {
    let screen = context.content_rect();
    let margin = (0.02 * screen.width()).min(MARGIN);
    let bottom = screen.bottom() - margin;
    Rect::from_min_max(pos2(screen.left() + margin, bottom - HEIGHT), pos2(screen.right() - margin, bottom))
}

/// Name des Knopfs unter der Maus und wo er steht.
type Hint = Option<(f32, String)>;

fn music(ui: &mut Ui, content: &Content, room: f32, actions: &mut Vec<Action>, hint: &mut Hint) {
    let Some(controls) = content.controls else { return };
    if let Some(title) = content.title {
        if let Some(cover) = title.cover().filter(|_| room > ROOM_FOR_COVER) {
            let size = cover.resolution_vec2();
            let size = size * (COVER / size.max_elem().max(1.0));
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            picture(ui.painter(), cover, rect, 8, Color32::WHITE);
            ui.add_space(4.0);
        }
        if room > ROOM_FOR_TITLE {
            let width = (0.115 * room).clamp(120.0, 240.0);
            let line = |text: &str, font: FontId, color: Color32| {
                let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
                job.wrap = egui::text::TextWrapping::truncate_at_width(width);
                ui.painter().layout_job(job)
            };
            let song = title.song();
            let name = line(&song.title, FontId::new(15.5, SEMIBOLD.clone()), TEXT);
            let artist = line(&song.artist, FontId::proportional(14.0), WEAK);
            let height = name.size().y + artist.size().y + 1.0;
            let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
            let below = rect.left_top() + vec2(0.0, name.size().y + 1.0);
            ui.painter().galley(rect.left_top(), name, TEXT);
            ui.painter().galley(below, artist, WEAK);
        }
    }
    ui.spacing_mut().item_spacing.x = 2.0;
    let play = if controls.playing { "Pause" } else { "Weiter" };
    let icon = if controls.playing { pause_icon } else { play_icon };
    let buttons: [(&str, Icon, bool, Command); 3] = [
        ("Voriger Titel", previous_icon, controls.previous, Command::Previous),
        (play, icon, controls.toggle, Command::Toggle),
        ("Nächster Titel", next_icon, controls.next, Command::Next),
    ];
    for (name, icon, enabled, command) in buttons {
        let look = if enabled { Look::Bare } else { Look::Disabled };
        if button(ui, name, "", look, hint, icon).clicked() && enabled {
            actions.push(Action::Music(command));
        }
    }
}

/// Vorschaubilder der Modi. Passen nicht alle hin, lässt sich der Streifen mit dem Mausrad schieben.
fn strip(ui: &mut Ui, room: Rect, content: &Content, actions: &mut Vec<Action>, hint: &mut Hint) {
    if room.width() < *THUMB_WIDTH.start() {
        return;
    }
    // Auf den Desktop passen nicht alle.
    let shown = |mode: &dyn Mode| !content.desktop || mode.floats();
    let count =
        content.modes.iter().take(content.thumbnails.len()).filter(|mode| shown(mode.as_ref())).count()
            as f32;
    let width = ((room.width() + GAP) / count - GAP).clamp(*THUMB_WIDTH.start(), *THUMB_WIDTH.end());
    let size = vec2(width, width * 9.0 / 16.0);
    let total = count * (width + GAP) - GAP;
    let start = room.left() + (0.5 * (room.width() - total)).max(0.0);
    // Etwas Luft, damit der Rahmen des gewählten Bildes nicht abgeschnitten wird.
    const EDGE: f32 = 5.0;
    let area = Rect::from_min_max(pos2(start - EDGE, room.top()), pos2(room.right() + EDGE, room.bottom()));
    let builder = UiBuilder::new().max_rect(area).layout(Layout::left_to_right(Align::Center));
    let mut ui = ui.new_child(builder);
    ui.style_mut().always_scroll_the_only_direction = true;
    let scroll = ScrollArea::horizontal()
        .id_salt("modi")
        .auto_shrink(false)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
    scroll.show(&mut ui, |ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(EDGE);
            ui.spacing_mut().item_spacing.x = GAP;
            let all = content.modes.iter().zip(content.thumbnails).enumerate();
            for (index, (mode, thumbnail)) in all.filter(|(_, (mode, _))| shown(mode.as_ref())) {
                let name = mode.info().name;
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let response = interact(ui, rect, name);
                let chosen = index == content.current;
                let light = if chosen || response.hovered() { 255 } else { 175 };
                picture(ui.painter(), thumbnail, rect, 8, Color32::from_gray(light));
                if chosen {
                    let stroke = Stroke::new(2.5, overlay::accent(ui.ctx()));
                    ui.painter().rect_stroke(rect.expand(1.0), 9.0, stroke, StrokeKind::Outside);
                    // Nur beim Wechsel, sonst ließe sich der Streifen nicht von Hand schieben.
                    let id = Id::unique("leiste-gewählt");
                    if ui.data(|data| data.get_temp::<usize>(id)) != Some(index) {
                        ui.data_mut(|data| data.insert_temp(id, index));
                        response.scroll_to_me(Some(Align::Center));
                    }
                }
                if response.hovered() {
                    let key = if index < 9 { format!("   {}", index + 1) } else { String::new() };
                    *hint = Some((rect.center().x, format!("{name}{key}")));
                }
                if response.clicked() {
                    actions.push(Action::SelectMode(index));
                }
            }
        });
    });
}

fn picture(painter: &Painter, texture: &TextureHandle, rect: Rect, radius: u8, tint: Color32) {
    let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    painter.add(egui::epaint::RectShape::filled(rect, radius, tint).with_texture(texture.id(), whole));
}

/// Kleines Schild über der Leiste.
fn bubble(painter: &Painter, bar: Rect, x: f32, text: &str) {
    let galley = painter.layout_no_wrap(text.to_owned(), FontId::proportional(14.5), TEXT);
    let size = galley.size() + vec2(22.0, 12.0);
    let half = 0.5 * size.x;
    let x = x.clamp(bar.left() + half, (bar.right() - half).max(bar.left() + half));
    let rect = Rect::from_center_size(pos2(x, bar.top() - 8.0 - 0.5 * size.y), size);
    painter.rect_filled(rect, 9.0, FILL);
    painter.galley(rect.min + vec2(11.0, 6.0), galley, TEXT);
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Plain,
    /// Ohne Fläche, solange die Maus nicht darüber ist.
    Bare,
    Active,
    Disabled,
}

/// Fester Name, damit Tests und Hilfsmittel den Knopf finden.
fn interact(ui: &Ui, rect: Rect, name: &str) -> Response {
    let response = ui.interact(rect, Id::unique(("leiste", name)), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    response
}

fn button(ui: &mut Ui, name: &str, key: &str, look: Look, hint: &mut Hint, icon: impl Fn(&Pen)) -> Response {
    let accent = look == Look::Active;
    let ink = if accent { ON_ACCENT } else { TEXT };
    let (rect, _) = ui.allocate_exact_size(vec2(SIDE, SIDE), Sense::hover());
    let response = interact(ui, rect, name);
    let hovered = response.hovered() && look != Look::Disabled;
    let fill = match look {
        _ if accent && hovered => overlay::accent(ui.ctx()).lerp_to_gamma(Color32::WHITE, 0.2),
        _ if accent => overlay::accent(ui.ctx()),
        _ if hovered => Color32::from_white_alpha(if response.is_pointer_button_down_on() { 60 } else { 40 }),
        Look::Plain => Color32::from_white_alpha(18),
        _ => Color32::TRANSPARENT,
    };
    ui.painter().rect_filled(rect, 12.0, fill);
    let ink = if look == Look::Disabled { ink.gamma_multiply(0.3) } else { ink };
    icon(&Pen { painter: ui.painter(), origin: rect.center() - vec2(12.0, 12.0), color: ink });
    if response.hovered() {
        let key = if key.is_empty() { String::new() } else { format!("   {key}") };
        *hint = Some((rect.center().x, format!("{name}{key}")));
    }
    response
}

/// Zeichnet Zeichen auf einem Feld von 24 mal 24.
struct Pen<'a> {
    painter: &'a Painter,
    origin: Pos2,
    color: Color32,
}

impl Pen<'_> {
    fn at(&self, [x, y]: [f32; 2]) -> Pos2 {
        self.origin + vec2(x, y)
    }

    fn stroke(&self) -> Stroke {
        Stroke::new(1.8, self.color)
    }

    fn line(&self, points: &[[f32; 2]]) {
        self.painter.line(points.iter().map(|at| self.at(*at)).collect(), self.stroke());
    }

    fn circle(&self, center: [f32; 2], radius: f32) {
        self.painter.circle_stroke(self.at(center), radius, self.stroke());
    }

    /// Gefüllte Fläche ohne einspringende Ecken.
    fn fill(&self, points: &[[f32; 2]]) {
        let points = points.iter().map(|at| self.at(*at)).collect();
        self.painter.add(Shape::convex_polygon(points, self.color, Stroke::NONE));
    }

    fn block(&self, [x, y]: [f32; 2], [width, height]: [f32; 2]) {
        self.painter.rect_filled(Rect::from_min_size(self.at([x, y]), vec2(width, height)), 1.2, self.color);
    }
}

type Icon = fn(&Pen);

/// Punkte auf einem Kreis, Winkel in Grad ab oben im Uhrzeigersinn.
fn arc(center: [f32; 2], radius: f32, from: f32, to: f32) -> impl Iterator<Item = [f32; 2]> {
    (0..=24).map(move |i| {
        let (sin, cos) = (from + (to - from) * i as f32 / 24.0).to_radians().sin_cos();
        [center[0] + radius * sin, center[1] - radius * cos]
    })
}

fn play_icon(pen: &Pen) {
    pen.fill(&[[8.0, 5.0], [19.0, 12.0], [8.0, 19.0]]);
}

fn pause_icon(pen: &Pen) {
    pen.block([6.5, 5.0], [3.8, 14.0]);
    pen.block([13.7, 5.0], [3.8, 14.0]);
}

fn previous_icon(pen: &Pen) {
    pen.block([5.5, 6.5], [2.2, 11.0]);
    pen.fill(&[[18.0, 6.5], [18.0, 17.5], [9.0, 12.0]]);
}

fn next_icon(pen: &Pen) {
    pen.fill(&[[6.0, 6.5], [15.0, 12.0], [6.0, 17.5]]);
    pen.block([16.3, 6.5], [2.2, 11.0]);
}

fn drop_icon(pen: &Pen) {
    let points: Vec<_> = arc([12.0, 14.6], 6.2, 56.0, 304.0).chain([[12.0, 3.2], [17.1, 11.1]]).collect();
    pen.line(&points);
}

fn sliders_icon(pen: &Pen) {
    for line in [[4.0, 13.4, 7.0], [18.6, 20.0, 7.0], [4.0, 5.4, 17.0], [10.6, 20.0, 17.0]] {
        pen.line(&[[line[0], line[2]], [line[1], line[2]]]);
    }
    pen.circle([16.0, 7.0], 2.6);
    pen.circle([8.0, 17.0], 2.6);
}

fn gear_icon(pen: &Pen) {
    pen.circle([12.0, 12.0], 6.0);
    pen.circle([12.0, 12.0], 2.3);
    for i in 0..8 {
        let (sin, cos) = (45.0 * i as f32).to_radians().sin_cos();
        pen.line(&[[12.0 + 6.0 * sin, 12.0 - 6.0 * cos], [12.0 + 8.9 * sin, 12.0 - 8.9 * cos]]);
    }
}

fn check_icon(pen: &Pen) {
    pen.line(&[[5.0, 12.6], [10.0, 17.6], [19.2, 7.0]]);
}

fn window_icon(pen: &Pen) {
    pen.line(&[[4.0, 5.5], [20.0, 5.5], [20.0, 18.5], [4.0, 18.5], [4.0, 4.6]]);
    pen.line(&[[4.0, 9.2], [20.0, 9.2]]);
}

/// Monitor mit Funken.
fn desktop_icon(pen: &Pen) {
    pen.line(&[[3.5, 4.5], [20.5, 4.5], [20.5, 16.0], [3.5, 16.0], [3.5, 3.6]]);
    pen.line(&[[8.5, 20.0], [15.5, 20.0]]);
    for [x, y, radius] in [[8.0, 11.5, 1.2], [11.2, 8.3, 1.0], [12.6, 12.2, 1.5], [16.2, 9.0, 1.2]] {
        pen.painter.circle_filled(pen.at([x, y]), radius, pen.color);
    }
}

fn fullscreen_icon(pen: &Pen, inward: bool) {
    // Spitze und Enden der Ecke oben links, die anderen gespiegelt.
    let [corner, end] = if inward { [9.0, 4.0] } else { [4.0, 9.0] };
    for (right, down) in [(false, false), (true, false), (false, true), (true, true)] {
        let turn = |x: f32, y: f32| [if right { 24.0 - x } else { x }, if down { 24.0 - y } else { y }];
        pen.line(&[turn(corner, end), turn(corner, corner), turn(end, corner)]);
    }
}

/// Fläche über der Leiste, rechtsbündig.
pub fn panel_area(context: &egui::Context, alpha: f32, content: impl FnOnce(&mut Ui)) {
    let place = place(context);
    let offset = place.right_top() - context.content_rect().right_bottom();
    egui::Area::new(Id::unique("tafel")).anchor(Align2::RIGHT_BOTTOM, offset - vec2(0.0, 10.0)).show(
        context,
        |ui| {
            ui.multiply_opacity(alpha);
            egui::Frame::new().fill(FILL).corner_radius(18.0).inner_margin(20.0).show(ui, content);
        },
    );
}
