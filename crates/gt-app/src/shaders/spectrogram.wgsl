// Modus A: Spektrogramm.
struct Position {
    head: f32,     // nächste freie Spalte
    rate: f32,     // Spalten pro Sekunde
    filled: f32,   // so viele Spalten sind beschrieben
    unused: f32,
    delay: array<vec4f, 84>, // so viele Sekunden später steht jede Stufe im Spektrum, siehe spectrum.rs in gt-analysis
}

@group(2) @binding(0) var history: texture_2d<f32>;
@group(2) @binding(1) var<uniform> position: Position;

// Wie AREA in spectrogram.rs: links, oben, rechts, unten.
const AREA = vec4f(0.045, 0.04, 0.90, 0.95);
const COLUMNS = 2048;

// Lautester Kanal an ganzen Koordinaten.
fn cell(column: i32, bin: i32) -> f32 {
    let x = ((column % COLUMNS) + COLUMNS) % COLUMNS;
    let y = clamp(bin, 0, i32(BINS) - 1);
    let code = textureLoad(history, vec2i(x, y), 0).rg;
    return level(max(code.r, code.g), f32(y));
}

fn delay_at(bin: f32) -> f32 {
    let at = clamp(bin, 0.0, f32(BINS - 1u));
    let i = u32(at);
    let j = min(i + 1u, BINS - 1u);
    return mix(position.delay[i / 4u][i % 4u], position.delay[j / 4u][j % 4u], fract(at));
}

// Zwischen den Stufen weich, zwischen den Spalten linear.
fn value_at(column: f32, bin: f32) -> f32 {
    let x = floor(column);
    let y = floor(bin);
    let f = vec2f(column - x, smoothstep(0.0, 1.0, bin - y));
    let i = vec2i(i32(x), i32(y));
    let low = mix(cell(i.x, i.y), cell(i.x + 1, i.y), f.x);
    let high = mix(cell(i.x, i.y + 1), cell(i.x + 1, i.y + 1), f.x);
    return mix(low, high, f.y);
}

@fragment
fn fs_main(in: Screen) -> @location(0) vec4f {
    let u = (in.uv.x - AREA.x) / (AREA.z - AREA.x);
    let v = (AREA.w - in.uv.y) / (AREA.w - AREA.y);
    if u < 0.0 || v < 0.0 || v > 1.0 {
        return vec4f(0.0);
    }
    let bin = v * f32(BINS) - 0.5;
    let pixel = 1.0 / (g.size.x * (AREA.z - AREA.x));

    // Rechts von „jetzt": das aktuelle Spektrum als Profil.
    if u > 1.0 {
        let now = spectrum_at(bin);
        let value = max(now.x, now.y);
        let reach = (u - 1.0 - 4.0 * pixel) / (0.092 * (1.0 / (AREA.z - AREA.x)));
        if reach < 0.0 {
            return vec4f(vec3f(0.10 + 0.10 * g.bands.w) * step(u, 1.0 + 1.5 * pixel), 1.0);
        }
        let inside = smoothstep(0.0, 0.02, value - reach);
        return vec4f(palette(0.25 + 0.75 * value) * inside * mix(0.25, 1.0, reach / max(value, 0.01)) * p.light, 1.0);
    }

    // Eine Spalte Verzug, damit die Kante gleichmäßig läuft und nicht mit jedem Schritt springt.
    let newest = 2.0 - min(g.db.w * position.rate, 1.0);
    let ago = (1.0 - u) * p.seconds * position.rate + newest;
    if ago > position.filled - 2.0 {
        return vec4f(0.0);
    }
    // Tiefe Töne brauchen länger, bis sie im Spektrum stehen. Das wird ausgeglichen, damit ein Schlag senkrecht steht. Ganz rechts ist es
    // noch nicht so weit, dort gilt der neueste Stand.
    let column = position.head - max(ago - delay_at(bin) * position.rate, newest);

    // Schärfen in Tonhöhe: Ein Ton hebt sich von seinen Nachbarn ab, Rauschen bleibt gleichmäßig.
    var value = value_at(column, bin);
    let around = 0.25 * (value_at(column, bin - 2.0) + value_at(column, bin + 2.0)
        + value_at(column, bin - 3.5) + value_at(column, bin + 3.5));
    value = pow(shoulder(value + p.sharpness * (value - around)), p.contrast);

    var color = palette(value) * p.light;
    // Feine Oktavlinien bei jedem C (C1 = 32,7 Hz).
    let octave = (bin - 9.0) / BINS_PER_OCTAVE;
    let line_distance = abs(fract(octave + 0.5) - 0.5) * BINS_PER_OCTAVE / f32(BINS) * g.size.y * (AREA.w - AREA.y);
    color += vec3f(0.012, 0.013, 0.018) * line(line_distance, 1.0);
    return vec4f(color, 1.0);
}
