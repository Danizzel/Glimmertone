//! Zeichnet einen Modus mit einem Teststück als Bilder und stummen Clip, ohne Fenster.

use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Instant,
};

use gt_analysis::{Analyzer, SourceFormat};
use gt_app::{
    Backends, Gpu, Layer, Layout, Mode, Offscreen, Output, Renderer, TextureFormat, Visual,
    cover::{self, Image},
    mode, modes, palette,
};
use gt_core::FeatureFrame;
use gt_signals::{Stereo, Style, song};

const RATE: u32 = 48_000;
/// Rundgang: Sekunden je Modus und Dauer der Überblendung.
const TOUR_STEP: f64 = 2.5;
const TOUR_FADE: f32 = 0.6;
const HELP: &str = "\
bild --modus <name> [Optionen]
  --modus alle        Rundgang durch alle Modi mit Überblendung, je 2,5 s
  --stil <name>       elektronisch, hiphop, rock, ambient, walzer, sechsachtel (elektronisch)
  --signal <name>     statt eines Stücks: gegenphase, breit, akkord, gleitton, aufbau, tonleiter,
                      dicht (wie eine fertige Produktion mit Gesang und Hall)
                      (aufbau: leise Flächen, nach 12 s setzt alles ein)
  --ab <s>            Beginn im Stück (12)
  --sekunden <s>      Länge des Clips, 0 = nur Bilder (0)
  --bilder <n>        Einzelbilder, gleichmäßig über den Clip verteilt (1)
  --fps <n>           Bilder pro Sekunde (60)
  --groesse <BxH>     (1920x1080)
  --palette <name>    glut, eis, aurora, modus für feste Farben (Standard des Modus)
  --cover <png>       Albumcover für Farben und Hintergrund
  --cover-danach <png> wechselt in der Mitte des Clips zu diesem Cover
  --hintergrund <w>   Stärke des Covers dahinter, 0 bis 1 (0,5)
  --ueber <png>       durchsichtig wie auf dem Desktop, über diesem Bild
  --regler <k=v,...>  Regler des Modus
  --ohne-text         keine Beschriftung
  --aus <pfad>        Anfang der Dateinamen (out/<modus>)
  --liste             zeigt alle Modi mit Reglern
  --tempo             misst den Modus (ohne --modus alle) in der angegebenen Größe, zeichnet nichts auf
  --schnittstelle <n> dx12 (wie auf dem Desktop) oder vulkan";

struct Options {
    mode: String,
    style: Style,
    signal: Option<String>,
    start: f64,
    seconds: f64,
    stills: usize,
    fps: u32,
    size: [u32; 2],
    palette: Option<String>,
    cover: Option<Image>,
    next_cover: Option<Image>,
    backdrop: Option<f32>,
    desktop: Option<Image>,
    params: Vec<(String, f32)>,
    labels: bool,
    out: Option<PathBuf>,
    list: bool,
    speed: bool,
    backend: Option<Backends>,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut options = Self {
            mode: String::new(),
            style: Style::Electronic,
            signal: None,
            start: 12.0,
            seconds: 0.0,
            stills: 1,
            fps: 60,
            size: [1920, 1080],
            palette: None,
            cover: None,
            next_cover: None,
            backdrop: None,
            desktop: None,
            params: Vec::new(),
            labels: true,
            out: None,
            list: false,
            speed: false,
            backend: None,
        };
        while let Some(name) = args.next() {
            match name.as_str() {
                "--ohne-text" => options.labels = false,
                "--liste" => options.list = true,
                "--tempo" => options.speed = true,
                "--hilfe" | "-h" => return Err(HELP.into()),
                _ => {
                    let value = args.next().ok_or_else(|| format!("{name} braucht einen Wert"))?;
                    options
                        .set(&name, &value)
                        .ok_or_else(|| format!("{name} {value} ist ungültig\n\n{HELP}"))?;
                }
            }
        }
        if options.mode.is_empty() && !options.list && !options.speed {
            return Err(HELP.into());
        }
        Ok(options)
    }

    fn set(&mut self, name: &str, value: &str) -> Option<()> {
        match name {
            "--modus" => self.mode = value.into(),
            "--stil" => self.style = Style::from_name(value)?,
            "--signal" => self.signal = Some(value.into()),
            "--ab" => self.start = value.parse().ok()?,
            "--sekunden" => self.seconds = value.parse().ok()?,
            "--bilder" => self.stills = value.parse().ok()?,
            "--fps" => self.fps = value.parse().ok().filter(|fps| *fps > 0)?,
            "--palette" => {
                let known = value == palette::FIXED || palette::PALETTES.iter().any(|p| p.id == value);
                self.palette = Some(known.then(|| value.into())?);
            }
            "--cover" => self.cover = Some(read_png(Path::new(value))?),
            "--cover-danach" => self.next_cover = Some(read_png(Path::new(value))?),
            "--hintergrund" => self.backdrop = Some(value.parse().ok()?),
            "--ueber" => self.desktop = Some(read_png(Path::new(value))?),
            "--aus" => self.out = Some(value.into()),
            "--schnittstelle" => {
                self.backend = Some(match value {
                    "dx12" => Backends::DX12,
                    "vulkan" => Backends::VULKAN,
                    _ => return None,
                });
            }
            "--groesse" => {
                let (width, height) = value.split_once('x')?;
                self.size = [width.parse().ok()?, height.parse().ok()?];
            }
            "--regler" => {
                for pair in value.split(',') {
                    let (key, value) = pair.split_once('=')?;
                    self.params.push((key.into(), value.parse().ok()?));
                }
            }
            _ => return None,
        }
        Some(())
    }
}

fn main() {
    if let Err(message) = Options::parse(std::env::args().skip(1)).and_then(run) {
        eprintln!("{message}");
        std::process::exit(1);
    }
}

fn run(options: Options) -> Result<(), String> {
    let begin = Instant::now();
    let measuring = options.speed || options.backend.is_some();
    let gpu = if measuring { Gpu::for_measuring(options.backend)? } else { Gpu::headless()? };
    let format = TextureFormat::Rgba8Unorm;
    let mut renderer = Renderer::new(&gpu, Output::sdr(format));
    let mut all = modes::all(&renderer.setup(&gpu));
    if options.list {
        all.iter().for_each(|mode| describe(mode.as_ref()));
        return Ok(());
    }
    let tour = options.mode == "alle" || options.mode.is_empty();
    all.truncate(modes::KEYED + 1);
    if tour {
        all.truncate(modes::KEYED);
    } else {
        all.retain(|mode| mode.info().id == options.mode);
    }
    if all.is_empty() {
        return Err(format!("Modus {} gibt es nicht, siehe --liste", options.mode));
    }
    let mut params: Vec<_> = all.iter().map(|mode| mode::defaults(mode.params())).collect();
    for (key, value) in &options.params {
        let index = all[0].params().iter().position(|param| param.key == key).filter(|_| !tour);
        params[0][index.ok_or_else(|| format!("Regler {key} gibt es nicht"))?] = *value;
    }
    if options.speed {
        return measure(&gpu, &mut renderer, &mut all, &params, &options);
    }
    renderer.set_cover(options.cover.as_ref(), true);
    renderer.backdrop = options.backdrop.unwrap_or(renderer.backdrop);
    renderer.see_through = options.desktop.as_ref().map(|_| 1.0);
    let ids: Vec<_> = all
        .iter()
        .map(|mode| options.palette.as_deref().unwrap_or(mode.default_palette()).to_owned())
        .collect();
    let colors = |cover: Option<&Image>| -> Vec<_> {
        let stops = cover.and_then(cover::stops);
        ids.iter().map(|id| colors(id, stops.as_deref())).collect()
    };
    let mut palettes = colors(options.cover.as_ref());
    let mut next_cover = options.next_cover.as_ref();

    let end = options.start + options.seconds;
    let frames = analyze(&music(&options, end + 0.1)?);
    let out = options.out.clone().unwrap_or_else(|| Path::new("out").join(&options.mode));
    if let Some(folder) = out.parent().filter(|folder| !folder.as_os_str().is_empty()) {
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }

    let screen = Offscreen::new(&gpu, options.size, format);
    let view = screen.view();
    let dt = 1.0 / f64::from(options.fps);
    let clip_frames = (options.seconds * f64::from(options.fps)).round() as usize;
    let first = (options.start / dt).round() as usize;
    let last = first + clip_frames;
    let stills: Vec<usize> = (0..options.stills)
        .map(|i| first + clip_frames * i / options.stills.saturating_sub(1).max(1))
        .collect();
    let mut clip = if clip_frames > 0 { Some(Clip::start(&out, options.size, options.fps)?) } else { None };
    let mut visual = Visual::default();
    let mut queue = frames.iter().peekable();
    let mut gpu_seconds = 0.0;
    for index in 0..=last {
        let now = index as f64 * dt;
        while let Some(frame) = queue.next_if(|frame| time(frame) <= now) {
            visual.feed(frame);
            all.iter_mut().for_each(|mode| mode.feed(&gpu, &visual));
        }
        visual.advance(dt as f32, (now - time(visual.frame())) as f32);
        // Vor dem Clip wird nur kurz gezeichnet, damit Nachleuchten und Partikel eingeschwungen sind.
        if now < options.start - 3.0 {
            continue;
        }
        if let Some(cover) = next_cover.take_if(|_| now >= options.start + 0.5 * options.seconds) {
            renderer.set_cover(Some(cover), false);
            palettes = colors(Some(cover));
        }
        let shown = ((now - options.start).max(0.0) / TOUR_STEP) as usize;
        let current = shown.min(all.len() - 1);
        let since = (now - options.start - current as f64 * TOUR_STEP) as f32;
        let ui = options.labels.then(|| {
            let labels = all[current].labels(Layout::new(options.size), &params[current], &visual);
            let alpha = if tour { (2.2 - since).clamp(0.0, 1.0) } else { 1.0 };
            renderer.label_pass(options.size, &labels, alpha)
        });
        let started = Instant::now();
        let fade = (since / TOUR_FADE).clamp(0.0, 1.0);
        let first_shown = if current > 0 && fade < 1.0 { current - 1 } else { current };
        let mut layers: Vec<Layer> = all[first_shown..=current]
            .iter_mut()
            .zip(first_shown..)
            .map(|(mode, i)| Layer { mode: mode.as_mut(), params: &params[i], palette: &palettes[i] })
            .collect();
        let mix = fade * fade * (3.0 - 2.0 * fade);
        renderer.render(&gpu, options.size, &view, &mut layers, mix, &visual, dt as f32, ui);
        if index < first {
            continue;
        }
        let mut pixels = screen.read(&gpu);
        if let Some(desktop) = &options.desktop {
            lay_over(&mut pixels, options.size, desktop);
        }
        gpu_seconds += started.elapsed().as_secs_f64();
        for (number, _) in stills.iter().enumerate().filter(|(_, still)| **still == index) {
            let suffix = if stills.len() > 1 { format!("_{}", number + 1) } else { String::new() };
            save_png(&with_suffix(&out, &format!("{suffix}.png")), options.size, &pixels)?;
        }
        if let Some(clip) = clip.as_mut().filter(|_| index < last) {
            clip.write(&pixels)?;
        }
    }
    if let Some(clip) = clip {
        clip.finish()?;
    }
    println!(
        "{:.1} s gesamt, {:.2} ms je Bild mit Auslesen",
        begin.elapsed().as_secs_f64(),
        1e3 * gpu_seconds / (clip_frames + 1) as f64
    );
    Ok(())
}

fn colors(id: &str, cover: Option<&[palette::Stop]>) -> palette::Table {
    match cover {
        _ if id != palette::COVER => palette::Table::of(id, &[]),
        Some(stops) => palette::Table::new(stops).for_cover(),
        None => palette::Table::of(id, &[]).for_cover(),
    }
}

/// Legt das durchsichtige Bild über den Desktop, so wie Windows es tut: vormultipliziert und in sRGB.
fn lay_over(pixels: &mut [u8], [width, height]: [u32; 2], desktop: &Image) {
    for (index, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let [x, y] = [index as u32 % width, index as u32 / width];
        let [x, y] = [x * desktop.size[0] / width, y * desktop.size[1] / height];
        let below = &desktop.pixels[4 * (y * desktop.size[0] + x) as usize..];
        let through = 255 - u32::from(pixel[3]);
        for (over, under) in pixel.iter_mut().zip(&below[..3]) {
            *over = (u32::from(*over) + (u32::from(*under) * through + 127) / 255).min(255) as u8;
        }
        pixel[3] = 255;
    }
}

/// Zeichnet je Modus zwei Sekunden Musik so schnell wie möglich und wartet nach jedem Bild auf die Grafikkarte.
fn measure(
    gpu: &Gpu,
    renderer: &mut Renderer,
    all: &mut [Box<dyn Mode>],
    params: &[Vec<f32>],
    options: &Options,
) -> Result<(), String> {
    const IMAGES: usize = 330;
    let dt = 1.0 / 165.0;
    let frames = analyze(&music(options, 8.0)?);
    let screen = Offscreen::new(gpu, options.size, TextureFormat::Rgba8Unorm);
    let view = screen.view();
    let [width, height] = options.size;
    println!("{width} x {height}, {IMAGES} Bilder je Modus, {}", gpu.adapter.get_info().backend);
    for (mode, params) in all.iter_mut().zip(params) {
        let palette = palette::Table::of(mode.default_palette(), &[]);
        let mut visual = Visual::default();
        let mut queue = frames.iter().peekable();
        let mut times = Vec::with_capacity(IMAGES);
        let mut parts: Vec<(&str, Vec<f64>)> = Vec::new();
        // Sechs Sekunden Vorlauf, damit Verlauf und Muster gefüllt sind.
        for index in 0..990 + IMAGES {
            let now = index as f64 * dt;
            let started = Instant::now();
            while let Some(frame) = queue.next_if(|frame| time(frame) <= now) {
                visual.feed(frame);
                mode.feed(gpu, &visual);
            }
            visual.advance(dt as f32, (now - time(visual.frame())) as f32);
            if index < 990 {
                continue;
            }
            let labels = mode.labels(Layout::new(options.size), params, &visual);
            let ui = renderer.label_pass(options.size, &labels, 1.0);
            let mut layers = [Layer { mode: mode.as_mut(), params, palette: &palette }];
            renderer.render(gpu, options.size, &view, &mut layers, 0.0, &visual, dt as f32, Some(ui));
            gpu.wait();
            times.push(1e3 * started.elapsed().as_secs_f64());
            for (at, (name, lap)) in gpu.laps().into_iter().enumerate() {
                if parts.len() == at {
                    parts.push((name, Vec::with_capacity(IMAGES)));
                }
                parts[at].1.push(lap);
            }
        }
        let median = |times: &mut Vec<f64>| {
            times.sort_by(f64::total_cmp);
            times[times.len() / 2]
        };
        let middle = median(&mut times);
        let slow = times[IMAGES * 99 / 100];
        let parts: Vec<(&str, f64)> = parts
            .iter_mut()
            .map(|(name, laps)| (*name, median(laps)))
            .filter(|(_, lap)| *lap > 0.0)
            .collect();
        let all: f64 = parts.iter().map(|(_, lap)| lap).sum();
        let list: Vec<String> = parts.iter().map(|(name, lap)| format!("{name} {lap:.2}")).collect();
        println!(
            "{:<16} {middle:>5.2} ms je Bild, 99 % unter {slow:>5.2} ms, reicht für {:>4.0} Bilder/s. Grafikkarte {all:.2}: {}",
            mode.info().name,
            1e3 / slow,
            list.join(", ")
        );
    }
    Ok(())
}

fn describe(mode: &dyn Mode) {
    let info = mode.info();
    println!("{:<14} {} - {}", info.id, info.name, info.description);
    for param in mode.params() {
        println!(
            "    {:<12} {} {} bis {}, Standard {} {}",
            param.key, param.name, param.min, param.max, param.default, param.unit
        );
    }
}

fn time(frame: &FeatureFrame) -> f64 {
    frame.sample_pos as f64 / f64::from(RATE)
}

fn music(options: &Options, seconds: f64) -> Result<Stereo, String> {
    match options.signal.as_deref() {
        None => Ok(song(options.style, RATE, seconds).audio),
        Some(name) => signal(name, seconds).ok_or_else(|| format!("Signal {name} gibt es nicht")),
    }
}

/// Einfache Signale, bei denen bekannt ist, was zu sehen sein muss.
fn signal(name: &str, seconds: f64) -> Option<Stereo> {
    Some(match name {
        "gegenphase" => gt_signals::antiphase(RATE, 220.0, 0.5, seconds),
        "breit" => gt_signals::wide_noise(RATE, 0.4, seconds),
        "akkord" => gt_signals::chord(RATE, &[261.63, 329.63, 392.0], 0.2, seconds),
        "tonleiter" => gt_signals::ladder(RATE, seconds),
        "aufbau" => gt_signals::build_up(RATE, 12.0, seconds),
        "dicht" => gt_signals::produced(RATE, seconds),
        "gleitton" => gt_signals::sweep(RATE, 40.0, 16_000.0, 0.5, seconds),
        _ => return None,
    })
}

/// Liefert nur die Merkmale.
fn analyze(audio: &Stereo) -> Vec<FeatureFrame> {
    let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
    let mut analyzer =
        Analyzer::new(SourceFormat { rate: RATE, channels: 2, bits: 32 }).expect("48 kHz geht immer");
    let mut frames = Vec::new();
    analyzer.push(&samples, 0, |frame| frames.push(*frame));
    frames
}

fn read_png(path: &Path) -> Option<Image> {
    let mut decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).ok()?));
    decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut pixels).ok()?;
    let rgba = info.color_type == png::ColorType::Rgba;
    rgba.then_some(Image { size: [info.width, info.height], pixels })
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

fn save_png(path: &Path, size: [u32; 2], pixels: &[u8]) -> Result<(), String> {
    let write = || -> Result<(), Box<dyn std::error::Error>> {
        let file = std::io::BufWriter::new(std::fs::File::create(path)?);
        let mut encoder = png::Encoder::new(file, size[0], size[1]);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        encoder.write_header()?.write_image_data(pixels)?;
        Ok(())
    };
    write().map_err(|e| format!("{}: {e}", path.display()))?;
    println!("{}", path.display());
    Ok(())
}

/// Stummer Clip über ffmpeg.
struct Clip {
    process: Child,
    path: PathBuf,
}

impl Clip {
    fn start(out: &Path, size: [u32; 2], fps: u32) -> Result<Self, String> {
        let path = with_suffix(out, ".mp4");
        let process = Command::new(find_ffmpeg())
            .args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgba"])
            .args(["-s", &format!("{}x{}", size[0], size[1]), "-r", &fps.to_string(), "-i", "-", "-an"])
            .args([
                "-vf",
                "scale=out_color_matrix=bt709:out_range=tv",
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
            ])
            .args(["-crf", "17", "-pix_fmt", "yuv420p", "-colorspace", "bt709", "-color_primaries", "bt709"])
            .args(["-color_trc", "bt709", "-movflags", "+faststart"])
            .arg(&path)
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| {
                format!("ffmpeg lässt sich nicht starten: {e}. Ohne ffmpeg gehen nur Bilder (--sekunden 0).")
            })?;
        Ok(Self { process, path })
    }

    fn write(&mut self, pixels: &[u8]) -> Result<(), String> {
        let input = self.process.stdin.as_mut().expect("Eingang ist verbunden");
        input.write_all(pixels).map_err(|e| format!("ffmpeg nimmt keine Bilder mehr an: {e}"))
    }

    fn finish(mut self) -> Result<(), String> {
        drop(self.process.stdin.take());
        let status = self.process.wait().map_err(|e| e.to_string())?;
        if !status.success() {
            return Err(format!("ffmpeg endete mit {status}"));
        }
        println!("{}", self.path.display());
        Ok(())
    }
}

/// Sucht im PATH und dort, wo winget es ablegt. Neue PATH-Einträge gelten erst in neuen Terminals.
fn find_ffmpeg() -> PathBuf {
    let in_path = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path).map(|dir| dir.join("ffmpeg.exe")).find(|exe| exe.is_file())
    });
    let from_winget = || {
        let packages = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Microsoft\\WinGet\\Packages");
        std::fs::read_dir(packages)
            .ok()?
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("Gyan.FFmpeg"))
            .flat_map(|entry| std::fs::read_dir(entry.path()).into_iter().flatten().flatten())
            .map(|entry| entry.path().join("bin\\ffmpeg.exe"))
            .find(|exe| exe.is_file())
    };
    in_path.or_else(from_winget).unwrap_or_else(|| "ffmpeg".into())
}
