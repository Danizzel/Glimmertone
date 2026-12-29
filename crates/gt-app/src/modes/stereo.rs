//! Modus C: Stereofeld. Jede Zeile ist eine Tonlage, tiefe unten. Ein Hügel sitzt dort zwischen links und rechts, wo es klingt, und ist
//! so hoch, wie es laut ist. Vordere Zeilen verdecken die dahinter, so bleibt auch dichte Musik lesbar.

use gt_core::{SPECTRUM_BINS, scale};

use super::{ParamBlock, tones::pan_of};
use crate::{
    Gpu, Label, Layout, Mode, ModeInfo, Param, Visual, gpu::bind, mode::RenderCtx, renderer::Setup,
    shader::Pipeline, shader::shader_file, visual::blend,
};

/// Bereich des Feldes in Bildanteilen: links, oben, rechts, unten.
const AREA: [f32; 4] = [0.08, 0.04, 0.92, 0.94];
/// Zeilen, jede gut eine Terz hoch, und Stützstellen je Zeile, wie im Shader.
const ROWS: usize = 24;
const COLUMNS: usize = 97;
/// So viele Zeilen hoch wird der höchste Hügel, wie im Shader.
const REACH: f32 = 2.6;
/// Tonstufen je Zeile.
const ROW_BINS: f32 = SPECTRUM_BINS as f32 / ROWS as f32;
/// So weit streut ein einzelner Ton zur Seite, das ganze Feld ist 2 breit.
const BLUR: f32 = 0.042;
/// So viele Sekunden lang leuchtet nach, was eben erst dazukam.
const FRESH: f32 = 0.12;

const PARAMS: &[Param] = &[
    Param { key: "trail", name: "Ausklingen", min: 0.05, max: 2.0, default: 0.30, unit: "s" },
    Param { key: "lift", name: "Höhe", min: 0.3, max: 2.0, default: 1.0, unit: "" },
    Param { key: "light", name: "Helligkeit", min: 0.3, max: 3.0, default: 1.0, unit: "" },
];
const TRAIL: usize = 0;

type Rows<T> = [[T; COLUMNS]; ROWS];

pub struct StereoField {
    params: ParamBlock,
    show: Pipeline,
    buffer: wgpu::Buffer,
    group: wgpu::BindGroup,
    /// Wo in jeder Zeile wie viel klingt, über die letzten Zehntelsekunden gemittelt.
    places: Box<Rows<f32>>,
    /// Lautstärke jeder Zeile.
    levels: [f32; ROWS],
    /// Was zu sehen ist: die Höhe jetzt und die kurz davor.
    shown: Box<Rows<[f32; 2]>>,
}

impl StereoField {
    pub fn new(setup: &Setup) -> Self {
        let gpu = setup.gpu;
        let buffer = gpu.buffer("Stereofeld", size_of::<Rows<[f32; 2]>>(), wgpu::BufferUsages::STORAGE);
        let layout = gpu.layout("Stereofeld", &[(wgpu::ShaderStages::FRAGMENT, bind::STORAGE)]);
        let group = gpu.bind_group("Stereofeld", &layout, &[buffer.as_entire_binding()]);
        let params = ParamBlock::new(setup, PARAMS);
        let list = wgpu::PrimitiveTopology::TriangleList;
        let file = shader_file!("stereo.wgsl");
        Self {
            show: params.pipeline(setup, file, ["vs_fullscreen", "fs_show"], list, Some(&layout)),
            params,
            buffer,
            group,
            places: Box::new([[0.0; COLUMNS]; ROWS]),
            levels: [0.0; ROWS],
            shown: Box::new([[[0.0; 2]; COLUMNS]; ROWS]),
        }
    }
}

/// Höhe über dem unteren Rand in Zeilen, auf der eine Tonstufe liegt.
fn row_of(bin: f32) -> f32 {
    (bin + 0.5) / ROW_BINS - 0.5
}

/// 0,3 → „30 % rechts".
fn pan_text(pan: f32) -> String {
    let percent = (100.0 * pan).round();
    match percent {
        -3.0..=3.0 => "Mitte".into(),
        _ if percent < 0.0 => format!("{} % links", -percent),
        _ => format!("{percent} % rechts"),
    }
}

impl Mode for StereoField {
    fn info(&self) -> &'static ModeInfo {
        &ModeInfo {
            id: "stereofeld",
            name: "Stereofeld",
            description: "Wo sitzt welches Instrument? Waagerecht die Lage im Stereobild, hohe Töne oben. Blau ist \
                          links, Weiß die Mitte, Orange rechts. Je höher ein Hügel, desto lauter. Neues leuchtet kurz auf.",
        }
    }

    fn params(&self) -> &'static [Param] {
        PARAMS
    }

    fn feed(&mut self, _gpu: &Gpu, visual: &Visual) {
        let frame = visual.frame();
        let [left, right] = &frame.spectrum;
        let mut places = [[0.0; COLUMNS]; ROWS];
        self.levels = [0.0; ROWS];
        for bin in 0..SPECTRUM_BINS {
            let code = left[bin].max(right[bin]);
            let row = ((bin as f32 / ROW_BINS) as usize).min(ROWS - 1);
            let level = if code == 0 { 0.0 } else { visual.spectrum_value(bin, scale::u8_to_db(code)) };
            if level < 0.05 {
                continue;
            }
            self.levels[row] = self.levels[row].max(level);
            // Lautes bestimmt den Ort, Leises daneben soll ihn nicht verwischen.
            let weight = scale::db_to_amplitude(2.0 * visual.settings.range_db * (level - 1.0));
            let pan = pan_of(scale::u8_to_db(left[bin]), scale::u8_to_db(right[bin]));
            for (column, place) in places[row].iter_mut().enumerate() {
                let off = (2.0 * column as f32 / (COLUMNS - 1) as f32 - 1.0 - pan) / BLUR;
                *place += weight * (-0.5 * off * off).exp();
            }
        }
        let dt = frame.hop as f32 / frame.sample_rate.max(1) as f32;
        // Gemittelt wird die Leistung. Ein lauter neuer Ton überwiegt darum sofort, und leises Wandern bleibt ruhig.
        let settle = blend(dt, 0.09);
        for (row, new) in self.places.iter_mut().zip(&places) {
            for (place, new) in row.iter_mut().zip(new) {
                *place += (new - *place) * settle;
            }
        }
    }

    fn render(&mut self, ctx: &mut RenderCtx) {
        let (rise, fall, follow) =
            (blend(ctx.dt, 0.005), blend(ctx.dt, ctx.params[TRAIL]), blend(ctx.dt, FRESH));
        for ((shown, places), level) in self.shown.iter_mut().zip(self.places.iter()).zip(self.levels) {
            // Der Gipfel steht für die Lautstärke der Zeile, der Rest für die Verteilung. Die Wurzel kommt dem Ohr näher: Was 10 dB leiser
            // ist, hört man noch gut und sieht es darum auch.
            let most = places.iter().copied().fold(1e-6, f32::max);
            let high = level * level.sqrt() * ctx.visual.presence;
            for ([now, before], place) in shown.iter_mut().zip(places) {
                let target = high * (place / most).sqrt();
                *now += (target - *now) * if target > *now { rise } else { fall };
                *before += (*now - *before) * follow;
            }
        }
        ctx.gpu.queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(self.shown.as_slice()));
        self.params.write(ctx.gpu, ctx.params);
        let mut pass = ctx.pass();
        pass.set_pipeline(self.show.get());
        pass.set_bind_group(1, &self.params.group, &[]);
        pass.set_bind_group(2, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }

    fn glow(&self) -> f32 {
        0.22
    }

    fn default_palette(&self) -> &'static str {
        crate::palette::FIXED
    }

    fn labels(&self, layout: Layout, _params: &[f32], _visual: &Visual) -> Vec<Label> {
        let [left, top, right, bottom] = AREA;
        let [width, height] = layout.size;
        let step = (bottom - top) / (ROWS as f32 - 1.0 + REACH);
        let y_of = |bin: f32| (bottom - row_of(bin) * step) * height;
        let sides = [("links", 0.0), ("Mitte", 0.5), ("rechts", 1.0)].map(|(text, at)| Label {
            pos: [(left + at * (right - left)) * width, bottom * height + 10.0 * layout.scale],
            text: text.into(),
            align: egui::Align2::CENTER_TOP,
            size: 1.0,
        });
        super::hz_axis(left * width - 22.0 * layout.scale, y_of).chain(sides).collect()
    }

    fn read(&self, pos: [f32; 2], layout: Layout, _params: &[f32], visual: &Visual) -> Option<String> {
        let [left, top, right, bottom] = AREA;
        let x = (pos[0] / layout.size[0] - left) / (right - left);
        let row = (bottom - pos[1] / layout.size[1]) / (bottom - top) * (ROWS as f32 - 1.0 + REACH);
        let bin = (row + 0.5) * ROW_BINS - 0.5;
        if !(0.0..=1.0).contains(&x) || !(0.0..SPECTRUM_BINS as f32).contains(&bin) {
            return None;
        }
        let index = (bin.round().max(0.0) as usize).min(SPECTRUM_BINS - 1);
        let [left, right] = visual.frame().spectrum.map(|spectrum| spectrum[index]);
        let (hz, db) = (scale::bin_to_hz(bin), scale::u8_to_db(left.max(right)));
        Some(format!("{hz:.0} Hz · {} · {db:.0} dB · {}", super::note_name(hz), pan_text(2.0 * x - 1.0)))
    }

    fn refresh_shaders(&mut self, gpu: &Gpu) -> Option<String> {
        super::refresh(gpu, &mut [&mut self.show])
    }
}

#[cfg(test)]
mod tests {
    use gt_analysis::{Analyzer, SourceFormat};
    use gt_signals::tone;

    use super::*;

    #[test]
    fn instruments_appear_where_they_were_mixed() {
        for (pan, expected) in [(-1.0, -1.0), (-0.5, -0.41), (0.0, 0.0), (0.7, 0.63), (1.0, 1.0)] {
            let audio = tone(48_000, 440.0, 0.3, pan, 1.0);
            let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
            let mut analyzer = Analyzer::new(SourceFormat { rate: 48_000, channels: 2, bits: 32 }).unwrap();
            let mut shown = f32::NAN;
            analyzer.push(&samples, 0, |frame| {
                let [left, right] = frame.spectrum.map(|spectrum| scale::u8_to_db(spectrum[144]));
                shown = pan_of(left, right);
            });
            assert!((shown - expected).abs() < 0.03, "{pan}: {shown}");
        }
    }

    #[test]
    fn positions_read_naturally() {
        assert_eq!(
            [-1.0, -0.254, 0.01, 0.3].map(pan_text),
            ["100 % links", "25 % links", "Mitte", "30 % rechts"]
        );
    }
}
