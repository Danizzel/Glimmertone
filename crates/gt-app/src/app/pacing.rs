//! Bildrate: vorne im Takt des Monitors, im Hintergrund und bei Stille gedrosselt.

use std::time::{Duration, Instant};

use super::{State, settings::Settings};

const BACKGROUND: Duration = Duration::from_nanos(1_000_000_000 / 60);
/// Stille: Das Bild steht, nur die Rückkehr der Musik muss schnell auffallen.
const IDLE: Duration = Duration::from_millis(66);
const HIDDEN: Duration = Duration::from_millis(250);

pub struct Pacing {
    pub focused: bool,
    pub hidden: bool,
    /// Abstand der Bilder ohne Fokus.
    pub background: Duration,
    last: Instant,
    /// Geplanter Zeitpunkt des nächsten gedrosselten Bildes.
    due: Instant,
    average: f32,
    frames: u32,
}

impl Default for Pacing {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            focused: true,
            hidden: false,
            background: BACKGROUND,
            last: now,
            due: now,
            average: 1.0 / 60.0,
            frames: 0,
        }
    }
}

/// Ein ganzer Teil der Bildrate des Monitors, aber nie unter 60 Bildern pro Sekunde. So steht jedes Bild gleich lang,
/// bei 165 Hz zum Beispiel genau zwei Takte. Die Bildrate kommt von Windows in Tausendstel Hertz.
pub fn even_step(rate: u32) -> Duration {
    let rate = f64::from(rate) / 1e3;
    let every = (rate / 59.0).floor().max(1.0);
    if rate > 0.0 { Duration::from_secs_f64(every / rate) } else { BACKGROUND }
}

impl Pacing {
    /// `None` = jetzt zeichnen, sonst der Zeitpunkt des nächsten Bildes.
    pub fn next(&mut self, idle: bool) -> Option<Instant> {
        let step = match (self.hidden, idle, self.focused) {
            (true, ..) => HIDDEN,
            (_, true, _) => IDLE,
            (_, _, false) => self.background,
            _ => return None,
        };
        let now = Instant::now();
        if now < self.due.min(self.last + step) {
            return Some(self.due.min(self.last + step));
        }
        // Am geplanten Raster bleiben, damit sich kleine Verspätungen nicht summieren.
        self.due = (self.due + step).max(now);
        None
    }

    /// Bild gezeichnet: liefert die Zeit seit dem letzten in Sekunden.
    pub fn drawn(&mut self) -> f32 {
        let dt = self.last.elapsed().as_secs_f32();
        self.last = Instant::now();
        self.frames = self.frames.wrapping_add(1);
        self.average += (dt - self.average) * 0.05;
        // Nach einer Pause (Fenster verschoben, Rechner schlief) nicht vorspulen.
        dt.min(0.1)
    }

    /// Kein Bild möglich, etwa bei minimiertem Fenster.
    pub fn skipped(&mut self) {
        self.due = Instant::now() + IDLE;
        std::thread::sleep(Duration::from_millis(5));
    }

    /// Gezeichnete Bilder seit dem Start.
    pub fn count(&self) -> u32 {
        self.frames
    }

    pub fn fps(&self) -> f32 {
        1.0 / self.average.max(1e-4)
    }
}

/// Geht alle Monitore im Fenster und im Vollbild durch und misst die Bildrate.
#[derive(Default)]
pub struct SelfTest {
    step: usize,
    started: Option<Instant>,
    /// Beginn der Messung und Zahl der Bilder bis dahin.
    measured: Option<(Instant, u32)>,
}

impl SelfTest {
    const SETTLE: f32 = 0.7;
    const MEASURE: f32 = 1.0;

    /// Liefert `true`, wenn alles durchlaufen ist.
    pub fn step(&mut self, state: &mut State, settings: &mut Settings) -> bool {
        let names: Vec<String> = state.window.available_monitors().filter_map(|m| m.name()).collect();
        let steps = names.len() * 3;
        // Ohne Musik würde das Programm drosseln, hier zählt aber die volle Rate.
        state.visual.presence = 1.0;
        let Some(started) = self.started else {
            if self.step == steps {
                return true;
            }
            let kind = self.step % 3;
            if kind == 0 {
                state.set_fullscreen(settings, Some(false));
                state.move_to(settings, &names[self.step / 3]);
            } else if kind == 1 {
                state.set_fullscreen(settings, Some(true));
            }
            state.pacing.focused = kind != 2;
            self.started = Some(Instant::now());
            self.measured = None;
            return false;
        };
        // Das Testfenster nimmt niemandem den Fokus weg, daher hier von Hand gesetzt.
        state.pacing.focused = self.step % 3 != 2;
        if started.elapsed().as_secs_f32() < Self::SETTLE {
            return false;
        }
        let (begin, frames) = *self.measured.get_or_insert((Instant::now(), state.pacing.frames));
        let seconds = begin.elapsed().as_secs_f32();
        if seconds < Self::MEASURE {
            return false;
        }
        let kind = ["Fenster", "Vollbild", "Vollbild im Hintergrund"][self.step % 3];
        println!(
            "{:<14} {:<24} {:?} {:?} {:>6.1} Bilder/s",
            names[self.step / 3],
            kind,
            state.screen.size(),
            state.screen.output.kind,
            (state.pacing.frames - frames) as f32 / seconds,
        );
        self.step += 1;
        self.started = None;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_on_the_desktop_keep_step_with_the_monitor() {
        for (rate, wanted) in
            [(165_000, 82.5), (144_000, 72.0), (120_000, 60.0), (60_000, 60.0), (59_940, 59.94)]
        {
            let found = 1.0 / even_step(rate).as_secs_f64();
            assert!((found - wanted).abs() < 0.01, "{rate}: {found}");
        }
        assert_eq!(even_step(30_000), Duration::from_nanos(33_333_333));
        assert_eq!(even_step(0), BACKGROUND);
    }
}
