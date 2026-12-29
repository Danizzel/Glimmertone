// Modus D: Vektorskop. Längen in Bildhöhen.
@group(2) @binding(0) var density: texture_2d<f32>;
// Die Hülle, dann das Alter der abgelösten Hüllen, dann ihre Formen.
@group(2) @binding(1) var<storage, read> hull: array<f32, 1628>;

// Wie in scope.rs.
const CENTER_Y = 0.46;
const HALF = 0.40;
const METER_Y = 0.925;
const METER_HALF = 0.30;
const CELLS = 96;
const DIRECTIONS = 180.0;
const ECHOES = 8u;

// Reichweite der Wolke in Richtung `turn` (0 ist oben, im Uhrzeigersinn). `first` ist der Anfang der Form im Puffer.
fn shape_at(turn: f32, first: u32) -> f32 {
    let at = fract(turn) * DIRECTIONS;
    let i = u32(at);
    let f = smoothstep(0.0, 1.0, fract(at));
    return mix(hull[first + i % 180u], hull[first + (i + 1u) % 180u], f);
}

fn hull_at(turn: f32) -> f32 {
    return shape_at(turn, 0u);
}

// 1 auf einem Bogen um `center`, der nach beiden Seiten `reach` weit geht (in Umdrehungen).
fn arc(turn: f32, center: f32, reach: f32) -> f32 {
    let away = abs(fract(turn - center + 0.5) - 0.5);
    return smoothstep(reach + 0.002, reach - 0.002, away) * step(0.001, reach);
}

fn cell(at: vec2i) -> f32 {
    let inside = all(at >= vec2i(0)) && all(at < vec2i(CELLS));
    return select(0.0, textureLoad(density, clamp(at, vec2i(0), vec2i(CELLS - 1)), 0).r, inside);
}

fn weights(f: f32) -> vec4f {
    let g1 = 1.0 - f;
    return vec4f(g1 * g1 * g1, 4.0 - 6.0 * f * f + 3.0 * f * f * f, 4.0 - 6.0 * g1 * g1 + 3.0 * g1 * g1 * g1, f * f * f) / 6.0;
}

// Weich vergrößert (kubischer B-Spline), damit keine Kästchen zu sehen sind.
fn density_at(uv: vec2f) -> f32 {
    let at = uv * f32(CELLS) - 0.5;
    let base = floor(at);
    let x = weights(at.x - base.x);
    let y = weights(at.y - base.y);
    var sum = 0.0;
    for (var row = 0; row < 4; row++) {
        for (var column = 0; column < 4; column++) {
            sum += x[column] * y[row] * cell(vec2i(base) + vec2i(column - 1, row - 1));
        }
    }
    return sum;
}

@fragment
fn fs_main(in: Screen) -> @location(0) vec4f {
    let pixel = 1.0 / g.size.y;
    let at = vec2f((in.uv.x - 0.5) * g.size.x / g.size.y, in.uv.y);
    let d = (at - vec2f(0.0, CENTER_Y)) / HALF;
    var color = vec3f(0.0);
    let warning = vec3f(1.0, 0.05, 0.03);

    let r = length(d);
    let turn = atan2(d.x, -d.y) / TAU + 1.0;
    // Hülle: zeigt auf einen Blick, wie breit das Bild ist.
    let far = hull_at(turn);
    // Abstand quer zur Linie, sonst reißt sie an steilen Stellen.
    let slope = (hull_at(turn + 0.004) - hull_at(turn - 0.004)) / 0.008 / (TAU * max(r, 0.05));
    let edge = (r - far) * HALF / pixel / sqrt(1.0 + slope * slope);
    let alive = smoothstep(0.02, 0.10, far) * g.hits.w;
    color += palette(0.62) * (line(edge, 1.6 * max(g.scale, 0.8)) * 0.55 + exp(-abs(edge) / (16.0 * g.scale)) * 0.10) * alive;
    color += palette(0.30) * step(r, far) * 0.14 * pow(r / max(far, 0.01), 2.0) * alive;
    // Abgelöste Hüllen laufen nach außen und verblassen, wie Ringe, die auf den Betrachter zukommen.
    for (var i = 0u; i < ECHOES; i++) {
        let age = hull[180u + i];
        if age > 3.0 {
            continue;
        }
        let front = (shape_at(turn, 180u + ECHOES + i * 180u) + 0.05) * (1.0 + 1.1 * age) + 0.10 * age;
        let wide = (0.004 + 0.016 * age) * (1.0 + 2.0 * front);
        let gap = (r - front) / wide;
        color += palette(0.55 - 0.10 * age) * exp(-gap * gap) * step(far, r) * 0.42 * exp(-1.9 * age) * g.hits.w * p.light;
    }
    // Am Rand die Pegel links und rechts, an den Seiten die Warnung bei Gegenphase.
    let rim = clamp(3.5 * g.scale - abs((r - 1.0) * HALF / pixel - 7.0 * g.scale) + 0.5, 0.0, 1.0);
    let levels = arc(turn, 0.875, 0.115 * g.stereo.z) + arc(turn, 0.125, 0.115 * g.stereo.w);
    color += palette(0.78) * rim * levels * 0.8 * g.hits.w;
    let danger = clamp(-1.6 * g.stereo.y, 0.0, 1.0) * g.hits.w;
    color += warning * rim * (arc(turn, 0.25, 0.10 * danger) + arc(turn, 0.75, 0.10 * danger)) * 1.6;

    if max(abs(d.x), abs(d.y)) < 1.0 {
        // Jenseits der Diagonalen überwiegt das Seitensignal: Links und rechts arbeiten gegeneinander. Einzelne solche Augenblicke hat jede
        // breite Mischung. Zum Problem wird es erst, wenn die Korrelation insgesamt unter null fällt.
        // Nahe der Mitte ist das ohne Bedeutung, dort liegen alle leisen Stellen.
        let against = smoothstep(0.9, 1.5, abs(d.x) / max(abs(d.y), 0.001)) * smoothstep(0.12, 0.34, abs(d.x))
            * smoothstep(0.15, -0.25, g.stereo.y);
        let value = pow(clamp(density_at(d * 0.5 + 0.5) * 1.15, 0.0, 1.0), p.contrast);
        let calm = palette(0.18 + 0.82 * value) * smoothstep(0.0, 0.10, value);
        // Streifen, damit die Warnung auch neben roten Covern auffällt.
        let stripe = smoothstep(-0.25, 0.25, sin((d.x + d.y) * 95.0));
        let alarm = warning * (0.35 + 2.0 * value) * smoothstep(0.0, 0.08, value) * mix(0.12, 1.15, stripe);
        color += mix(calm, alarm, against) * p.light;
        let diagonal = min(abs(d.x - d.y), abs(d.x + d.y)) / sqrt(2.0) * HALF / pixel;
        color += vec3f(0.030, 0.032, 0.045) * line(diagonal, 1.0) * step(length(d), 1.0);
        color += vec3f(0.012, 0.013, 0.018) * max(line(d.x * HALF / pixel, 1.0), line(d.y * HALF / pixel, 1.0))
            * step(length(d), 1.0);
    }
    color += vec3f(0.022, 0.024, 0.034) * line((length(d) - 1.0) * HALF / pixel, 1.0);

    // Korrelation: links gegenphasig, rechts mono.
    let m = vec2f(at.x / METER_HALF, (at.y - METER_Y) / pixel);
    if abs(m.x) < 1.01 {
        color += vec3f(0.05) * line(m.y, 1.0);
        for (var k = -2; k <= 2; k++) {
            color += vec3f(0.08) * line((m.x - 0.5 * f32(k)) * METER_HALF / pixel, 1.0) * step(abs(m.y), 7.0 * g.scale);
        }
        let now = g.stereo.y;
        let tint = mix(warning, palette(0.85), smoothstep(-0.25, 0.25, now));
        let between = step(min(now, 0.0), m.x) * step(m.x, max(now, 0.0));
        color += tint * between * clamp(3.0 * g.scale - abs(m.y) + 0.5, 0.0, 1.0) * 0.5 * g.hits.w;
        let knob = length(vec2f((m.x - now) * METER_HALF / pixel, m.y)) - 7.0 * g.scale;
        color += tint * clamp(0.5 - knob, 0.0, 1.0) * 1.5 * g.hits.w;
    }
    return vec4f(color, 1.0);
}
