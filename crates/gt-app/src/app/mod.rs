//! Das Programmfenster.

mod auto;
mod bar;
mod colors;
mod desktop;
mod endurance;
mod library;
mod media;
mod menu;
mod pacing;
mod screen;
mod settings;
mod source;
mod title;
mod update;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    thread::JoinHandle,
    time::{Duration, Instant},
};

use gt_audio::{CaptureState, DeviceChoice, DeviceInfo};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::Threading::CreateMutexW,
    },
    core::w,
};
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{Key, NamedKey},
    monitor::MonitorHandle,
    platform::windows::{IconExtWindows, WindowAttributesExtWindows},
    window::{Fullscreen, Icon, Window, WindowId},
};

use self::{
    auto::Auto,
    bar::Bar,
    colors::Colors,
    desktop::Desktop,
    endurance::Endurance,
    library::{Library, Preset},
    media::{Controls, Media, Song},
    menu::{Action, Form, Model, Panel, Status},
    pacing::{Pacing, SelfTest},
    screen::Screen,
    settings::{Loaded, Settings},
    source::Source,
    title::Title,
    update::Updater,
};
use crate::{
    Gpu, Label, Layer, Layout, Mode, Renderer, Visual, cover, modes,
    overlay::{draw_labels, set_accent},
    palette::{Palette, Stop},
};

/// Dauer der Überblendung zwischen zwei Modi.
const FADE_SECONDS: f32 = 0.6;
/// So lange bleibt die Beschriftung nach einem Wechsel stehen, wenn sie nicht dauerhaft an ist.
const LABEL_SECONDS: f32 = 4.0;
/// Zwei Klicks in dieser Zeit schalten das Vollbild um.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// So lange steht eine Meldung vom Start im Bild. In den Tafeln bleibt sie sichtbar.
const NOTICE_SECONDS: f32 = 12.0;
/// So oft wird geprüft, ob die Szene auf dem Desktop noch richtig liegt und zu sehen ist.
const DESKTOP_CHECK: Duration = Duration::from_millis(250);
/// Diese Szene kommt auf den Desktop, wenn noch keine gewählt war.
const DESKTOP_SCENE: &str = "partikel";
/// So oft wird geprüft, ob Windows HDR umgeschaltet hat.
const DISPLAY_CHECK: Duration = Duration::from_millis(500);

/// Nummer des Symbols in der Programmdatei, siehe `build.rs`.
const ICON: u16 = 1;

/// Angaben von der Kommandozeile.
#[derive(Default)]
pub struct Options {
    pub self_test: bool,
    /// Dauertest über so viele Minuten.
    pub endurance: Option<f32>,
    /// Ausgabegerät für diesen Start, Name oder Teil davon.
    pub device: Option<String>,
}

/// Startet das Programm und kehrt nach dem Schließen zurück.
pub fn run(Options { self_test, endurance, device }: Options) -> Result<(), String> {
    let (measure_fps, self_test) = (self_test, self_test || endurance.is_some());
    if !self_test && Desktop::call_running() {
        return Ok(());
    }
    let _running = Running::announce();
    if !self_test {
        update::clean();
    }
    let events = EventLoop::new().map_err(|e| e.to_string())?;
    let path = Settings::path();
    let Loaded { settings, error, safe_to_write } = match &path {
        // Der Selbsttest verändert keine Einstellungen.
        Some(path) if !self_test => Settings::load(path),
        _ => Loaded { settings: Settings::default(), error: None, safe_to_write: false },
    };
    let device = match device {
        Some(name) => Some(gt_audio::find_output_device(&name).map_err(|e| e.to_string())?.id),
        None => settings.sound.device.clone(),
    };
    let folder = path.as_deref().and_then(Path::parent).filter(|_| !self_test);
    let (presets, palettes) = (Library::load(folder), Library::load(folder));
    let problems: Vec<String> =
        error.into_iter().chain(presets.errors.clone()).chain(palettes.errors.clone()).collect();
    let mut app = App {
        // Der Selbsttest hört nur mit, wenn ein Gerät genannt ist.
        source: (!self_test || device.is_some()).then(|| Source::start(choice(device.clone()))),
        settings,
        presets,
        palettes,
        media: (!self_test).then(Media::start),
        updater: Updater::default(),
        path: path.filter(|_| safe_to_write),
        notice: (!problems.is_empty()).then(|| problems.join("\n")),
        self_test: measure_fps.then(SelfTest::default),
        endurance: endurance.map(|minutes| Endurance::new(minutes, choice(device))),
        quiet_start: self_test,
        wanted: None,
        opening: None,
        state: None,
        failure: None,
    };
    events.run_app(&mut app).map_err(|e| e.to_string())?;
    app.failure.map_or(Ok(()), Err)
}

/// Daran erkennt der Uninstaller, dass das Programm noch läuft. Windows räumt das Zeichen beim Beenden selbst weg.
struct Running(Option<HANDLE>);

impl Running {
    fn announce() -> Self {
        // SAFETY: Legt nur ein benanntes Zeichen an.
        Self(unsafe { CreateMutexW(None, false, w!("Glimmertone.Laeuft")) }.ok())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            // SAFETY: Gehört nur diesem Wert und wird genau einmal geschlossen.
            let _ = unsafe { CloseHandle(handle) };
        }
    }
}

/// `None` folgt dem Standardgerät von Windows.
fn choice(device: Option<String>) -> DeviceChoice {
    device.map_or(DeviceChoice::Default, DeviceChoice::Id)
}

struct App {
    /// Fehlt nur im Selbsttest ohne Gerät.
    source: Option<Source>,
    settings: Settings,
    presets: Library<Preset>,
    palettes: Library<Palette>,
    /// Der Selbsttest liest keine Titel.
    media: Option<Media>,
    updater: Updater,
    path: Option<PathBuf>,
    notice: Option<String>,
    self_test: Option<SelfTest>,
    endurance: Option<Endurance>,
    /// Testfenster nehmen niemandem den Fokus weg.
    quiet_start: bool,
    /// Gewünschter Wechsel zwischen Fenster und Desktop, `true` heißt Desktop.
    wanted: Option<bool>,
    /// Das nächste Fenster, solange es entsteht.
    opening: Option<Opening>,
    state: Option<State>,
    failure: Option<String>,
}

/// Ein Fenster, dessen Shader noch übersetzt werden. Das dauert auf dem Desktop rund eine Sekunde.
struct Opening {
    window: Arc<Window>,
    desktop: bool,
    parts: JoinHandle<Result<Parts, String>>,
}

/// Was dabei in einem eigenen Thread entsteht.
struct Parts {
    gpu: Gpu,
    screen: Screen,
    renderer: Renderer,
    modes: Vec<Box<dyn Mode>>,
}

/// Alles, was es erst mit einem Fenster gibt.
struct State {
    window: Arc<Window>,
    /// Nur, wenn die Szene auf dem Desktop liegt.
    desktop: Option<Desktop>,
    /// Das nächste Fenster entsteht gerade.
    moving: bool,
    gpu: Gpu,
    screen: Screen,
    renderer: Renderer,
    input: egui_winit::State,
    modes: Vec<Box<dyn Mode>>,
    params: Vec<Vec<f32>>,
    colors: Vec<Colors>,
    current: usize,
    /// Vorheriger Modus und Fortschritt der Überblendung von 0 bis 1.
    fade: Option<(usize, f32)>,
    visual: Visual,
    pacing: Pacing,
    auto: Auto,
    title: Option<Title>,
    /// Farben des aktuellen Covers, falls es bunt ist.
    cover: Option<Vec<Stop>>,
    bar: Bar,
    thumbnails: Vec<egui::TextureHandle>,
    /// Im vorigen Bild gab es Leiste oder Schrift.
    ui_shown: bool,
    form: Form,
    notice_time: f32,
    labels_always: bool,
    label_time: f32,
    cursor: Option<[f32; 2]>,
    cursor_visible: bool,
    last_click: Option<Instant>,
    /// Linke Maustaste ist über dem Bild gedrückt.
    dragging: bool,
    next_display_check: Instant,
    next_desktop_check: Instant,
    shader_error: Option<String>,
    /// Ausgabegeräte für die Einstellungen, beim Öffnen gelesen.
    devices: Vec<DeviceInfo>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let opened = self.open(events).or_else(|message| {
            if !self.settings.desktop.on {
                return Err(message);
            }
            // Dann eben im normalen Fenster.
            self.settings.desktop.on = false;
            self.notice = Some(message);
            self.open(events)
        });
        match opened {
            Ok(state) => self.state = Some(state),
            Err(message) => {
                self.failure = Some(message);
                events.exit();
            }
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, window: WindowId, event: WindowEvent) {
        // Nach einem Wechsel meldet sich noch das alte Fenster, etwa weil es den Fokus verliert. Das gilt nicht dem neuen.
        let Some(state) = self.state.as_mut().filter(|state| state.window.id() == window) else { return };
        let response = state.input.on_window_event(&state.window, &event);
        if matches!(
            event,
            WindowEvent::KeyboardInput { .. }
                | WindowEvent::CursorMoved { .. }
                | WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. }
        ) {
            state.auto.touched();
        }
        match event {
            WindowEvent::CloseRequested => events.exit(),
            WindowEvent::Resized(size) => state.screen.resize(&state.gpu, size.into()),
            WindowEvent::Focused(focused) => {
                state.pacing.focused = focused;
                if let Some(desktop) = &state.desktop {
                    state.arrange(focused && desktop.is_wanted(&state.window));
                    if !focused {
                        self.store();
                    }
                }
            }
            WindowEvent::Occluded(hidden) => state.pacing.hidden = hidden,
            WindowEvent::Moved(_) => state.next_display_check = Instant::now(),
            WindowEvent::CursorMoved { position, .. } => {
                let now = [position.x as f32, position.y as f32];
                if let (true, Some(before), None) = (state.dragging, state.cursor, &state.desktop) {
                    let size = state.screen.size().map(|v| v as f32);
                    state.drag([(now[0] - before[0]) / size[0], (now[1] - before[1]) / size[1]]);
                }
                // Manche Ereignisse kommen, ohne dass sich etwas bewegt hat, etwa wenn ein Fenster verschwindet.
                if state.cursor.replace(now) != Some(now) {
                    state.bar.touched();
                }
            }
            WindowEvent::MouseInput { state: button_state, button: MouseButton::Left, .. } => {
                state.dragging = button_state == ElementState::Pressed && !response.consumed;
                if let (true, Some(_)) = (state.dragging, &state.desktop) {
                    if let Some(at) = state.cursor {
                        Desktop::grab(&state.window, at);
                    }
                } else if state.dragging {
                    let last = state.last_click.replace(Instant::now());
                    if last.is_some_and(|last| last.elapsed() < DOUBLE_CLICK) {
                        (state.dragging, state.last_click) = (false, None);
                        state.set_fullscreen(&mut self.settings, None);
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } if !response.consumed => state.wheel(match delta {
                MouseScrollDelta::LineDelta(_, lines) => lines,
                MouseScrollDelta::PixelDelta(at) => at.y as f32 / 50.0,
            }),
            WindowEvent::CursorLeft { .. } => state.cursor = None,
            // Beim Fokuswechsel erfindet winit Tastendrücke für gehaltene Tasten, die zählen nicht.
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. }
                if event.state == ElementState::Pressed =>
            {
                if !response.consumed && !event.repeat {
                    self.key(&event.logical_key);
                }
            }
            WindowEvent::RedrawRequested => {
                if let Err(message) = self.draw() {
                    self.failure = Some(message);
                    events.exit();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if let Some(mut test) = self.self_test.take() {
            let done = self.state.as_mut().is_some_and(|state| test.step(state, &mut self.settings));
            if done {
                if let Err(message) = self.check_keys(events) {
                    self.failure = Some(message);
                }
                events.exit();
                return;
            }
            self.self_test = Some(test);
        }
        if let (Some(test), Some(state)) = (&mut self.endurance, &mut self.state)
            && test.step(state, &mut self.settings, &self.palettes, self.source.as_ref(), &mut self.wanted)
        {
            self.endurance = None;
            events.exit();
            return;
        }
        if self.updater.state() == update::State::Installing {
            events.exit();
            return;
        }
        if let Some(desktop) = self.wanted.take().filter(|_| self.opening.is_none()) {
            self.change_window(events, desktop);
        }
        if let Some(opening) = self.opening.take_if(|opening| opening.parts.is_finished()) {
            self.window_changed(opening);
        }
        let Some(state) = &mut self.state else { return };
        match state.pacing.next(state.visual.is_idle() && !state.bar.is_visible()) {
            None => {
                state.window.request_redraw();
                events.set_control_flow(ControlFlow::Poll);
            }
            Some(time) => events.set_control_flow(ControlFlow::WaitUntil(time)),
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(state) = &mut self.state {
            state.form.write_unsaved(&mut self.palettes);
        }
        self.store();
    }
}

fn find_monitor(events: impl Iterator<Item = MonitorHandle>, name: &str) -> Option<MonitorHandle> {
    events.into_iter().find(|monitor| monitor.name().as_deref() == Some(name))
}

impl App {
    /// Übernimmt den Stand des Fensters in die Einstellungen.
    fn remember(&mut self) {
        let Some(state) = &self.state else { return };
        let settings = &mut self.settings;
        settings.mode = state.modes[state.current].info().id.into();
        settings.labels = state.labels_always;
        for (mode, values) in state.modes.iter().zip(&state.params) {
            settings.keep_params(mode.as_ref(), values);
        }
        let size = state.window.inner_size().into();
        let position = state.window.outer_position().ok().map(Into::into);
        if state.desktop.is_some() {
            settings.desktop.mode = Some(settings.mode.clone());
            (settings.desktop.size, settings.desktop.position) = (Some(size), position);
            return;
        }
        let window = &mut settings.window;
        window.monitor = state.window.current_monitor().and_then(|m| m.name());
        if !window.fullscreen && state.window.is_minimized() != Some(true) {
            (window.size, window.position) = (size, position);
        }
    }

    /// Schreibt die Einstellungen. Auf dem Desktop auch zwischendurch, denn dort läuft das Programm oft, bis Windows
    /// herunterfährt.
    fn store(&mut self) {
        self.remember();
        if let Some(Err(message)) = self.path.as_deref().map(|path| self.settings.save(path)) {
            eprintln!("Einstellungen nicht gespeichert: {message}");
        }
    }

    /// Tauscht das Fenster gegen eines auf dem Desktop oder zurück. Windows legt die Art der Ausgabe beim Anlegen
    /// fest, deshalb entsteht alles neu. Das alte Fenster läuft weiter, bis das neue fertig ist.
    fn change_window(&mut self, events: &ActiveEventLoop, desktop: bool) {
        self.remember();
        match self.begin(events, desktop) {
            Ok(opening) => {
                self.opening = Some(opening);
                if let Some(state) = &mut self.state {
                    state.moving = true;
                }
            }
            Err(message) => self.keep_window(message),
        }
    }

    fn window_changed(&mut self, opening: Opening) {
        self.remember();
        let before = self.settings.clone();
        self.settings.desktop.on = opening.desktop;
        if opening.desktop {
            let floats = |id: &String| {
                self.state.iter().flat_map(|state| &state.modes).any(|m| m.info().id == id && m.floats())
            };
            // Die Szene, die gerade läuft, sonst die letzte auf dem Desktop.
            let choices = [Some(before.mode.clone()), before.desktop.mode.clone()];
            let scene = choices.into_iter().flatten().find(floats);
            self.settings.mode = scene.unwrap_or_else(|| DESKTOP_SCENE.into());
        }
        let on_desktop = opening.desktop;
        match self.finish(opening) {
            Ok(mut state) => {
                // Gleich anordnen, sonst fände man die Szene unter den Fenstern nicht. Solange das alte Fenster lebt, darf das
                // Programm den Fokus weitergeben.
                let arranging = on_desktop && !self.quiet_start && Desktop::activate(&state.window);
                if let Some(mut old) = self.state.take() {
                    state.visual = std::mem::take(&mut old.visual);
                    if let Some(title) = &old.title {
                        state.new_song(title.song().clone(), &self.settings, &self.palettes);
                    }
                    old.form.write_unsaved(&mut self.palettes);
                }
                state.arrange(arranging);
                self.state = Some(state);
                self.store();
            }
            Err(message) => {
                self.settings = before;
                self.keep_window(message);
            }
        }
    }

    /// Der Wechsel ging nicht, das alte Fenster bleibt und sagt, warum.
    fn keep_window(&mut self, message: String) {
        self.notice = Some(message);
        if let Some(state) = &mut self.state {
            (state.notice_time, state.moving) = (NOTICE_SECONDS, false);
        }
    }

    /// Fenster oder Szene auf dem Desktop, je nach Einstellung.
    fn open(&self, events: &ActiveEventLoop) -> Result<State, String> {
        self.finish(self.begin(events, self.settings.desktop.on)?)
    }

    fn begin(&self, events: &ActiveEventLoop, on_desktop: bool) -> Result<Opening, String> {
        let wanted = &self.settings.window;
        let monitor =
            wanted.monitor.as_deref().and_then(|name| find_monitor(events.available_monitors(), name));
        // Titelleiste klein, Taskleiste groß. Das Symbol hat für beide eigene Bilder.
        let scale = monitor.clone().or_else(|| events.primary_monitor()).map_or(1.0, |m| m.scale_factor());
        let icon = |side: f64| {
            let side = (side * scale).round() as u32;
            Icon::from_resource(ICON, Some(PhysicalSize::new(side, side))).ok()
        };
        let mut attributes = Window::default_attributes()
            .with_title("Glimmertone")
            .with_window_icon(icon(16.0))
            .with_taskbar_icon(icon(32.0))
            .with_inner_size(PhysicalSize::<u32>::from(wanted.size))
            .with_min_inner_size(PhysicalSize::new(480, 270))
            // Auf dem Desktop nimmt das Fenster beim Start niemandem den Fokus weg.
            .with_active(!self.quiet_start && !on_desktop)
            .with_visible(false);
        // Nur wiederherstellen, wenn der Ort noch auf einem Monitor liegt.
        if on_desktop {
            let place = &self.settings.desktop;
            let kept = place.position.filter(|at| on_screen(events, *at)).zip(place.size);
            let monitor = monitor.or_else(|| events.primary_monitor()).or(events.available_monitors().next());
            let ([x, y], size) =
                kept.or_else(|| monitor.as_ref().map(Desktop::first_place)).ok_or("Kein Monitor gefunden")?;
            attributes = Desktop::attributes(attributes)
                .with_inner_size(PhysicalSize::<u32>::from(size))
                .with_position(PhysicalPosition::new(x, y));
        } else {
            if let Some([x, y]) = wanted.position.filter(|at| on_screen(events, *at)) {
                attributes = attributes.with_position(PhysicalPosition::new(x, y));
            }
            if wanted.fullscreen {
                attributes = attributes.with_fullscreen(Some(Fullscreen::Borderless(monitor)));
            }
        }
        let window = Arc::new(events.create_window(attributes).map_err(|e| format!("Fenster: {e}"))?);
        let blank = Screen::blank(window.clone(), on_desktop)?;
        let hdr_peak = self.settings.hdr_peak;
        let parts = std::thread::spawn(move || {
            let (gpu, mut screen) = Screen::open(blank)?;
            screen.follow_display(&gpu, hdr_peak)?;
            let renderer = Renderer::new(&gpu, screen.output);
            let modes = modes::all(&renderer.setup(&gpu));
            Ok(Parts { gpu, screen, renderer, modes })
        });
        Ok(Opening { window, desktop: on_desktop, parts })
    }

    fn finish(&self, Opening { window, desktop: on_desktop, parts }: Opening) -> Result<State, String> {
        let parts = parts.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
        let Parts { gpu, screen, renderer, modes } = parts;
        let thumbnails = bar::thumbnails(&renderer.overlay.context, &modes);
        let input = egui_winit::State::new(
            renderer.overlay.context.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            Some(gpu.device.limits().max_texture_dimension_2d as usize),
        );
        window.set_visible(true);
        let mut pacing = Pacing::default();
        let desktop = on_desktop.then(|| {
            pacing.focused = false;
            Desktop::new(&window)
        });
        let known = |id: &str| modes.iter().position(|mode| mode.info().id == id);
        let current = known(&self.settings.mode).filter(|index| !on_desktop || modes[*index].floats());
        Ok(State {
            current: current.or_else(|| known(DESKTOP_SCENE).filter(|_| on_desktop)).unwrap_or(0),
            desktop,
            moving: false,
            params: modes.iter().map(|mode| self.settings.params_of(mode.as_ref())).collect(),
            colors: modes
                .iter()
                .map(|mode| {
                    let id = self.settings.palette_of(mode.as_ref());
                    Colors::new(colors::table(id, mode.default_palette(), &self.palettes.items, None))
                })
                .collect(),
            modes,
            window,
            gpu,
            screen,
            renderer,
            input,
            fade: None,
            visual: Visual::default(),
            pacing,
            auto: Auto::default(),
            title: None,
            cover: None,
            bar: Bar::default(),
            thumbnails,
            ui_shown: false,
            form: Form::default(),
            notice_time: NOTICE_SECONDS,
            labels_always: self.settings.labels,
            label_time: LABEL_SECONDS,
            cursor: None,
            cursor_visible: true,
            last_click: None,
            dragging: false,
            next_display_check: Instant::now(),
            next_desktop_check: Instant::now(),
            shader_error: None,
            devices: Vec::new(),
        })
    }

    fn key(&mut self, key: &Key) {
        let Some(state) = &mut self.state else { return };
        let count = modes::KEYED;
        match key {
            Key::Named(NamedKey::ArrowRight) => state.select(state.neighbour(true)),
            Key::Named(NamedKey::ArrowLeft) => state.select(state.neighbour(false)),
            Key::Named(NamedKey::F11) => state.set_fullscreen(&mut self.settings, None),
            Key::Named(NamedKey::Escape) if state.bar.panel().is_some() => state.bar.close_panel(),
            Key::Named(NamedKey::Escape) if state.desktop.is_some() => state.arrange(false),
            Key::Named(NamedKey::Escape) if self.settings.window.fullscreen => {
                state.set_fullscreen(&mut self.settings, Some(false));
            }
            Key::Character(text) => match text.to_lowercase().as_str() {
                "f" => state.set_fullscreen(&mut self.settings, None),
                "d" => self.wanted = Some(state.desktop.is_none()),
                "m" => state.toggle_panel(Panel::Adjust),
                "b" => {
                    state.labels_always = !state.labels_always;
                    state.label_time = 0.0;
                }
                digit => {
                    let index = digit.parse::<usize>().ok().map(|n| n.checked_sub(1).unwrap_or(count));
                    if let Some(index) = index.filter(|index| *index < modes::DIGITS || *index == count) {
                        state.select(index);
                    }
                }
            },
            _ => {}
        }
    }

    /// Teil des Selbsttests: drückt jede Taste, zeichnet danach und vergleicht den Zustand.
    fn check_keys(&mut self, events: &ActiveEventLoop) -> Result<(), String> {
        type Check = fn(&State, &Settings) -> bool;
        let letter = |text: &str| Key::Character(text.into());
        let steps: [(&str, Key, Check); 13] = [
            ("2", letter("2"), |s, _| s.current == 1 && s.fade.is_some()),
            ("Pfeil links", Key::Named(NamedKey::ArrowLeft), |s, _| s.current == 0),
            ("Pfeil links über den Anfang", Key::Named(NamedKey::ArrowLeft), |s, _| {
                s.current == modes::KEYED - 1
            }),
            ("Pfeil rechts über das Ende", Key::Named(NamedKey::ArrowRight), |s, _| s.current == 0),
            ("0 für das Testbild", letter("0"), |s, _| s.modes[s.current].info().id == "testbild"),
            ("Pfeil rechts nach dem Testbild", Key::Named(NamedKey::ArrowRight), |s, _| s.current == 0),
            ("7", letter("7"), |s, _| s.modes[s.current].info().id == "partikel"),
            ("3", letter("3"), |s, _| s.modes[s.current].info().id == "wasserfall"),
            ("B", letter("b"), |s, _| s.labels_always && !s.labels().0.is_empty()),
            ("M", letter("M"), |s, _| s.bar.panel() == Some(Panel::Adjust) && s.bar.is_visible()),
            ("Escape", Key::Named(NamedKey::Escape), |s, _| s.bar.panel().is_none()),
            ("F", letter("f"), |_, settings| !settings.window.fullscreen),
            ("F11", Key::Named(NamedKey::F11), |_, settings| settings.window.fullscreen),
        ];
        let mut failed = Vec::new();
        for (name, key, check) in &steps {
            self.key(key);
            for _ in 0..12 {
                self.draw()?;
            }
            let ok = self.state.as_ref().is_some_and(|state| check(state, &self.settings));
            println!("Taste {name:<28} {}", if ok { "ok" } else { "FEHLER" });
            if !ok {
                failed.push(*name);
            }
        }
        if let Some(state) = &mut self.state {
            let before = state.params[state.current].clone();
            state.drag([0.1, 0.05]);
            state.wheel(1.0);
            let moved =
                state.params[state.current].iter().zip(&before).filter(|(now, was)| now != was).count();
            println!("Maus dreht und zoomt den Wasserfall   {}", if moved == 3 { "ok" } else { "FEHLER" });
            if moved != 3 {
                failed.push("Maus");
            }
            state.params[state.current] = before;
        }
        if !self.check_closed_menu()? {
            failed.push("Maus nach der Tafel");
        }
        if let (Some(state), Some(source)) = (&self.state, &self.source) {
            let frame = state.visual.frame();
            println!(
                "Ton: {:?}, Pegel {:.1} dB, Bildstärke {:.2}, Alter {:.0} ms",
                running(&source.state()).map(|(device, format)| format!("{} {format}", device.name)),
                frame.rms_db[0],
                state.visual.presence,
                state.visual.age * 1e3,
            );
        }
        if !self.check_desktop(events)? {
            failed.push("Desktop");
        }
        if !self.check_changes()? {
            failed.push("Automatik");
        }
        if failed.is_empty() { Ok(()) } else { Err(format!("Tasten ohne Wirkung: {}", failed.join(", "))) }
    }

    /// Teil des Selbsttests: Nach dem Schließen einer Tafel gehört die Maus wieder dem Bild, und nichts staut sich.
    fn check_closed_menu(&mut self) -> Result<bool, String> {
        let press = |pressed| egui::Event::PointerButton {
            pos: egui::Pos2::ZERO,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        let mut over_menu = false;
        for open in [true, false] {
            let Some(state) = &mut self.state else { return Ok(false) };
            // Ohne Beschriftung gibt es nach dem Schließen nichts mehr zu zeichnen.
            (state.labels_always, state.label_time, state.notice_time) = (false, 0.0, 0.0);
            state.bar.hide();
            if open {
                state.toggle_panel(Panel::Settings);
            }
            state.cursor = None;
            let scale = state.window.scale_factor() as f32;
            let [width, height] = state.screen.size().map(|side| side as f32 / scale);
            let mouse = egui::Event::PointerMoved(egui::pos2(width - 100.0, height - 170.0));
            state.input.egui_input_mut().events.push(mouse);
            for _ in 0..3 {
                self.draw()?;
            }
            let Some(state) = &mut self.state else { return Ok(false) };
            if open {
                over_menu = state.renderer.overlay.context.egui_wants_pointer_input();
            } else {
                state.input.egui_input_mut().events.extend([press(true), press(false)]);
            }
        }
        self.draw()?;
        let Some(state) = &self.state else { return Ok(false) };
        let ours = !state.renderer.overlay.context.egui_wants_pointer_input();
        let empty = state.input.egui_input().events.is_empty();
        let ok = over_menu && ours && empty;
        println!("Maus gehört nach der Tafel wieder dem Bild {}", if ok { "ok" } else { "FEHLER" });
        Ok(ok)
    }

    /// Teil des Selbsttests: zeichnet weiter, bis das neue Fenster da ist.
    fn wait_for_window(&mut self) -> Result<(), String> {
        while self.opening.as_ref().is_some_and(|opening| !opening.parts.is_finished()) {
            self.draw()?;
        }
        if let Some(opening) = self.opening.take() {
            self.window_changed(opening);
        }
        Ok(())
    }

    /// Teil des Selbsttests: legt eine Szene auf den Desktop, holt sie nach vorn und wieder zurück ins Fenster.
    fn check_desktop(&mut self, events: &ActiveEventLoop) -> Result<bool, String> {
        self.key(&Key::Character("d".into()));
        let mut ok = self.wanted.take() == Some(true);
        let started = Instant::now();
        self.change_window(events, true);
        self.wait_for_window()?;
        let there = started.elapsed().as_secs_f32();
        for (arranging, name) in [(false, "liegt unten"), (true, "nach vorn geholt"), (false, "wieder unten")]
        {
            let Some(state) = &mut self.state else { return Ok(false) };
            state.arrange(arranging);
            state.visual.presence = 1.0;
            let (begin, before) = (Instant::now(), state.pacing.count());
            while begin.elapsed().as_secs_f32() < 0.6 {
                self.draw()?;
            }
            let Some(state) = &mut self.state else { return Ok(false) };
            let Some(desktop) = &state.desktop else { return Ok(false) };
            let right = desktop.is_right(&state.window, arranging) && state.modes[state.current].floats();
            println!(
                "Desktop, Szene {name:<18} {:?} {:?} {:>6.1} Bilder/s   {}",
                state.screen.size(),
                state.screen.output.kind,
                (state.pacing.count() - before) as f32 / begin.elapsed().as_secs_f32(),
                if right { "ok" } else { "FEHLER" }
            );
            ok &= right;
        }
        let started = Instant::now();
        self.change_window(events, false);
        self.wait_for_window()?;
        println!(
            "Wechsel auf den Desktop in {there:.2} s, zurück in {:.2} s",
            started.elapsed().as_secs_f32()
        );
        self.draw()?;
        Ok(ok && self.state.as_ref().is_some_and(|state| state.desktop.is_none()))
    }

    /// Teil des Selbsttests: blendet durch alle Modi und lässt dann die Automatik wechseln.
    fn check_changes(&mut self) -> Result<bool, String> {
        let mut times = Vec::new();
        for index in 0..modes::KEYED {
            if let Some(state) = &mut self.state {
                state.pacing.focused = true;
                state.select(index);
            }
            let started = Instant::now();
            while started.elapsed().as_secs_f32() < FADE_SECONDS + 0.05 {
                let before = Instant::now();
                self.draw()?;
                times.push(before.elapsed().as_secs_f32() * 1e3);
            }
        }
        times.sort_by(f32::total_cmp);
        println!(
            "Überblenden durch alle Modi: Bild im Mittel {:.1} ms, 99 % unter {:.1} ms, längstes {:.1} ms",
            times.iter().sum::<f32>() / times.len() as f32,
            times[times.len() * 99 / 100],
            times[times.len() - 1],
        );
        (self.settings.auto, self.settings.auto_seconds) = (true, 0.1);
        let started = Instant::now();
        let mut changed = false;
        while !changed && started.elapsed().as_secs_f32() < 1.0 {
            if let Some(state) = &mut self.state {
                state.visual.presence = 1.0;
                changed = state.current == 0;
            }
            self.draw()?;
        }
        self.settings.auto = false;
        println!(
            "Automatik wechselt vom letzten zum ersten Modus   {}",
            if changed { "ok" } else { "FEHLER" }
        );
        Ok(changed)
    }

    fn draw(&mut self) -> Result<(), String> {
        let Some(state) = &mut self.state else { return Ok(()) };
        let now = Instant::now();
        if now >= state.next_display_check {
            state.next_display_check = now + DISPLAY_CHECK;
            if cfg!(debug_assertions) {
                state.refresh_shaders();
            }
            if state.screen.follow_display(&state.gpu, self.settings.hdr_peak)? {
                state.renderer.set_output(&state.gpu, state.screen.output);
            }
        }
        if now >= state.next_desktop_check {
            state.next_desktop_check = now + DESKTOP_CHECK;
            state.check_desktop();
        }
        let Some(image) = state.screen.next_image(&state.gpu) else {
            state.pacing.skipped();
            return Ok(());
        };
        let dt = state.pacing.drawn();
        let age = match &mut self.source {
            Some(source) => {
                let device = device_of(&source.state()).map(|device| device.id);
                let delay = device.and_then(|id| self.settings.sound.delay_ms.get(&id).copied());
                let State { visual, modes, gpu, .. } = state;
                source.poll(delay.unwrap_or(0.0) / 1e3, |frame| {
                    visual.feed(frame);
                    modes.iter_mut().for_each(|mode| mode.feed(gpu, visual));
                })
            }
            None => 0.0,
        };
        state.visual.advance(dt, age);
        state.renderer.bloom = self.settings.bloom;
        state.renderer.backdrop = self.settings.backdrop;
        state.renderer.see_through = state.strength();
        state.renderer.shade = self.settings.desktop.shade;
        state.tick(dt, self.settings.window.fullscreen && state.desktop.is_none());
        state.switch(dt, &self.settings);

        if let Some(song) = self.media.as_ref().and_then(Media::poll) {
            state.new_song(song, &self.settings, &self.palettes);
        }

        let outside = Outside {
            settings: &mut self.settings,
            presets: &mut self.presets,
            palettes: &mut self.palettes,
            notice: self.notice.as_ref(),
            source: self.source.as_ref(),
            controls: self.media.as_ref().and_then(Media::controls),
            update: self.updater.state(),
        };
        let actions = state.compose(&image, dt, outside);
        state.window.pre_present_notify();
        state.gpu.queue.present(image);
        for action in actions {
            match (action, &mut self.source, &self.media) {
                (Action::SelectDevice(device), Some(source), _) => {
                    self.settings.sound.device.clone_from(&device);
                    source.select(choice(device));
                }
                (Action::Music(command), _, Some(media)) => media.send(command),
                (Action::Desktop(on), ..) => self.wanted = Some(on),
                (Action::SearchUpdate, ..) => self.updater.search(),
                (Action::InstallUpdate, ..) => self.updater.install(),
                (action, ..) => state.perform(action, &mut self.settings, &self.palettes),
            }
        }
        Ok(())
    }
}

/// Was außerhalb des Fensters lebt und beim Zeichnen gebraucht wird.
struct Outside<'a> {
    settings: &'a mut Settings,
    presets: &'a mut Library<Preset>,
    palettes: &'a mut Library<Palette>,
    notice: Option<&'a String>,
    source: Option<&'a Source>,
    controls: Option<Controls>,
    update: update::State,
}

/// Das gewählte Gerät, auch wenn es gerade exklusiv belegt ist.
fn device_of(state: &CaptureState) -> Option<DeviceInfo> {
    match state {
        CaptureState::Running { device, .. } | CaptureState::ExclusiveInUse { device } => {
            Some(device.clone())
        }
        _ => None,
    }
}

fn format_text(rate: u32, bits: u16) -> String {
    format!("{} kHz, {bits} Bit", f64::from(rate) / 1e3).replace('.', ",")
}

/// Gerät und Format, solange Ton ankommt.
fn running(state: &CaptureState) -> Option<(DeviceInfo, String)> {
    let CaptureState::Running { device, format } = state else { return None };
    Some((device.clone(), format_text(format.rate, format.bits)))
}

/// Liegt der Punkt auf einem vorhandenen Monitor?
fn on_screen(events: &ActiveEventLoop, [x, y]: [i32; 2]) -> bool {
    events.available_monitors().any(|monitor| {
        let (at, size) = (monitor.position(), monitor.size());
        // Etwas Rand, damit die Titelleiste greifbar bleibt.
        (at.x - 20..at.x + size.width as i32 - 100).contains(&x)
            && (at.y - 20..at.y + size.height as i32 - 100).contains(&y)
    })
}

impl State {
    /// Auf dem Desktop schweben nur Szenen aus Staub.
    fn allows(&self, index: usize) -> bool {
        self.desktop.is_none() || self.modes[index].floats()
    }

    /// Nächster oder voriger Modus für Pfeiltasten und Automatik. Das Testbild erreicht man so nicht, von dort aus geht
    /// es vorn oder hinten weiter.
    fn neighbour(&self, forward: bool) -> usize {
        let step = |index: usize| match forward {
            true if index + 1 < modes::KEYED => index + 1,
            true => 0,
            false => index.checked_sub(1).unwrap_or(modes::KEYED - 1),
        };
        let mut index = step(self.current);
        while index != self.current && !self.allows(index) {
            index = step(index);
        }
        index
    }

    /// Holt die Szene zum Anordnen nach vorn oder legt sie zurück auf den Desktop. Im Fenster passiert nichts.
    fn arrange(&mut self, on: bool) {
        let Some(desktop) = &mut self.desktop else { return };
        desktop.arrange(&self.window, on);
        (self.pacing.focused, self.pacing.hidden) = (on, false);
        self.dragging = false;
        if on {
            self.bar.touched();
        } else {
            self.bar.hide();
        }
    }

    fn check_desktop(&mut self) {
        let Some(desktop) = &mut self.desktop else { return };
        self.pacing.hidden = !desktop.settle(&self.window);
        let rate = self.window.current_monitor().and_then(|monitor| monitor.refresh_rate_millihertz());
        self.pacing.background = pacing::even_step(rate.unwrap_or(0));
    }

    /// Wie stark die Szene auf dem Desktop leuchtet. Ohne Musik bleibt er leer, nur beim Anordnen nicht.
    fn strength(&self) -> Option<f32> {
        let desktop = self.desktop.as_ref()?;
        let there = (self.visual.presence / 0.3).min(1.0);
        Some(if desktop.is_arranging() { 1.0 } else { there * there * (3.0 - 2.0 * there) })
    }

    fn select(&mut self, index: usize) {
        if !self.allows(index) {
            return;
        }
        if index != self.current {
            self.fade = Some((self.current, 0.0));
            self.current = index;
        }
        self.label_time = LABEL_SECONDS;
    }

    fn drag(&mut self, by: [f32; 2]) {
        self.modes[self.current].drag(&mut self.params[self.current], by);
    }

    fn wheel(&mut self, steps: f32) {
        self.modes[self.current].wheel(&mut self.params[self.current], steps);
    }

    fn toggle_panel(&mut self, panel: Panel) {
        self.bar.toggle(panel);
        self.panel_changed();
    }

    /// Geräte kommen und gehen, deshalb beim Öffnen neu lesen.
    fn panel_changed(&mut self) {
        if self.bar.panel() == Some(Panel::Settings) {
            self.devices = gt_audio::output_devices().unwrap_or_default();
        }
    }

    /// `None` schaltet um.
    fn set_fullscreen(&mut self, settings: &mut Settings, on: Option<bool>) {
        if self.desktop.is_some() {
            return;
        }
        let on = on.unwrap_or(!settings.window.fullscreen);
        if on && !settings.window.fullscreen {
            settings.window.size = self.window.inner_size().into();
            settings.window.position = self.window.outer_position().ok().map(Into::into);
        }
        settings.window.fullscreen = on;
        let monitor = self.window.current_monitor();
        self.window.set_fullscreen(on.then_some(Fullscreen::Borderless(monitor)));
    }

    fn move_to(&mut self, settings: &Settings, name: &str) {
        let Some(monitor) = find_monitor(self.window.available_monitors(), name) else { return };
        if settings.window.fullscreen && self.desktop.is_none() {
            self.window.set_fullscreen(Some(Fullscreen::Borderless(Some(monitor))));
        } else {
            let (at, room, size) = (monitor.position(), monitor.size(), self.window.outer_size());
            let center = |start: i32, room: u32, size: u32| start + (room as i32 - size as i32).max(0) / 2;
            self.window.set_outer_position(PhysicalPosition::new(
                center(at.x, room.width, size.width),
                center(at.y, room.height, size.height),
            ));
        }
    }

    fn perform(&mut self, action: Action, settings: &mut Settings, palettes: &Library<Palette>) {
        match action {
            Action::SelectMode(index) => self.select(index),
            Action::Fullscreen(on) => self.set_fullscreen(settings, Some(on)),
            Action::MoveToMonitor(name) => self.move_to(settings, &name),
            Action::DesktopDone => self.arrange(false),
            // Dafür braucht es eine Tonquelle, einen Player oder das ganze Programm.
            Action::SelectDevice(_) | Action::Music(_) | Action::Desktop(_) => {}
            Action::SearchUpdate | Action::InstallUpdate => {}
            Action::PaletteChosen => self.color(settings, palettes, true),
            Action::PaletteEdited => self.color(settings, palettes, false),
        }
    }

    fn new_song(&mut self, song: Song, settings: &Settings, palettes: &Library<Palette>) {
        // Ein nachgereichtes Cover ist kein neues Stück.
        if self.title.as_ref().is_some_and(|old| !old.is(&song)) {
            self.visual.mood.new_song();
        }
        self.cover = song.cover.as_ref().and_then(cover::stops);
        self.renderer.set_cover(song.cover.as_ref(), false);
        set_accent(&self.renderer.overlay.context, self.cover.as_deref().and_then(cover::accent));
        self.color(settings, palettes, true);
        Title::update(&mut self.title, &self.renderer.overlay.context, song);
    }

    /// Gibt jedem Modus die Farben, die jetzt für ihn gelten.
    fn color(&mut self, settings: &Settings, palettes: &Library<Palette>, soft: bool) {
        for (mode, colors) in self.modes.iter().zip(&mut self.colors) {
            let id = settings.palette_of(mode.as_ref());
            let default = mode.default_palette();
            colors.set(colors::table(id, default, &palettes.items, self.cover.as_deref()), soft);
        }
    }

    /// Automatischer Wechsel, solange niemand das Programm bedient.
    fn switch(&mut self, dt: f32, settings: &Settings) {
        if !settings.auto || self.bar.panel().is_some() || self.dragging {
            self.auto.touched();
        } else if self.auto.step(dt, settings.auto_seconds, &self.visual) {
            self.select(self.neighbour(true));
        }
    }

    fn refresh_shaders(&mut self) {
        let modes = self.modes.iter_mut().filter_map(|mode| mode.refresh_shaders(&self.gpu));
        self.shader_error = self.renderer.refresh_shaders(&self.gpu).into_iter().chain(modes).next();
    }

    /// Zeitgeber für Überblendung, Beschriftung und Mauszeiger.
    fn tick(&mut self, dt: f32, fullscreen: bool) {
        if let Some((_, progress)) = &mut self.fade {
            *progress += dt / FADE_SECONDS;
            if *progress >= 1.0 {
                self.fade = None;
            }
        }
        self.label_time = (self.label_time - dt).max(0.0);
        self.notice_time = (self.notice_time - dt).max(0.0);
        self.colors.iter_mut().for_each(|colors| colors.advance(dt));
        if let Some(title) = &mut self.title {
            title.advance(dt);
        }
        if self.desktop.as_ref().is_some_and(Desktop::is_arranging) {
            self.bar.touched();
        }
        self.bar.advance(dt, &self.renderer.overlay.context);
        let visible = self.bar.is_visible() || !fullscreen;
        if visible != self.cursor_visible {
            self.window.set_cursor_visible(visible);
            self.cursor_visible = visible;
        }
    }

    fn labels(&self) -> (Vec<Label>, f32) {
        let alpha = if self.labels_always { 1.0 } else { self.label_time.min(1.0) };
        if alpha <= 0.0 || self.desktop.is_some() {
            return (Vec::new(), 0.0);
        }
        let layout = Layout::new(self.screen.size());
        (self.modes[self.current].labels(layout, &self.params[self.current], &self.visual), alpha)
    }

    /// Was unter der Maus liegt, solange sie bewegt wird.
    fn reading(&self) -> Option<Label> {
        if self.desktop.is_some() {
            return None;
        }
        let over_bar = self.renderer.overlay.context.is_pointer_over_egui();
        let pos = self.cursor.filter(|_| self.bar.is_visible() && !over_bar)?;
        let layout = Layout::new(self.screen.size());
        let text = self.modes[self.current].read(pos, layout, &self.params[self.current], &self.visual)?;
        // Am rechten Rand steht der Text links von der Maus.
        let (side, align) = if pos[0] > 0.8 * layout.size[0] {
            (-1.0, egui::Align2::RIGHT_BOTTOM)
        } else {
            (1.0, egui::Align2::LEFT_BOTTOM)
        };
        let gap = 14.0 * layout.scale.max(0.6);
        Some(Label { pos: [pos[0] + side * gap, pos[1] - gap], text, align, size: 1.2 })
    }

    fn compose(
        &mut self,
        image: &wgpu::SurfaceTexture,
        dt: f32,
        Outside { settings, presets, palettes, notice, source, controls, update }: Outside,
    ) -> Vec<Action> {
        let size = self.screen.size();
        let layout = Layout::new(size);
        let (labels, alpha) = self.labels();
        let context = self.renderer.overlay.context.clone();
        // Auf dem Desktop stehen keine Texte, erst beim Anordnen gibt es wieder Meldungen.
        let arranging = self.desktop.as_ref().map(Desktop::is_arranging);
        let above_bar = (Bar::top(&context) - 60.0) * context.pixels_per_point();
        // Hinweise und Ablesewerte blenden nicht mit der Beschriftung aus.
        let problem = source.filter(|_| arranging != Some(false)).and_then(Source::problem);
        let moving = if arranging.is_some() {
            "Das Fenster öffnet sich …"
        } else {
            "Die Szene kommt auf den Desktop …"
        };
        let problem = self.moving.then(|| moving.to_owned()).or(problem).map(|text| Label {
            pos: [
                0.5 * layout.size[0],
                if self.bar.is_visible() { above_bar } else { 0.92 * layout.size[1] },
            ],
            text,
            align: egui::Align2::CENTER_CENTER,
            size: 1.2,
        });
        let extra: Vec<Label> = self.reading().into_iter().chain(problem).collect();
        let notice = notice.filter(|_| self.bar.panel().is_some() || self.notice_time > 0.0);
        let error = self.shader_error.as_ref().or(notice).filter(|_| arranging != Some(false)).cloned();
        let title = self.title.as_ref().filter(|title| settings.titles && title.alpha() > 0.0);
        let title = title.filter(|_| arranging.is_none());
        let mut actions = Vec::new();
        let any = !labels.is_empty() || !extra.is_empty() || error.is_some() || title.is_some();
        if self.bar.panel() != Some(Panel::Colors) {
            self.form.write_unsaved(palettes);
        }
        // Ein Durchlauf mehr nach dem Schließen, sonst hielte egui die Maus weiter für seine. Und ohne Abholen würden sich
        // die Eingaben stauen und beim nächsten Öffnen alle auf einmal wirken.
        let shown = self.bar.is_visible() || any || arranging == Some(true);
        let panel = self.bar.panel();
        let waiting = !self.input.egui_input().events.is_empty();
        let ui = (shown || self.ui_shown || waiting).then(|| {
            let (device, format) = source.and_then(|source| running(&source.state())).unzip();
            let device = device.or_else(|| device_of(&source?.state()));
            let status = Status {
                devices: self.devices.clone(),
                device,
                format: format.unwrap_or_default(),
                fps: self.pacing.fps(),
                output: self.screen.output.kind,
                peak_nits: self.screen.output.peak_nits,
                monitors: self.window.available_monitors().filter_map(|m| m.name()).collect(),
                current_monitor: self.window.current_monitor().and_then(|m| m.name()),
                error,
                update,
            };
            let raw = self.input.take_egui_input(&self.window);
            let output = context.run_pass(raw, |context| {
                if arranging == Some(true) {
                    desktop::draw_frame(context, self.cursor);
                }
                draw_labels(context, &labels, layout, alpha);
                draw_labels(context, &extra, layout, 1.0);
                if let Some(title) = title {
                    // In der Leiste steht der Titel schon.
                    title.draw(context, layout, 1.0 - self.bar.alpha());
                }
                let content = bar::Content {
                    modes: &self.modes,
                    thumbnails: &self.thumbnails,
                    current: self.current,
                    title: self.title.as_ref(),
                    controls,
                    fullscreen: settings.window.fullscreen,
                    desktop: arranging.is_some(),
                };
                // egui wiederholt einen Durchlauf manchmal, dann zählt auch der erste.
                actions.extend(self.bar.show(context, &content));
                if let Some(panel) = self.bar.panel() {
                    let model = Model {
                        settings,
                        modes: &self.modes,
                        current: self.current,
                        params: &mut self.params[self.current],
                        labels: &mut self.labels_always,
                        presets,
                        palettes,
                        colors: self.colors[self.current].shown(),
                        cover: self.cover.as_deref(),
                        form: &mut self.form,
                    };
                    actions.extend(menu::show(context, panel, self.bar.alpha(), model, &status));
                } else if let Some(error) = &status.error {
                    let corner = egui::pos2(16.0, 16.0);
                    let painter = context.layer_painter(egui::LayerId::background());
                    let red = egui::Color32::from_rgb(255, 120, 100);
                    painter.text(corner, egui::Align2::LEFT_TOP, error, egui::FontId::monospace(14.0), red);
                }
            });
            self.input.handle_platform_output(&self.window, output.platform_output.clone());
            output
        });
        if self.bar.panel() != panel {
            self.panel_changed();
        }
        self.ui_shown = shown;

        let view = image.texture.create_view(&Default::default());
        let mix = self.fade.map_or(1.0, |(_, progress)| progress * progress * (3.0 - 2.0 * progress));
        let mut layers = Vec::with_capacity(2);
        let shown = self.fade.map(|(old, _)| old).into_iter().chain([self.current]);
        let mut modes: Vec<_> = self.modes.iter_mut().map(Some).collect();
        for index in shown {
            // Jeder Modus kommt höchstens einmal vor, denn überblendet wird nur zwischen verschiedenen.
            if let Some(mode) = modes[index].take() {
                layers.push(Layer {
                    mode: mode.as_mut(),
                    params: &self.params[index],
                    palette: self.colors[index].shown(),
                });
            }
        }
        self.renderer.render(&self.gpu, size, &view, &mut layers, mix, &self.visual, dt, ui);
        actions
    }
}
