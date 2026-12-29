// Modus B: 3D-Wasserfall. Jede Instanz ist eine Zeile: erst die Fläche, die alles dahinter verdeckt, dann die Linie.
struct Camera {
    yaw: vec2f,       // Kosinus, Sinus
    pitch: vec2f,
    zoom: f32,
    half_width: f32,
    part: f32,        // Bruchteil der Zeile, die gerade entsteht
    shown: f32,       // Zeilen in der eingestellten Tiefe
    newest: f32,
    filled: f32,
    unused: vec2f,
}

@group(2) @binding(0) var history: texture_2d<f32>;
@group(2) @binding(1) var<uniform> camera: Camera;

// Wie in waterfall.rs.
const ROWS = 256;
const DEPTH = 1.1;
const DISTANCE = 3.0;
const FLOOR = -0.10;
const SEGMENTS = 335u;

struct RowOut {
    @builtin(position) pos: vec4f,
    @location(0) color: vec3f,
    @location(1) cover: f32,
    @location(2) across: f32,     // Abstand zur Mitte der Linie in Pixeln, 0 in der Fläche
    @location(3) half: f32,       // halbe Linienbreite, 0 in der Fläche
}

// Alter in Zeilen, 0 ist jetzt.
fn age_of(row: u32) -> f32 {
    let back = f32(ROWS - 1) - f32(row);
    return select(back - 1.0 + camera.part, 0.0, back < 0.5);
}

fn raw_value(row: u32, bin: i32) -> f32 {
    let b = clamp(bin, 0, i32(BINS) - 1);
    let back = ROWS - 1 - i32(row);
    if back == 0 {
        return max(spectrum[b].x, spectrum[b].y);
    }
    let index = (i32(camera.newest) - (back - 1) + ROWS) % ROWS;
    return level(textureLoad(history, vec2i(b, index), 0).r, f32(b));
}

// Ein Ton hebt sich von seinen Nachbarn ab, Rauschen wird zu einer ruhigen Fläche.
fn value_of(row: u32, bin: i32) -> f32 {
    let here = raw_value(row, bin);
    let near = 0.5 * (raw_value(row, bin - 1) + raw_value(row, bin + 1));
    let around = 0.5 * (raw_value(row, bin - 3) + raw_value(row, bin + 3));
    let body = 0.5 * here + 0.5 * near;
    var value = body + 0.9 * (body - around);
    // Über 5 kHz gibt es keine einzelnen Töne mehr, nur Becken und Zischen. Dort wäre jede Zacke Zufall.
    let hiss = smoothstep(240.0, 290.0, f32(bin));
    if hiss > 0.0 {
        let wide = 0.5 * (raw_value(row, bin - 2) + raw_value(row, bin + 2));
        let far = 0.5 * (raw_value(row, bin - 5) + raw_value(row, bin + 5));
        value = mix(value, 0.12 * here + 0.24 * near + 0.24 * wide + 0.22 * around + 0.18 * far, hiss);
    }
    return pow(shoulder(value), p.contrast);
}

// Bildpunkt in Pixeln, Mitte ist 0, oben positiv.
fn project(u: f32, height: f32, t: f32) -> vec2f {
    let at = vec3f((2.0 * u - 1.0) * camera.half_width, height + FLOOR, (t - 0.42) * DEPTH);
    let x = at.x * camera.yaw.x + at.z * camera.yaw.y;
    let z = at.z * camera.yaw.x - at.x * camera.yaw.y;
    let y = at.y * camera.pitch.x + z * camera.pitch.y;
    let away = z * camera.pitch.x - at.y * camera.pitch.y;
    return vec2f(x, y) * camera.zoom * DISTANCE / max(DISTANCE + away, 0.1) * g.size.y;
}

fn top(row: u32, bin: i32, t: f32) -> vec2f {
    return project(f32(bin) / f32(BINS - 1u), value_of(row, bin) * p.height, t);
}

@vertex
fn vs_row(@builtin(vertex_index) i: u32, @builtin(instance_index) row: u32) -> RowOut {
    let is_line = i >= 6u * SEGMENTS;
    let local = select(i, i - 6u * SEGMENTS, is_line);
    let corner = local % 6u;
    // Zwei Dreiecke: rechts oder links, oben oder unten.
    let right = (0x1Au >> corner) & 1u;
    let up = (0x34u >> corner) & 1u;
    let bin = i32(local / 6u + right);

    let t = age_of(row) / camera.shown;
    let value = value_of(row, bin);
    let here = top(row, bin, t);
    let live = row == u32(ROWS - 1);
    // Hinten verblassen die Zeilen ganz.
    let fade = 1.0 - smoothstep(0.80, 1.0, t);

    var out: RowOut;
    var at = here;
    let shade = palette((0.20 + 0.80 * value) * mix(1.0, 0.52, t));
    if is_line {
        let along = top(row, bin + 1, t) - top(row, bin - 1, t);
        let normal = normalize(vec2f(-along.y, along.x) + vec2f(0.0, 1e-4));
        out.half = select(0.75, 1.3, live) * mix(1.0, 0.7, t) * max(g.scale, 0.7) * sqrt(camera.zoom);
        out.across = (out.half + 1.0) * (f32(up) * 2.0 - 1.0);
        at = here + normal * out.across;
        // Leise Stellen treten zurück.
        out.color = shade * (0.10 + 0.95 * smoothstep(0.0, 0.30, value)) * mix(1.15, 0.65, t) * p.light;
        out.cover = fade;
    } else {
        if up == 0u {
            at = project(f32(bin) / f32(BINS - 1u), 0.0, t);
        }
        out.color = shade * 0.05 * f32(up) * value * p.light;
        out.cover = 0.96 * fade;
    }
    out.pos = vec4f(at / (0.5 * g.size), 0.0, 1.0);
    return out;
}

@fragment
fn fs_row(in: RowOut) -> @location(0) vec4f {
    let edge = select(1.0, clamp(in.half + 0.5 - abs(in.across), 0.0, 1.0), in.half > 0.0);
    let cover = in.cover * edge;
    return vec4f(in.color * cover, cover);
}
