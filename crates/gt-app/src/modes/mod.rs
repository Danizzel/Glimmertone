//! Alle Modi.

mod cover_light;
mod dust;
mod figure;
mod firework;
mod planet;
mod ring;
mod scope;
mod spectrogram;
mod stereo;
mod stream;
mod test_card;
pub(crate) mod tones;
mod view;
mod waterfall;
mod wave;

use crate::{Mode, mode::Param, renderer::Setup, shader::ShaderFile};

/// So viele Modi erreicht man mit den Pfeiltasten und der Leiste. Das Testbild dahinter liegt auf der 0.
pub const KEYED: usize = MEASURING + 5;
/// Die ersten Modi sind Messansichten mit Achsen. Danach kommen die Szenen.
pub const MEASURING: usize = 6;
/// So viele Modi liegen auf den Tasten 1 bis 9.
pub const DIGITS: usize = 9;

/// Legt alle Modi in der Reihenfolge ihrer Tasten an und wartet, bis ihre Shader übersetzt sind.
pub fn all(setup: &Setup) -> Vec<Box<dyn Mode>> {
    let mut modes: [Box<dyn Mode>; KEYED + 1] = [
        Box::new(ring::Ring::new(setup)),
        Box::new(spectrogram::Spectrogram::new(setup)),
        Box::new(waterfall::Waterfall::new(setup)),
        Box::new(stereo::StereoField::new(setup)),
        Box::new(scope::Scope::new(setup)),
        Box::new(wave::Wave::new(setup)),
        Box::new(stream::Stream::new(setup)),
        Box::new(planet::Planet::new(setup)),
        Box::new(figure::Figure::new(setup)),
        Box::new(firework::Firework::new(setup)),
        Box::new(cover_light::CoverLight::new(setup)),
        Box::new(test_card::TestCard::new(setup)),
    ];
    modes.iter_mut().for_each(|mode| _ = mode.refresh_shaders(setup.gpu));
    modes.into()
}

const COMMON: &str = include_str!("../shaders/common.wgsl");

/// Regler eines Modus auf der Grafikkarte. Im Shader heißen sie `p.<key>`.
struct ParamBlock {
    buffer: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    group: wgpu::BindGroup,
    /// Steht vor jeder Datei des Modus: gemeinsame Funktionen und die Regler.
    prelude: String,
}

impl ParamBlock {
    fn new(setup: &Setup, params: &[Param]) -> Self {
        let gpu = setup.gpu;
        let buffer = gpu.uniform_buffer("Regler", size_of_val(params).max(4));
        let all = wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE;
        let layout = gpu.layout("Regler", &[(all, crate::gpu::bind::UNIFORM)]);
        let group = gpu.bind_group("Regler", &layout, &[buffer.as_entire_binding()]);
        let fields: String = params.iter().map(|param| format!("    {}: f32,\n", param.key)).collect();
        let declaration =
            format!("struct Params {{\n{fields}}}\n@group(1) @binding(0) var<uniform> p: Params;\n");
        Self { buffer, layout, group, prelude: format!("{COMMON}\n{declaration}") }
    }

    /// Mit den Funktionen für Staub und Lichtpunkte.
    fn with_dust(setup: &Setup, params: &[Param]) -> Self {
        let mut block = Self::new(setup, params);
        block.prelude += include_str!("../shaders/dust.wgsl");
        block
    }

    fn write(&self, gpu: &crate::Gpu, values: &[f32]) {
        gpu.queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(values));
    }

    /// Pipeline mit gemeinsamen Funktionen und den Reglern. `extra` wird Gruppe 2.
    fn pipeline(
        &self,
        setup: &Setup,
        file: ShaderFile,
        [vertex, fragment]: [&'static str; 2],
        topology: wgpu::PrimitiveTopology,
        extra: Option<&wgpu::BindGroupLayout>,
    ) -> crate::shader::Pipeline {
        self.blended(setup, file, [vertex, fragment], topology, extra, crate::shader::ADD)
    }

    fn blended(
        &self,
        setup: &Setup,
        file: ShaderFile,
        [vertex, fragment]: [&'static str; 2],
        topology: wgpu::PrimitiveTopology,
        extra: Option<&wgpu::BindGroupLayout>,
        blend: wgpu::BlendState,
    ) -> crate::shader::Pipeline {
        let layouts = [Some(setup.globals), Some(&self.layout), extra];
        crate::shader::Pipeline::new(
            setup.gpu,
            crate::shader::PipelineSpec {
                file,
                prelude: self.prelude.clone(),
                vertex,
                fragment,
                format: crate::post::SCENE_FORMAT,
                blend: Some(blend),
                topology,
                layouts: layouts.into_iter().flatten().cloned().collect(),
            },
        )
    }
}

impl ParamBlock {
    /// Rechnung mit denselben Funktionen und Reglern. `extra` wird Gruppe 2.
    fn compute(
        &self,
        setup: &Setup,
        file: ShaderFile,
        entry: &'static str,
        extra: &wgpu::BindGroupLayout,
    ) -> crate::shader::Compute {
        let spec = crate::shader::ComputeSpec {
            file,
            prelude: self.prelude.clone(),
            entry,
            layouts: [setup.globals, &self.layout, extra].map(Clone::clone).to_vec(),
        };
        crate::shader::Compute::new(setup.gpu, spec)
    }
}

/// Schneller Zufall (xorshift). Immer dieselbe Folge, damit Bilder vergleichbar bleiben.
struct Random(u32);

impl Default for Random {
    fn default() -> Self {
        Self(0x9E37_79B9)
    }
}

impl Random {
    /// 0 bis 1.
    fn chance(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
}

/// Frequenzachse am linken Rand, `y_of` liefert die Bildzeile einer Stufe.
fn hz_axis(x: f32, y_of: impl Fn(f32) -> f32) -> impl Iterator<Item = crate::Label> {
    [50.0, 100.0, 200.0, 500.0, 1_000.0, 2_000.0, 5_000.0, 10_000.0].into_iter().map(move |hz| crate::Label {
        pos: [x, y_of(gt_core::scale::hz_to_bin(hz))],
        text: short_hz(hz),
        align: egui::Align2::RIGHT_CENTER,
        size: 1.0,
    })
}

/// Zeitachse unter einem Verlauf, rechts ist jetzt. `span` und `bottom` in Bildanteilen.
fn time_axis(seconds: f32, layout: crate::Layout, [left, right]: [f32; 2], bottom: f32) -> Vec<crate::Label> {
    let step = [0.5, 1.0, 2.0, 5.0].into_iter().find(|step| seconds / step <= 6.0).unwrap_or(5.0);
    let label = |i: usize| {
        let ago = i as f32 * step;
        crate::Label {
            pos: [
                (right - ago / seconds * (right - left)) * layout.size[0],
                bottom * layout.size[1] + 8.0 * layout.scale,
            ],
            text: if i == 0 { "jetzt".into() } else { format!("-{ago} s") },
            align: egui::Align2::CENTER_TOP,
            size: 1.0,
        }
    };
    (0..=(seconds / step) as usize).map(label).collect()
}

/// Lädt geänderte Shader neu und liefert den ersten Fehler.
fn refresh(gpu: &crate::Gpu, pipelines: &mut [&mut dyn crate::shader::Reload]) -> Option<String> {
    let mut error = None;
    for pipeline in pipelines {
        pipeline.refresh(gpu);
        error = error.or(pipeline.error().map(str::to_owned));
    }
    error
}

/// Dreht die Kamera um den Mittelpunkt: ein Zug über das ganze Bild ist eine halbe Umdrehung.
fn turn(list: &[Param], params: &mut [f32], [turn, tilt]: [usize; 2], by: [f32; 2]) {
    params[turn] = (params[turn] - 180.0 * by[0] + 180.0).rem_euclid(360.0) - 180.0;
    params[tilt] = (params[tilt] + 90.0 * by[1]).clamp(list[tilt].min, list[tilt].max);
}

/// Ein Schritt am Mausrad sind zehn Prozent.
fn zoom(list: &[Param], params: &mut [f32], index: usize, steps: f32) {
    params[index] = (params[index] * 1.1f32.powf(steps)).clamp(list[index].min, list[index].max);
}

/// „500" oder „2k".
fn short_hz(hz: f32) -> String {
    if hz < 1_000.0 { format!("{hz}") } else { format!("{}k", hz / 1_000.0) }
}

/// Deutscher Notenname mit Oktave, a¹ mit 440 Hz heißt hier „A4".
fn note_name(hz: f32) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "H"];
    let midi = (69.0 + 12.0 * (hz / 440.0).log2()).round() as i32;
    format!("{}{}", NAMES[midi.rem_euclid(12) as usize], midi.div_euclid(12) - 1)
}

#[cfg(test)]
mod tests {
    use gt_analysis::{Analyzer, SourceFormat};
    use gt_signals::{Stereo, Style, song, tone};

    use super::*;
    use crate::{
        Gpu, Layer, Layout, Offscreen, Output, Overlay, Renderer, Visual, mode::defaults, palette::Table,
    };

    const RATE: u32 = 48_000;

    /// Alle Modi, nachdem sie den Ton bis zum Ende gehört haben.
    fn listen(audio: &Stereo) -> (Vec<Box<dyn Mode>>, Visual, Renderer) {
        let gpu = Gpu::headless().expect("Grafikkarte");
        let format = crate::TextureFormat::Rgba8Unorm;
        let mut renderer = Renderer::new(&gpu, Output::sdr(format));
        let mut modes = all(&renderer.setup(&gpu));
        let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
        let mut analyzer = Analyzer::new(SourceFormat { rate: RATE, channels: 2, bits: 32 }).unwrap();
        let mut visual = Visual::default();
        analyzer.push(&samples, 0, |frame| {
            visual.feed(frame);
            modes.iter_mut().for_each(|mode| mode.feed(&gpu, &visual));
            visual.advance(512.0 / RATE as f32, 0.0);
        });
        // Manche Anzeige blendet erst beim Zeichnen ein.
        let (screen, palette) = (Offscreen::new(&gpu, [160, 90], format), Table::fixed());
        for _ in 0..30 {
            for mode in &mut modes {
                let params = defaults(mode.params());
                let mut layers = [Layer { mode: mode.as_mut(), params: &params, palette: &palette }];
                renderer.render(&gpu, [160, 90], &screen.view(), &mut layers, 0.0, &visual, 0.1, None);
            }
        }
        (modes, visual, renderer)
    }

    #[test]
    fn labels_fit_and_never_overlap() {
        let (modes, visual, renderer) = listen(&song(Style::Electronic, RATE, 10.0).audio);
        let context = &renderer.overlay.context;
        let layout = Layout::new([1920, 1080]);
        for mode in &modes[..MEASURING] {
            let labels = mode.labels(layout, &defaults(mode.params()), &visual);
            assert!(!labels.is_empty(), "{} hat keine Beschriftung", mode.info().name);
        }
        for size in [[1920, 1080], [2560, 1440], [1280, 720], [3440, 1440]] {
            let layout = Layout::new(size);
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, layout.size.into());
            for mode in &modes[..KEYED] {
                let labels = mode.labels(layout, &defaults(mode.params()), &visual);
                let mut rects = Vec::new();
                let mut output = context.run_pass(Overlay::headless_input(size), |context| {
                    let painter = context.layer_painter(egui::LayerId::background());
                    rects = labels
                        .iter()
                        .filter(|label| !label.text.is_empty())
                        .map(|label| {
                            let font = crate::overlay::font(label, layout, 1.0);
                            assert!(font.size >= 10.0, "{} ist zu klein", label.text);
                            let color = egui::Color32::WHITE;
                            (
                                painter.text(label.pos.into(), label.align, &label.text, font, color),
                                &label.text,
                            )
                        })
                        .collect();
                });
                output.textures_delta.clear();
                for (i, (rect, text)) in rects.iter().enumerate() {
                    let place = format!("{} bei {size:?}: {text}", mode.info().name);
                    assert!(screen.contains_rect(*rect), "{place} ragt hinaus, {rect:?}");
                    for (other, other_text) in &rects[..i] {
                        // Zeilen haben oben und unten etwas Luft, die sich berühren darf.
                        let free = !rect.shrink2(egui::vec2(0.0, 0.15 * rect.height())).intersects(*other);
                        assert!(free, "{place} überdeckt {other_text}");
                    }
                }
            }
        }
    }

    /// Zahl vor einer Einheit, etwa 440 in „440 Hz · A4".
    fn number(text: &str, unit: &str) -> f32 {
        let before = text.split(unit).next().unwrap().trim_end();
        before.rsplit(' ').next().unwrap().parse().unwrap_or_else(|_| panic!("{text}"))
    }

    #[test]
    fn the_mouse_reads_what_really_plays() {
        for (hz, amplitude, pan) in [(440.0, 0.25, -1.0), (3_000.0, 0.1, 1.0), (110.0, 0.5, 0.0)] {
            let (modes, visual, _) = listen(&tone(RATE, hz, amplitude, pan, 1.5));
            let expected_db = 20.0 * amplitude.log10();
            let layout = Layout::new([1920, 1080]);
            for id in [
                "ring",
                "spektrogramm",
                "wasserfall",
                "stereofeld",
                "partikel",
                "kugel",
                "figuren",
                "feuerwerk",
            ] {
                let mode = modes.iter().find(|mode| mode.info().id == id).unwrap();
                let params = defaults(mode.params());
                // Einmal fein in der Höhe, einmal fein in der Breite.
                let rows = (0..540).flat_map(|y| (0..120).map(move |x| [16.0 * x as f32, 2.0 * y as f32]));
                let columns = (0..960).flat_map(|x| (0..12).map(move |y| [2.0 * x as f32, 90.0 * y as f32]));
                let grid = rows.chain(columns);
                let texts = grid.filter_map(|pos| mode.read(pos, layout, &params, &visual));
                // Die lauteste Stelle im Bild muss der Ton sein.
                let loudest = texts.max_by(|a, b| number(a, "dB").total_cmp(&number(b, "dB"))).unwrap();
                let (shown_hz, shown_db) = (number(&loudest, "Hz"), number(&loudest, "dB"));
                assert!((shown_hz / hz as f32 - 1.0).abs() < 0.03, "{id}: {loudest} statt {hz} Hz");
                assert!((shown_db - expected_db).abs() < 1.6, "{id}: {loudest} statt {expected_db:.1} dB");
                if id == "ring" && pan != 0.0 {
                    assert!(loudest.ends_with(if pan < 0.0 { "links" } else { "rechts" }), "{loudest}");
                }
            }
        }
    }

    #[test]
    fn the_other_modes_read_correctly_too() {
        let layout = Layout::new([1920, 1080]);
        let (modes, visual, _) = listen(&tone(RATE, 100.0, 0.25, 0.0, 1.5));
        let read = |id: &str, pos| {
            let mode = modes.iter().find(|mode| mode.info().id == id).unwrap();
            mode.read(pos, layout, &defaults(mode.params()), &visual).unwrap()
        };
        assert_eq!(read("vektorskop", [900.0, 500.0]), "Breite 0 % · Korrelation +1,00");
        // Die Weiche zwischen Bass und Mitten nimmt hier schon knapp 1 dB weg.
        let wave = read("wellenform", [900.0, 900.0]);
        assert!(wave.starts_with("Bass") && (number(&wave, "dBFS") + 12.5).abs() < 1.0, "{wave}");
    }

    #[test]
    fn notes_have_german_names() {
        for (hz, name) in [(440.0, "A4"), (261.63, "C4"), (246.94, "H3"), (27.5, "A0"), (58.27, "A#1")] {
            assert_eq!(note_name(hz), name);
        }
    }
}
