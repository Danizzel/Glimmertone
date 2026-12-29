//! Dauertest: bedient das Programm im Zeitraffer, während `dauertest.ps1` von außen Speicher und Handles misst.

use std::time::{Duration, Instant};

use gt_audio::DeviceChoice;
use winit::dpi::PhysicalSize;

use super::{State, library::Library, media::Song, menu::Panel, settings::Settings, source::Source};
use crate::{
    cover::Image,
    palette::{PALETTES, Palette},
};

const SIZES: [[u32; 2]; 3] = [[1600, 900], [2560, 1440], [1280, 720]];

pub struct Endurance {
    start: Instant,
    length: Duration,
    /// Gerät, auf dem der Testplayer spielt.
    home: DeviceChoice,
    /// Wie oft jede Handlung schon dran war.
    done: [u32; 7],
    /// Wechsel zwischen Fenster und Desktop.
    moves: u32,
    /// Bilder bis jetzt und der Zählerstand des Fensters beim letzten Mal. Jedes neue Fenster zählt von vorn.
    frames: u32,
    counted: Option<u32>,
}

impl Endurance {
    pub fn new(minutes: f32, home: DeviceChoice) -> Self {
        let length = Duration::from_secs_f32(60.0 * minutes);
        Self { start: Instant::now(), length, home, done: [0; 7], moves: 0, frames: 0, counted: None }
    }

    /// Liefert `true`, wenn die Zeit um ist.
    pub fn step(
        &mut self,
        state: &mut State,
        settings: &mut Settings,
        palettes: &Library<Palette>,
        source: Option<&Source>,
        wanted: &mut Option<bool>,
    ) -> bool {
        // Volle Bildrate, auch ohne Fokus.
        state.pacing.focused = true;
        let mut due = |index: usize, every: f32| {
            let count = (self.start.elapsed().as_secs_f32() / every) as u32;
            let new = count > self.done[index];
            self.done[index] = count;
            new.then_some(count as usize)
        };
        if let Some(n) = due(0, 1.7) {
            state.select(n % state.modes.len());
        }
        if let Some(n) = due(1, 2.3) {
            // Leiste und Tafeln der Reihe nach, jedes vierte Mal nichts davon.
            state.bar.hide();
            if let Some(panel) = [Panel::Adjust, Panel::Colors, Panel::Settings].get(n % 4) {
                state.toggle_panel(*panel);
            }
        }
        if let Some(n) = due(2, 3.1) {
            state.new_song(song(n), settings, palettes);
        }
        if let Some(n) = due(3, 4.3) {
            let palette = &PALETTES[n % PALETTES.len()];
            settings.set_palette(state.modes[state.current].as_ref(), Some(&palette.id));
            state.color(settings, palettes, true);
        }
        if let Some(n) = due(4, 7.9) {
            let _ = state.window.request_inner_size(PhysicalSize::<u32>::from(SIZES[n % SIZES.len()]));
        }
        if let (Some(n), Some(source)) = (due(5, 5.3), source) {
            let other = state.devices.get(n / 2 % state.devices.len().max(1)).filter(|_| n % 2 == 1);
            source.select(other.map_or(self.home.clone(), |device| DeviceChoice::Id(device.id.clone())));
        }
        // Nur ganz am Anfang: Der Speicher eines neuen Fensters pendelt sich erst nach zwei Minuten ein, und beim Öffnen über Vulkan
        // behält der Treiber jedes Mal 3 Handles und 0,7 MB (gemessen, über DX12 nichts).
        if due(6, 13.0).is_some() && (8 * self.start.elapsed() < self.length || state.desktop.is_some()) {
            *wanted = Some(state.desktop.is_none());
            self.moves += 1;
        }
        let count = state.pacing.count();
        let before = self.counted.replace(count).unwrap_or(count);
        self.frames += if count < before { count } else { count - before };
        if self.start.elapsed() < self.length {
            return false;
        }
        let rate = f64::from(self.frames) / self.length.as_secs_f64();
        println!(
            "{rate:.1} Bilder/s im Mittel, {} Moduswechsel, {} Gerätewechsel, {} Wechsel zwischen Fenster und Desktop",
            self.done[0], self.done[5], self.moves
        );
        true
    }
}

/// Erfundener Titel mit einfarbigem Cover.
fn song(number: usize) -> Song {
    let color = [[200, 60, 40, 255], [40, 90, 210, 255], [90, 90, 90, 255], [40, 170, 90, 255]][number % 4];
    let cover = Image { size: [256, 256], pixels: color.repeat(256 * 256) };
    Song { title: format!("Testtitel {number}"), artist: "Testband".into(), cover: Some(cover) }
}
