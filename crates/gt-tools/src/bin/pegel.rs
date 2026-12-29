//! Zeigt Zustand, Format und Spitzenpegel L/R des WASAPI-Loopbacks zweimal je Sekunde.

use std::env;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use gt_audio::{Capture, CaptureState, DeviceChoice, find_output_device};

/// Untergrenze der Pegelanzeige in dBFS (wie in `gt-core`).
const LEVEL_FLOOR_DB: f32 = -120.0;
/// Ausgabeintervall: zweimal je Sekunde.
const TICK: Duration = Duration::from_millis(500);

struct Options {
    show_help: bool,
    device_query: Option<String>,
    seconds: Option<f64>,
}

fn print_help() {
    println!(
        "\
pegel – zeigt Zustand, Format und Spitzenpegel L/R des Loopbacks zweimal je Sekunde

Aufruf:
  pegel [--geraet <Teil des Namens>] [--sekunden <n>]

Optionen:
  --geraet <Teil des Namens> Ausgabegerät nach Namensteil oder ID wählen (Standard: Windows-Standardgerät)
  --sekunden <n>             Nach n Sekunden automatisch beenden (Standard: läuft bis Abbruch)
  -h, --hilfe, --help        Diese Hilfe anzeigen"
    );
}

fn next_value(
    flag: &str,
    inline: Option<&str>,
    args: &mut impl Iterator<Item = String>,
) -> Result<String, String> {
    if let Some(val) = inline {
        return Ok(val.to_owned());
    }
    args.next().ok_or_else(|| format!("Option {flag} erwartet einen Wert"))
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut opts = Options { show_help: false, device_query: None, seconds: None };
    let mut iter = args.skip(1);

    while let Some(arg) = iter.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((k, v)) if k.starts_with("--") => (k, Some(v)),
            _ => (arg.as_str(), None),
        };
        match flag {
            "-h" | "--help" | "--hilfe" => opts.show_help = true,
            "--geraet" => opts.device_query = Some(next_value(flag, inline, &mut iter)?),
            "--sekunden" => {
                let raw = next_value(flag, inline, &mut iter)?;
                let secs: f64 = raw.parse().map_err(|_| format!("Ungültige Dauer „{raw}“ (Sekunden)"))?;
                if !secs.is_finite() || secs <= 0.0 {
                    return Err(format!("Dauer muss größer als 0 s sein (erhalten: {raw})"));
                }
                opts.seconds = Some(secs);
            }
            _ => return Err(format!("Unbekannte Option „{arg}“")),
        }
    }
    Ok(opts)
}

struct PeakMeter {
    left_bits: AtomicU32,
    right_bits: AtomicU32,
    discontinuity: AtomicBool,
}

impl PeakMeter {
    fn new() -> Self {
        Self {
            left_bits: AtomicU32::new(0),
            right_bits: AtomicU32::new(0),
            discontinuity: AtomicBool::new(false),
        }
    }

    fn update(&self, samples: &[[f32; 2]], discontinuity: bool) {
        let mut max_l = 0.0_f32;
        let mut max_r = 0.0_f32;
        for &[l, r] in samples {
            max_l = max_l.max(l.abs());
            max_r = max_r.max(r.abs());
        }
        store_max_f32(&self.left_bits, max_l);
        store_max_f32(&self.right_bits, max_r);
        if discontinuity {
            self.discontinuity.store(true, Ordering::Release);
        }
    }

    fn take(&self) -> (f32, f32, bool) {
        let l = f32::from_bits(self.left_bits.swap(0, Ordering::AcqRel));
        let r = f32::from_bits(self.right_bits.swap(0, Ordering::AcqRel));
        let disc = self.discontinuity.swap(false, Ordering::AcqRel);
        (peak_to_db(l), peak_to_db(r), disc)
    }
}

fn store_max_f32(slot: &AtomicU32, value: f32) {
    if !value.is_finite() || value <= 0.0 {
        return;
    }
    let mut cur = slot.load(Ordering::Relaxed);
    while f32::from_bits(cur) < value {
        match slot.compare_exchange_weak(cur, value.to_bits(), Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => break,
            Err(actual) => cur = actual,
        }
    }
}

fn peak_to_db(peak: f32) -> f32 {
    if peak > 0.0 && peak.is_finite() { (20.0 * peak.log10()).max(LEVEL_FLOOR_DB) } else { LEVEL_FLOOR_DB }
}

fn main() -> ExitCode {
    let opts = match parse_args(env::args()) {
        Ok(opts) => opts,
        Err(msg) => {
            eprintln!("Fehler: {msg}");
            eprintln!("Hilfe mit: pegel --hilfe");
            return ExitCode::FAILURE;
        }
    };

    if opts.show_help {
        print_help();
        return ExitCode::SUCCESS;
    }

    let choice = match &opts.device_query {
        Some(query) => match find_output_device(query) {
            Ok(dev) => DeviceChoice::Id(dev.id),
            Err(err) => {
                eprintln!("Fehler: {err}");
                return ExitCode::FAILURE;
            }
        },
        None => DeviceChoice::Default,
    };

    let meter = Arc::new(PeakMeter::new());
    let cb_meter = Arc::clone(&meter);
    let capture = Capture::start(choice, move |pkt| {
        cb_meter.update(pkt.samples, pkt.discontinuity);
    });

    let started = Instant::now();
    let deadline = opts.seconds.map(|s| started + Duration::from_secs_f64(s));

    loop {
        let sleep_dur = match deadline {
            Some(end) => {
                let now = Instant::now();
                if now >= end {
                    break;
                }
                end.duration_since(now).min(TICK)
            }
            None => TICK,
        };
        thread::sleep(sleep_dur);

        let (db_l, db_r, disc) = meter.take();
        let disc_tag = if disc { " [Lücke]" } else { "" };
        match capture.state() {
            CaptureState::Starting => println!("Startet …"),
            CaptureState::Running { device, format } => {
                println!(
                    "Läuft | {} | {} Hz, {}K, {} Bit | L {:>6.1} dBFS  R {:>6.1} dBFS{disc_tag}",
                    device.name, format.rate, format.channels, format.bits, db_l, db_r
                );
            }
            CaptureState::ExclusiveInUse { device } => {
                println!("Exklusiv belegt | {}", device.name);
            }
            CaptureState::NoDevice => println!("Kein Gerät"),
            CaptureState::Error(msg) => println!("Fehler | {msg}"),
        }

        if let Some(end) = deadline
            && Instant::now() >= end
        {
            break;
        }
    }

    drop(capture);
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Options, String> {
        parse_args(args.iter().map(|s| (*s).to_owned()))
    }

    #[test]
    fn parses_device_and_duration_and_tracks_peak() {
        let opts = parse(&["pegel", "--geraet", "CABLE Input", "--sekunden", "2.5"]).unwrap();
        assert_eq!(opts.device_query.as_deref(), Some("CABLE Input"));
        assert_eq!(opts.seconds, Some(2.5));
        assert!(parse(&["pegel", "--sekunden", "0"]).is_err());

        let meter = PeakMeter::new();
        meter.update(&[[0.1, -0.5], [-0.25, 0.25]], true);
        let (l, r, disc) = meter.take();
        assert!(disc);
        assert!((l - 20.0 * 0.25_f32.log10()).abs() < 1e-3);
        assert!((r - 20.0 * 0.5_f32.log10()).abs() < 1e-3);

        // Nach `take` ist der Zähler zurückgesetzt.
        let (l2, r2, disc2) = meter.take();
        assert!(!disc2);
        assert_eq!(l2, LEVEL_FLOOR_DB);
        assert_eq!(r2, LEVEL_FLOOR_DB);
    }
}
