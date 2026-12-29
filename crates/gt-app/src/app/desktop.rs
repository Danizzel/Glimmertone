//! Eine Szene auf dem Desktop: durchsichtig, unter allen Fenstern, und Klicks gehen hindurch.
//!
//! Den Fokus bekommt das Fenster nur über die Taskleiste. Solange es ihn hat, lässt es sich anordnen: Es liegt vorn,
//! hat einen Rahmen und die Leiste. Danach sinkt es wieder auf den Desktop.

use std::ffi::c_void;

use egui::{Align2, Color32, CursorIcon, FontId, Stroke, StrokeKind, vec2};
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, LPARAM, RECT},
        Graphics::Dwm::{
            DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWINDOWATTRIBUTE, DwmGetWindowAttribute,
        },
        UI::WindowsAndMessaging::{
            EnumWindows, FindWindowW, GWL_EXSTYLE, GetClassNameW, GetForegroundWindow, GetShellWindow,
            GetWindowLongPtrW, HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST, IsIconic, IsWindowVisible,
            RemovePropW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow, SetPropW,
            SetWindowLongPtrW, SetWindowPos, WINDOW_EX_STYLE, WS_EX_LAYERED, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
        },
    },
    core::{BOOL, PCWSTR, w},
};
use winit::{
    monitor::MonitorHandle,
    platform::windows::{CornerPreference, WindowAttributesExtWindows},
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::{ResizeDirection, Window, WindowAttributes, WindowButtons},
};

use super::bar::FILL;
use crate::overlay;

/// So breit ist der Rand zum Ändern der Größe, in Punkten.
const EDGE: f32 = 14.0;
/// Bleibt weniger als dieser Anteil frei, gilt die Szene als verdeckt.
const VISIBLE: f64 = 0.02;

/// Daran erkennt ein zweiter Start die Szene, die schon auf dem Desktop liegt.
const CLASS: PCWSTR = w!("Glimmertone-Desktop");
/// Damit kündigt der zweite Start an, dass er sie nach vorn holt.
const CALLED: PCWSTR = w!("Glimmertone.Gerufen");

/// Links, oben, rechts und unten in Bildpunkten.
type Area = [i32; 4];

pub struct Desktop {
    arranging: bool,
    /// Das Fenster, das zuletzt den Fokus hatte, außer dem eigenen.
    other: Option<isize>,
}

impl Desktop {
    pub fn new(window: &Window) -> Self {
        let mut desktop = Self { arranging: true, other: None };
        desktop.arrange(window, false);
        desktop
    }

    /// Ohne Rahmen, Schatten und runde Ecken. Ohne Knopf zum Minimieren räumt auch „Desktop anzeigen" es nicht weg.
    pub fn attributes(attributes: WindowAttributes) -> WindowAttributes {
        attributes
            // SAFETY: Eine Konstante mit Null am Ende.
            .with_class_name(unsafe { CLASS.to_string() }.unwrap_or_default())
            .with_decorations(false)
            .with_undecorated_shadow(false)
            .with_corner_preference(CornerPreference::DoNotRound)
            .with_border_color(None)
            .with_enabled_buttons(WindowButtons::CLOSE)
            // Sonst läge unter dem Bild eine undurchsichtige Fläche.
            .with_no_redirection_bitmap(true)
    }

    /// Erster Platz: unten rechts, knapp die halbe Breite und Höhe des Monitors.
    pub fn first_place(monitor: &MonitorHandle) -> ([i32; 2], [u32; 2]) {
        let (at, room) = (monitor.position(), monitor.size());
        let size = [room.width, room.height].map(|side| side * 9 / 20);
        let gap = |side: u32, share: u32| (side * share / 100) as i32;
        let x = at.x + (room.width - size[0]) as i32 - gap(room.width, 2);
        let y = at.y + (room.height - size[1]) as i32 - gap(room.height, 6);
        ([x, y], size)
    }

    /// Liegt schon eine Szene auf dem Desktop, holt ein zweiter Start sie nach vorn, statt eine weitere darüberzulegen.
    pub fn call_running() -> bool {
        // SAFETY: Sucht nur und gibt den Fokus weiter. Verschwindet das Fenster dazwischen, passiert nichts.
        unsafe {
            FindWindowW(CLASS, PCWSTR::null()).is_ok_and(|running| {
                let _ = SetPropW(running, CALLED, Some(HANDLE(std::ptr::without_provenance_mut(1))));
                SetForegroundWindow(running).as_bool()
            })
        }
    }

    /// Hat der Nutzer die Szene nach vorn geholt? Schließt oder minimiert er das Fenster, in das er nach dem Anordnen geklickt
    /// hat, gibt Windows den Fokus von selbst hierher zurück. Dann bekommt ihn das nächste Fenster.
    pub fn is_wanted(&self, window: &Window) -> bool {
        let Some(own) = handle(window) else { return true };
        // SAFETY: Fragt nur ab und gibt den Fokus weiter. Fenster, die es nicht mehr gibt, verträgt Windows überall.
        unsafe {
            let called = RemovePropW(own, CALLED).is_ok_and(|mark| !mark.is_invalid());
            let is_open = |id: isize| {
                let other = HWND(id as *mut c_void);
                IsWindowVisible(other).as_bool() && !IsIconic(other).as_bool()
            };
            if called || self.arranging || self.other.is_none_or(is_open) {
                return true;
            }
            let seen = windows_from_top(own);
            let next = seen.iter().find(|window| window.kind == Kind::Window);
            let next = next.map_or(GetShellWindow(), |next| HWND(next.id as *mut c_void));
            let _ = SetForegroundWindow(next);
        }
        false
    }

    /// Merkt sich, welches andere Fenster den Fokus hat.
    fn watch(&mut self, own: HWND) {
        // SAFETY: Fragt nur ab.
        let front = unsafe { GetForegroundWindow() };
        if front != own && !front.is_invalid() {
            self.other = Some(front.0 as isize);
        }
    }

    /// Gibt dem Fenster den Fokus. Windows lehnt ab, wenn der Nutzer inzwischen woanders arbeitet.
    pub fn activate(window: &Window) -> bool {
        // SAFETY: Das Fenster lebt, solange `window` geliehen ist.
        handle(window).is_some_and(|own| unsafe {
            let _ = SetForegroundWindow(own);
            GetForegroundWindow() == own
        })
    }

    pub fn is_arranging(&self) -> bool {
        self.arranging
    }

    /// Holt das Fenster zum Anordnen nach vorn oder legt es zurück auf den Desktop.
    pub fn arrange(&mut self, window: &Window, on: bool) {
        if on == self.arranging {
            return;
        }
        self.arranging = on;
        let _ = window.set_cursor_hittest(on);
        let Some(own) = handle(window) else { return };
        // SAFETY: Das Fenster gehört diesem Thread und lebt, solange `window` geliehen ist.
        unsafe {
            // Sonst bekäme es den Fokus, sobald jemand das letzte andere Fenster schließt. winit schreibt die
            // Fensterart bei jeder Änderung neu, deshalb jedes Mal.
            let style = GetWindowLongPtrW(own, GWL_EXSTYLE);
            SetWindowLongPtrW(own, GWL_EXSTYLE, style | WS_EX_NOACTIVATE.0 as isize);
            if on {
                move_behind(own, HWND_TOP);
            } else if GetForegroundWindow() == own {
                // Der Fokus geht an den Desktop, wie bei einem Klick auf den Hintergrund.
                let _ = SetForegroundWindow(GetShellWindow());
            }
        }
        if !on {
            self.settle(window);
        }
    }

    /// Hält das Fenster direkt über dem Desktop, auch nach „Desktop anzeigen". Liefert `false`, wenn andere Fenster
    /// alles verdecken.
    pub fn settle(&mut self, window: &Window) -> bool {
        let Some(own) = handle(window) else { return true };
        self.watch(own);
        let seen = windows_from_top(own);
        if self.arranging {
            return true;
        }
        if let Some(target) = correction(&seen) {
            // SAFETY: Das eigene Fenster lebt. Ist das andere inzwischen zu, meldet Windows nur einen Fehler.
            unsafe {
                match target {
                    Some(id) => move_behind(own, HWND(id as *mut c_void)),
                    // „Desktop anzeigen" hebt den Desktop über alles. Ein Fenster ohne Fokus kommt nur auf diesem Umweg darüber.
                    None => {
                        [HWND_TOPMOST, HWND_NOTOPMOST].into_iter().for_each(|place| move_behind(own, place))
                    }
                }
            }
            return true;
        }
        uncovered(&seen) > VISIBLE
    }

    /// Für den Selbsttest: Stimmen Ebene und Durchlässigkeit?
    pub fn is_right(&self, window: &Window, arranging: bool) -> bool {
        let Some(own) = handle(window) else { return false };
        // SAFETY: Fragt nur ab, das Fenster lebt.
        let style = WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(own, GWL_EXSTYLE) } as u32);
        let lets_through = style.contains(WS_EX_TRANSPARENT | WS_EX_LAYERED);
        let settled = correction(&windows_from_top(own)).is_none();
        style.contains(WS_EX_NOACTIVATE) && lets_through != arranging && (arranging || settled)
    }

    /// Beginnt das Verschieben oder, am Rand, das Ändern der Größe. Windows übernimmt bis zum Loslassen.
    pub fn grab(window: &Window, at: [f32; 2]) {
        let size = window.inner_size().into();
        let _ = match grip(at, size, window.scale_factor() as f32) {
            Some(direction) => window.drag_resize_window(direction),
            None => window.drag_window(),
        };
    }
}

/// Rahmen und Hinweis beim Anordnen.
pub fn draw_frame(context: &egui::Context, cursor: Option<[f32; 2]>) {
    let area = context.content_rect();
    let painter = context.layer_painter(egui::LayerId::background());
    // Ein Hauch Schwarz zeigt die ganze Fläche, auch wenn gerade nichts leuchtet.
    painter.rect_filled(area, 0.0, Color32::from_black_alpha(70));
    let accent = overlay::accent(context);
    painter.rect_stroke(area.shrink(1.0), 0.0, Stroke::new(1.0, accent), StrokeKind::Inside);
    let (inner, arm) = (area.shrink(3.0), 26.0_f32);
    for corner in [inner.left_top(), inner.right_top(), inner.left_bottom(), inner.right_bottom()] {
        let inward = inner.center() - corner;
        for side in [vec2(arm.copysign(inward.x), 0.0), vec2(0.0, arm.copysign(inward.y))] {
            painter.line_segment([corner, corner + side], Stroke::new(4.0, accent));
        }
    }
    let text = if area.width() > 640.0 {
        "Ziehen verschiebt, am Rand ändert es die Größe. Esc oder ein Klick daneben legt die Szene auf den Desktop."
    } else {
        "Ziehen verschiebt, am Rand: Größe. Esc: fertig."
    };
    let galley = painter.layout_no_wrap(text.into(), FontId::proportional(14.5), Color32::WHITE);
    let pill =
        Align2::CENTER_TOP.anchor_size(area.center_top() + vec2(0.0, 18.0), galley.size() + vec2(24.0, 14.0));
    painter.rect_filled(pill, 10.0, FILL);
    painter.galley(pill.min + vec2(12.0, 7.0), galley, Color32::WHITE);

    if let Some(at) = cursor.filter(|_| !context.is_pointer_over_egui()) {
        let scale = context.pixels_per_point();
        let size = (area.size() * scale).into();
        context.set_cursor_icon(match grip(at, size, scale) {
            None => CursorIcon::Move,
            Some(ResizeDirection::North | ResizeDirection::South) => CursorIcon::ResizeVertical,
            Some(ResizeDirection::East | ResizeDirection::West) => CursorIcon::ResizeHorizontal,
            Some(ResizeDirection::NorthEast | ResizeDirection::SouthWest) => CursorIcon::ResizeNeSw,
            Some(ResizeDirection::NorthWest | ResizeDirection::SouthEast) => CursorIcon::ResizeNwSe,
        });
    }
}

/// Seite oder Ecke unter der Maus.
fn grip([x, y]: [f32; 2], [width, height]: [f32; 2], scale: f32) -> Option<ResizeDirection> {
    let side = |at: f32, length: f32, reach: f32| match at {
        _ if at < reach => -1,
        _ if at > length - reach => 1,
        _ => 0,
    };
    let edge = EDGE * scale;
    // Nahe einer Ecke greift auch die andere Seite früher, sonst träfe man sie kaum.
    let near =
        |at: f32, length: f32, other: i32| side(at, length, if other == 0 { edge } else { 2.0 * edge });
    let (h, v) = (side(x, width, edge), side(y, height, edge));
    match (near(x, width, v), near(y, height, h)) {
        (0, 0) => None,
        (0, -1) => Some(ResizeDirection::North),
        (0, _) => Some(ResizeDirection::South),
        (-1, 0) => Some(ResizeDirection::West),
        (_, 0) => Some(ResizeDirection::East),
        (-1, -1) => Some(ResizeDirection::NorthWest),
        (-1, _) => Some(ResizeDirection::SouthWest),
        (_, -1) => Some(ResizeDirection::NorthEast),
        _ => Some(ResizeDirection::SouthEast),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Own,
    /// Hintergrund und Symbole.
    Desktop,
    Window,
    /// Zubehör ohne Eintrag in der Taskleiste, etwa andere Anzeigen auf dem Desktop. Mit denen gibt es keinen Streit um
    /// den untersten Platz.
    Tool,
}

/// Ein sichtbares Fenster.
#[derive(Clone, Copy, Debug)]
struct Seen {
    id: isize,
    kind: Kind,
    area: Area,
    /// Verdeckt, was dahinter liegt.
    solid: bool,
}

/// Hinter welches Fenster das eigene muss, `Some(None)` heißt ganz nach vorn. `None`, wenn es schon richtig liegt:
/// über dem Desktop und unter allen anderen.
fn correction(seen: &[Seen]) -> Option<Option<isize>> {
    let own = seen.iter().position(|window| window.kind == Kind::Own)?;
    let desktop = seen.iter().position(|window| window.kind == Kind::Desktop).unwrap_or(seen.len());
    let lowest = seen[..desktop].iter().rposition(|window| window.kind == Kind::Window);
    let right = own < desktop && lowest.is_none_or(|lowest| lowest < own);
    (!right).then(|| lowest.map(|lowest| seen[lowest].id))
}

/// Anteil des eigenen Fensters, den kein anderes verdeckt.
fn uncovered(seen: &[Seen]) -> f64 {
    let Some(own) = seen.iter().position(|window| window.kind == Kind::Own) else { return 1.0 };
    let size = |[left, top, right, bottom]: Area| f64::from(right - left) * f64::from(bottom - top);
    let above = seen[..own].iter().filter(|window| window.solid);
    let free = above.fold(vec![seen[own].area], |free, window| without(&free, window.area));
    free.into_iter().map(size).sum::<f64>() / size(seen[own].area).max(1.0)
}

/// Schneidet ein Rechteck aus den freien Flächen.
fn without(free: &[Area], [left, top, right, bottom]: Area) -> Vec<Area> {
    let cut = |&[x0, y0, x1, y1]: &Area| {
        if left >= x1 || right <= x0 || top >= y1 || bottom <= y0 {
            return vec![[x0, y0, x1, y1]];
        }
        let (from, to) = (top.max(y0), bottom.min(y1));
        let around = [[x0, y0, x1, from], [x0, to, x1, y1], [x0, from, left, to], [right, from, x1, to]];
        around.into_iter().filter(|[x0, y0, x1, y1]| x1 > x0 && y1 > y0).collect()
    };
    free.iter().flat_map(cut).collect()
}

fn handle(window: &Window) -> Option<HWND> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut c_void)),
        _ => None,
    }
}

/// # Safety
/// `window` muss ein eigenes, lebendes Fenster sein.
unsafe fn move_behind(window: HWND, other: HWND) {
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
    // SAFETY: Siehe oben, `other` prüft Windows selbst.
    let _ = unsafe { SetWindowPos(window, Some(other), 0, 0, 0, 0, flags) };
}

/// Alle sichtbaren Fenster von oben nach unten.
fn windows_from_top(own: HWND) -> Vec<Seen> {
    struct Search {
        own: HWND,
        found: Vec<Seen>,
    }
    unsafe extern "system" fn visit(window: HWND, search: LPARAM) -> BOOL {
        // SAFETY: `EnumWindows` reicht den Zeiger von unten durch und kehrt zurück, bevor `search` endet.
        let search = unsafe { &mut *(search.0 as *mut Search) };
        search.found.extend(look_at(window, window == search.own));
        BOOL(1)
    }
    let mut search = Search { own, found: Vec::new() };
    // SAFETY: `visit` läuft nur während dieses Aufrufs.
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut search as isize)) };
    search.found
}

/// `None` für alles, was nicht zu sehen ist.
fn look_at(window: HWND, own: bool) -> Option<Seen> {
    // SAFETY: Alle Aufrufe fragen nur ab und vertragen Fenster, die gerade verschwinden.
    unsafe {
        if !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() {
            return None;
        }
        // Fenster auf anderen virtuellen Desktops und ruhende Apps gelten Windows als sichtbar, sind aber verhüllt.
        if attribute::<u32>(window, DWMWA_CLOAKED).is_some_and(|cloaked| cloaked != 0) && !own {
            return None;
        }
        let area: RECT = attribute(window, DWMWA_EXTENDED_FRAME_BOUNDS)?;
        let area = [area.left, area.top, area.right, area.bottom];
        if area[2] <= area[0] || area[3] <= area[1] {
            return None;
        }
        let mut name = [0; 32];
        let length = GetClassNameW(window, &mut name).max(0) as usize;
        let name = String::from_utf16_lossy(&name[..length]);
        let style = WINDOW_EX_STYLE(GetWindowLongPtrW(window, GWL_EXSTYLE) as u32);
        let kind = match name.as_str() {
            _ if own => Kind::Own,
            "Progman" | "WorkerW" => Kind::Desktop,
            _ if style.contains(WS_EX_TOOLWINDOW) => Kind::Tool,
            _ => Kind::Window,
        };
        let see_through = (style & (WS_EX_LAYERED | WS_EX_TRANSPARENT)).0 != 0;
        Some(Seen { id: window.0 as isize, kind, area, solid: !see_through && kind != Kind::Desktop })
    }
}

fn attribute<T: Default>(window: HWND, which: DWMWINDOWATTRIBUTE) -> Option<T> {
    let mut value = T::default();
    // SAFETY: Windows schreibt höchstens so viele Bytes, wie `value` groß ist.
    let read =
        unsafe { DwmGetWindowAttribute(window, which, (&raw mut value).cast(), size_of::<T>() as u32) };
    read.is_ok().then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Area = [0, 0, 2560, 1440];

    fn seen(id: isize, kind: Kind, area: Area) -> Seen {
        Seen { id, kind, area, solid: matches!(kind, Kind::Window | Kind::Tool) }
    }

    #[test]
    fn the_scene_stays_between_the_desktop_and_all_windows() {
        let own = seen(1, Kind::Own, [100, 100, 900, 700]);
        let desktop = seen(2, Kind::Desktop, SCREEN);
        let [a, b] = [3, 4].map(|id| seen(id, Kind::Window, [0, 0, 500, 500]));
        let tool = seen(5, Kind::Tool, [0, 0, 50, 50]);
        // Liegt schon richtig, auch neben anderen Anzeigen und ohne ein einziges Fenster.
        for order in [vec![a, b, own, desktop], vec![a, own, tool, desktop], vec![own, desktop], vec![own]] {
            assert_eq!(correction(&order), None, "{order:?}");
        }
        // Liegt über Fenstern.
        assert_eq!(correction(&[a, own, b, desktop]), Some(Some(4)));
        // „Desktop anzeigen" hebt den Desktop über alles, danach kommt das erste Fenster zurück.
        assert_eq!(correction(&[desktop, a, own, b]), Some(None));
        assert_eq!(correction(&[a, desktop, own, b]), Some(Some(3)));
        // Unsichtbar, dann gibt es nichts zu tun.
        assert_eq!(correction(&[a, desktop]), None);
    }

    #[test]
    fn covered_scenes_are_found_even_behind_two_windows() {
        let own = seen(1, Kind::Own, [1000, 600, 2000, 1200]);
        let left = seen(2, Kind::Window, [0, 0, 1280, 1440]);
        let right = seen(3, Kind::Window, [1280, 0, 2560, 1440]);
        let desktop = seen(4, Kind::Desktop, SCREEN);
        assert_eq!(uncovered(&[own, desktop]), 1.0);
        assert!((uncovered(&[left, own, desktop]) - 0.72).abs() < 1e-9);
        assert_eq!(uncovered(&[left, right, own, desktop]), 0.0);
        // Was durchsichtig ist oder darunter liegt, verdeckt nichts.
        let glass = Seen { solid: false, area: SCREEN, ..left };
        assert_eq!(uncovered(&[glass, own, right, desktop]), 1.0);
        let middle = seen(5, Kind::Window, [1250, 750, 1750, 1050]);
        assert!((uncovered(&[middle, own]) - 0.75).abs() < 1e-9);
        assert!((uncovered(&[middle, middle, own]) - 0.75).abs() < 1e-9);
    }

    #[test]
    fn edges_and_corners_change_the_size() {
        use ResizeDirection::{East, North, NorthWest, SouthEast, SouthWest, West};
        let at = |x, y| grip([x, y], [800.0, 600.0], 1.0);
        assert_eq!(at(400.0, 300.0), None);
        assert_eq!([at(5.0, 300.0), at(796.0, 300.0), at(400.0, 3.0)], [Some(West), Some(East), Some(North)]);
        assert_eq!(
            [at(3.0, 20.0), at(20.0, 3.0), at(3.0, 590.0)],
            [Some(NorthWest), Some(NorthWest), Some(SouthWest)]
        );
        assert_eq!(at(799.0, 599.0), Some(SouthEast));
        // Auf Monitoren mit mehr Punkten ist der Rand breiter.
        assert_eq!(grip([20.0, 300.0], [800.0, 600.0], 2.0), Some(West));
    }
}
