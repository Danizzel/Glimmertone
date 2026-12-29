// Modus F: Wellenform.
@group(2) @binding(0) var<storage, read> curves: array<f32>;

// Wie in wave.rs.
const SIDES = vec2f(0.075, 0.965);
const FINER = 4;
const POINTS = 191 * FINER + 1;

fn to_segment(at: vec2f, a: vec2f, b: vec2f) -> f32 {
    let ab = b - a;
    let t = clamp(dot(at - a, ab) / max(dot(ab, ab), 1e-6), 0.0, 1.0);
    return length(at - a - t * ab);
}

@fragment
fn fs_main(in: Screen) -> @location(0) vec4f {
    // Jede Zeile gehört zu genau einer Bahn, Höhen oben.
    let lane = min(u32(in.uv.y * 3.0), 2u);
    let band = 2u - lane;
    let center = (f32(lane) + 0.5) / 3.0 * g.size.y;
    let tall = g.size.y / 6.0 * 0.92 * p.height;
    let left = SIDES.x * g.size.x;
    let step_x = (SIDES.y - SIDES.x) * g.size.x / f32(POINTS - 1);
    let at = vec2f(in.pos.x - left, center - in.pos.y);
    let offset = i32(band) * POINTS;
    let place = at.x / step_x;
    let here = clamp(i32(floor(place)), 0, POINTS - 2);

    var away = 1e6;
    for (var k = -4 * FINER; k <= 4 * FINER; k++) {
        let i = here + k;
        if i < 0 || i > POINTS - 2 {
            continue;
        }
        let a = vec2f(f32(i) * step_x, curves[offset + i] * tall);
        let b = vec2f(f32(i + 1) * step_x, curves[offset + i + 1] * tall);
        away = min(away, to_segment(at, a, b));
    }
    let inside = step(0.0, place) * step(place, f32(POINTS - 1));
    let hue = band_color(band);
    let level = 0.55 + 1.1 * g.bands[band];
    // An beiden Enden weich auslaufen.
    let sides = smoothstep(0.0, f32(6 * FINER), place) * smoothstep(f32(POINTS - 1), f32(POINTS - 1 - 6 * FINER), place);
    var color = vec3f(0.018, 0.019, 0.026) * line(at.y, 1.0) * inside;

    // Ein Band aus gestauchten Kopien derselben Kurve. Es verdreht sich langsam und füllt den Raum bis zur Nulllinie.
    let low = curves[offset + here] * tall;
    let high = curves[offset + here + 1] * tall;
    let f = clamp(place - f32(here), 0.0, 1.0);
    let bend = 0.55 + 0.35 * sin(place / f32(FINER) * 0.030 + g.mood.z * 0.5 + 2.1 * f32(band));
    for (var k = 1; k <= 7; k++) {
        let share = f32(k) / 7.0;
        let squeeze = 1.0 - 2.0 * share * bend;
        let slope = (high - low) * squeeze / step_x;
        let gap = abs(at.y - mix(low, high, f) * squeeze) / sqrt(1.0 + slope * slope);
        let thin = clamp(0.9 * max(g.scale, 0.8) - gap + 0.5, 0.0, 1.0);
        color += hue * (thin * 0.30 + exp(-gap / (4.0 * g.scale)) * 0.035) * (1.0 - 0.8 * share) * sides * level * p.fill * 1.6;
    }

    // Fläche zwischen Kurve und Nulllinie, zur Kurve hin heller.
    let y = mix(curves[offset + here], curves[offset + here + 1], clamp(place - f32(here), 0.0, 1.0)) * tall;
    let part = select(0.0, at.y / y, abs(y) > 0.5);
    let filled = step(0.0, part) * step(part, 1.0) * inside;
    color += hue * filled * part * part * 0.35 * p.fill * min(abs(y) / (0.35 * tall), 1.0);

    let half = 0.5 * p.width * g.scale;
    let core = clamp(half - away + 0.5, 0.0, 1.0);
    let halo = exp(-max(away - half, 0.0) / (5.0 * g.scale)) * 0.16;
    // Spitzen glühen heller, ein Anschlag hebt die ganze Bahn.
    let peak = smoothstep(0.35, 1.0, abs(at.y) / tall);
    let struck = 1.0 + 0.9 * g.hits[band];
    color += (mix(hue, vec3f(1.0), 0.18 + 0.4 * peak) * core * (1.4 + 1.2 * peak) + hue * halo * (1.0 + peak)) * level * struck
        * p.light * mix(0.35, 1.0, g.hits.w);
    // Schein über die Bahn, stärker bei lautem Bereich.
    color += hue * 0.020 * g.bands[band] * g.bands[band] * struck * exp(-abs(at.y) / (0.45 * tall)) * sides;
    return vec4f(color, 1.0);
}
