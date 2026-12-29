//! Testplayer für selbst erzeugte Prüfsignale im Shared- und Exclusive-Mode.

use std::collections::BTreeMap;
use std::env;
use std::process::ExitCode;

use gt_audio::{
    DeviceChoice, PlayConfig, PlayMode, Playback, SampleFormat, buffer_duration_ms, device_mix_format,
    find_output_device, output_devices, supported_exclusive_formats,
};
use gt_signals::{Stereo, Style};

#[derive(Clone, Copy, Debug)]
enum SignalKind {
    Tone,
    Sweep,
    Clicks,
    Song(Style),
}

impl SignalKind {
    fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "ton" => Some(Self::Tone),
            "sweep" => Some(Self::Sweep),
            "klicks" => Some(Self::Clicks),
            other => Style::from_name(other).map(Self::Song),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Tone => "ton (440 Hz)",
            Self::Sweep => "sweep (50 Hz – 10 kHz)",
            Self::Clicks => "klicks (120 BPM)",
            Self::Song(style) => style.name(),
        }
    }

    fn generate(self, rate: u32, seconds: f64) -> Stereo {
        match self {
            Self::Tone => gt_signals::tone(rate, 440.0, 1.0, 0.0, seconds),
            Self::Sweep => gt_signals::sweep(rate, 50.0, 10_000.0, 1.0, seconds),
            Self::Clicks => gt_signals::clicks(rate, 120.0, 0.25, seconds),
            Self::Song(style) => gt_signals::song(style, rate, seconds).audio,
        }
    }
}

struct Options {
    list_devices: bool,
    show_help: bool,
    device_query: Option<String>,
    mode: PlayMode,
    /// Bei mehreren Durchgängen reihum.
    formats: Vec<SampleFormat>,
    rates: Vec<u32>,
    signal: SignalKind,
    level_dbfs: f32,
    seconds: f64,
    buffer_ms: Option<f64>,
    passes: u32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            list_devices: false,
            show_help: false,
            device_query: None,
            mode: PlayMode::Shared,
            formats: Vec::new(),
            rates: vec![48_000],
            signal: SignalKind::Tone,
            level_dbfs: -30.0,
            seconds: 5.0,
            buffer_ms: None,
            passes: 1,
        }
    }
}

fn print_help() {
    println!(
        "\
testplayer – spielt selbst erzeugte Prüfsignale über WASAPI ab (keine Aufnahme)

Aufruf:
  testplayer --liste
  testplayer [OPTIONEN]

Optionen:
  --liste                   Aktive Ausgabegeräte und unterstützte Exclusive-Formate anzeigen
  --geraet <Teil des Namens> Zielgerät nach Namensteil oder ID wählen (Standard: Windows-Standardgerät)
  --modus <shared|exclusive> Ausgabemodus (Standard: shared)
  --format <16|24|24in32|32|float>
                            Sample-Format, mehrere mit Komma: jeder Durchgang nimmt das nächste (Standard: float bei shared, 16 bei exclusive)
  --rate <Hz>               Abtastrate in Hz, mehrere mit Komma wie bei --format (Standard: 48000)
  --signal <Name>           ton, sweep, klicks, elektronisch, hiphop, rock, ambient, walzer, sechsachtel
                            (Standard: ton)
  --pegel <dBFS>            Spitzenpegel in dBFS, höchstens 0 (Standard: -30)
  --sekunden <n>            Dauer in Sekunden (Standard: 5)
  --puffer-ms <n>           Gewünschte Puffergröße in ms (Standard: Gerätevorgabe)
  --durchgaenge <n>         So oft spielen, jedes Mal mit neuem Stream wie nach Pause und Play (Standard: 1)
  -h, --hilfe, --help       Diese Hilfe anzeigen"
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
    let mut opts = Options::default();
    let mut iter = args.skip(1);

    while let Some(arg) = iter.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((k, v)) if k.starts_with("--") => (k, Some(v)),
            _ => (arg.as_str(), None),
        };
        match flag {
            "-h" | "--help" | "--hilfe" => opts.show_help = true,
            "--liste" => opts.list_devices = true,
            "--geraet" => {
                opts.device_query = Some(next_value(flag, inline, &mut iter)?);
            }
            "--modus" => {
                let raw = next_value(flag, inline, &mut iter)?;
                opts.mode = match raw.trim().to_ascii_lowercase().as_str() {
                    "shared" => PlayMode::Shared,
                    "exclusive" => PlayMode::Exclusive,
                    _ => {
                        return Err(format!("Unbekannter Modus „{raw}“ (erlaubt: shared, exclusive)"));
                    }
                };
            }
            "--format" => {
                let raw = next_value(flag, inline, &mut iter)?;
                let known = raw.split(',').map(SampleFormat::from_cli_name);
                opts.formats = known.collect::<Option<_>>().ok_or_else(|| {
                    format!("Unbekanntes Format „{raw}“ (erlaubt: 16, 24, 24in32, 32, float)")
                })?;
            }
            "--rate" => {
                let raw = next_value(flag, inline, &mut iter)?;
                let rates = raw.split(',').map(|rate| rate.parse().ok().filter(|rate| *rate > 0));
                opts.rates = rates
                    .collect::<Option<_>>()
                    .ok_or_else(|| format!("Ungültige Abtastrate „{raw}“ (ganze Zahl größer als 0)"))?;
            }
            "--signal" => {
                let raw = next_value(flag, inline, &mut iter)?;
                opts.signal = SignalKind::parse(&raw).ok_or_else(|| {
                    format!(
                        "Unbekanntes Signal „{raw}“ (erlaubt: ton, sweep, klicks, elektronisch, hiphop, rock, ambient, walzer, sechsachtel)"
                    )
                })?;
            }
            "--pegel" => {
                let raw = next_value(flag, inline, &mut iter)?;
                let level: f32 = raw.parse().map_err(|_| format!("Ungültiger Pegel „{raw}“ (dBFS)"))?;
                if !level.is_finite() || level > 0.0 {
                    return Err(format!("Pegel muss endlich und höchstens 0 dBFS sein (erhalten: {raw})"));
                }
                opts.level_dbfs = level;
            }
            "--sekunden" => {
                let raw = next_value(flag, inline, &mut iter)?;
                let secs: f64 = raw.parse().map_err(|_| format!("Ungültige Dauer „{raw}“ (Sekunden)"))?;
                if !secs.is_finite() || secs <= 0.0 {
                    return Err(format!("Dauer muss größer als 0 s sein (erhalten: {raw})"));
                }
                opts.seconds = secs;
            }
            "--puffer-ms" => {
                let raw = next_value(flag, inline, &mut iter)?;
                let ms: f64 = raw.parse().map_err(|_| format!("Ungültige Puffergröße „{raw}“ (ms)"))?;
                if !ms.is_finite() || ms <= 0.0 {
                    return Err(format!("Puffergröße muss größer als 0 ms sein (erhalten: {raw})"));
                }
                opts.buffer_ms = Some(ms);
            }
            "--durchgaenge" => {
                let raw = next_value(flag, inline, &mut iter)?;
                opts.passes = raw
                    .parse()
                    .ok()
                    .filter(|passes| *passes > 0)
                    .ok_or_else(|| format!("Ungültige Zahl der Durchgänge „{raw}“"))?;
            }
            _ => return Err(format!("Unbekannte Option „{arg}“")),
        }
    }
    Ok(opts)
}

fn run_list() -> Result<(), String> {
    let devices = output_devices().map_err(|e| e.to_string())?;
    if devices.is_empty() {
        println!("Keine aktiven Ausgabegeräte gefunden.");
        return Ok(());
    }

    for dev in devices {
        let marker = if dev.is_default { " [Standard]" } else { "" };
        println!("{}{marker}", dev.name);
        println!("  ID: {}", dev.id);
        match device_mix_format(&DeviceChoice::Id(dev.id.clone())) {
            Ok((_, mix)) => {
                println!(
                    "  Mischformat (Shared): {} Hz, {} Kanäle, {} Bit",
                    mix.rate, mix.channels, mix.bits
                );
            }
            Err(err) => println!("  Mischformat (Shared): nicht lesbar ({err})"),
        }
        match supported_exclusive_formats(&dev.id) {
            Ok(formats) if formats.is_empty() => {
                println!("  Exclusive (Stereo): keine unterstützten Formate gefunden");
            }
            Ok(formats) => {
                let mut by_rate: BTreeMap<u32, Vec<&'static str>> = BTreeMap::new();
                for entry in formats {
                    by_rate.entry(entry.rate).or_default().push(entry.format.cli_name());
                }
                println!("  Exclusive (Stereo):");
                for (rate, names) in by_rate {
                    println!("    {rate:>6} Hz: {}", names.join(", "));
                }
            }
            Err(err) => println!("  Exclusive (Stereo): Prüfung fehlgeschlagen ({err})"),
        }
    }
    Ok(())
}

fn run_play(opts: Options) -> Result<(), String> {
    let device = match &opts.device_query {
        Some(query) => DeviceChoice::Id(find_output_device(query).map_err(|e| e.to_string())?.id),
        None => DeviceChoice::Default,
    };
    let default = match opts.mode {
        PlayMode::Shared => SampleFormat::Float32,
        PlayMode::Exclusive => SampleFormat::Pcm16,
    };
    let sounds: Vec<Stereo> = opts
        .rates
        .iter()
        .map(|rate| {
            let mut stereo = opts.signal.generate(*rate, opts.seconds);
            let peak = stereo.peak();
            if peak > 0.0 {
                stereo.scale(10_f32.powf(opts.level_dbfs / 20.0) / peak);
            }
            stereo
        })
        .collect();
    let play = |pass: usize| {
        let i = pass % sounds.len();
        let format = opts.formats.get(pass % opts.formats.len().max(1)).copied().unwrap_or(default);
        let (mode, rate, buffer_ms) = (opts.mode, opts.rates[i], opts.buffer_ms);
        let config = PlayConfig { device: device.clone(), mode, format, rate, buffer_ms };
        Playback::start(config, sounds[i].left.clone(), sounds[i].right.clone())
    };
    let last = opts.passes as usize - 1;
    for pass in 0..last {
        play(pass).and_then(Playback::wait).map_err(|e| e.to_string())?;
    }
    let playback = play(last).map_err(|e| e.to_string())?;
    let info = playback.info().clone();
    let mode_text = match info.mode {
        PlayMode::Shared => "Shared",
        PlayMode::Exclusive => "Exclusive",
    };
    let timing_text = if info.event_driven { "ereignisgesteuert" } else { "Polling" };
    println!(
        "Spiele {} ({:.1} s, {:.1} dBFS Spitze) auf „{}“",
        opts.signal.label(),
        opts.seconds,
        opts.level_dbfs,
        info.device.name,
    );
    println!(
        "  Modus: {mode_text} ({timing_text}) | Format: {} @ {} Hz | Puffer: {} Frames ({:.1} ms)",
        info.format,
        info.rate,
        info.buffer_frames,
        buffer_duration_ms(info.buffer_frames, info.rate),
    );

    playback.wait().map_err(|e| e.to_string())?;
    println!("Wiedergabe beendet.");
    Ok(())
}

fn main() -> ExitCode {
    let opts = match parse_args(env::args()) {
        Ok(opts) => opts,
        Err(msg) => {
            eprintln!("Fehler: {msg}");
            eprintln!("Hilfe mit: testplayer --hilfe");
            return ExitCode::FAILURE;
        }
    };

    if opts.show_help {
        print_help();
        return ExitCode::SUCCESS;
    }

    let res = if opts.list_devices { run_list() } else { run_play(opts) };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("Fehler: {msg}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Options, String> {
        parse_args(args.iter().map(|s| (*s).to_owned()))
    }

    #[test]
    fn defaults_and_all_flags_parse_cleanly() {
        let defaults = parse(&["testplayer"]).unwrap();
        assert_eq!(defaults.mode, PlayMode::Shared);
        assert_eq!(defaults.rates, [48_000]);
        assert_eq!(defaults.level_dbfs, -30.0);
        assert_eq!(defaults.seconds, 5.0);
        assert_eq!(defaults.buffer_ms, None);

        let full = parse(&[
            "testplayer",
            "--geraet",
            "CABLE Input",
            "--modus",
            "exclusive",
            "--format",
            "24in32,16",
            "--rate",
            "96000,44100",
            "--signal",
            "sechsachtel",
            "--pegel",
            "-42.5",
            "--sekunden",
            "2.5",
            "--puffer-ms=12",
            "--durchgaenge=3",
        ])
        .unwrap();
        assert_eq!(full.device_query.as_deref(), Some("CABLE Input"));
        assert_eq!(full.mode, PlayMode::Exclusive);
        assert_eq!(full.formats, [SampleFormat::Pcm24In32, SampleFormat::Pcm16]);
        assert_eq!(full.rates, [96_000, 44_100]);
        assert_eq!(full.level_dbfs, -42.5);
        assert_eq!(full.seconds, 2.5);
        assert_eq!(full.buffer_ms, Some(12.0));
        assert_eq!((defaults.passes, full.passes), (1, 3));

        for name in
            ["ton", "sweep", "klicks", "elektronisch", "hiphop", "rock", "ambient", "walzer", "sechsachtel"]
        {
            assert!(SignalKind::parse(name).is_some(), "Signal {name} fehlt");
        }
    }

    #[test]
    fn invalid_arguments_are_rejected() {
        assert!(parse(&["testplayer", "--pegel", "1"]).is_err());
        assert!(parse(&["testplayer", "--sekunden", "0"]).is_err());
        assert!(parse(&["testplayer", "--puffer-ms", "-2"]).is_err());
        assert!(parse(&["testplayer", "--modus", "falsch"]).is_err());
        assert!(parse(&["testplayer", "--format", "8"]).is_err());
        assert!(parse(&["testplayer", "--format", "16,8"]).is_err());
        assert!(parse(&["testplayer", "--rate", "44100,0"]).is_err());
        assert!(parse(&["testplayer", "--durchgaenge", "0"]).is_err());
        assert!(parse(&["testplayer", "--unbekannt"]).is_err());
    }
}
