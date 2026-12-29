// Modus C: Stereofeld. Gestaffelte Kurven, eine je Tonlage, tiefe vorn und unten. Siehe stereo.rs.
// Je Stelle die Höhe jetzt und die kurz davor.
@group(2) @binding(0) var<storage, read> heights: array<vec2f>;

// Wie in stereo.rs.
const AREA = vec4f(0.08, 0.04, 0.92, 0.94);
const ROWS = 24;
const COLUMNS = 97;
const REACH = 2.6;

// Blau links, Weiß in der Mitte, Orange rechts. Bei einer Palette links ihr dunkler, rechts ihr heller Teil.
fn pan_color(pan: f32) -> vec3f {
    if !fixed_colors() {
        let shade = palette(select(0.78, 0.42, pan < 0.0));
        return mix(palette(1.0) * 0.45, shade, smoothstep(0.05, 0.60, abs(pan)));
    }
    let side = select(vec3f(1.0, 0.30, 0.04), vec3f(0.10, 0.40, 1.0), pan < 0.0);
    return mix(vec3f(0.80, 0.78, 0.76), side, smoothstep(0.05, 0.60, abs(pan)));
}

// Höhe einer Zeile an der Stelle x (0 bis 1), ihre Steigung und wie viel eben erst dazukam, weich zwischen den Stützstellen (kubischer
// B-Spline).
fn curve(row: i32, x: f32) -> vec3f {
    let at = x * f32(COLUMNS - 1);
    let i = i32(floor(at));
    let f = at - f32(i);
    let e = 1.0 - f;
    let w = vec4f(e * e * e, 4.0 - 6.0 * f * f + 3.0 * f * f * f, 4.0 - 6.0 * e * e + 3.0 * e * e * e, f * f * f) / 6.0;
    let d = vec4f(-0.5 * e * e, -2.0 * f + 1.5 * f * f, 2.0 * e - 1.5 * e * e, 0.5 * f * f);
    // Ohne Schleife: Mit einer, die `v[k]` füllt, braucht DX12 zum Übersetzen eine ganze Sekunde.
    let c = row * COLUMNS + clamp(i + vec4i(-1, 0, 1, 2), vec4i(0), vec4i(COLUMNS - 1));
    let v = mat4x2f(heights[c.x], heights[c.y], heights[c.z], heights[c.w]);
    let here = v * w;
    return vec3f(here.x, (v * d).x * f32(COLUMNS - 1), max(here.x - here.y, 0.0));
}

@fragment
fn fs_show(in: Screen) -> @location(0) vec4f {
    let at = (in.uv - AREA.xy) / (AREA.zw - AREA.xy);
    let area = g.size * (AREA.zw - AREA.xy);
    if at.x < 0.0 || at.x > 1.0 || at.y < -0.02 || at.y > 1.0 {
        return vec4f(0.0, 0.0, 0.0, 1.0);
    }
    // Pixel je Zeile und Höhe über dem unteren Rand in Zeilen.
    let step = area.y / (f32(ROWS) - 1.0 + REACH);
    let high = (1.0 - at.y) * area.y / step;
    let tint = pan_color(2.0 * at.x - 1.0);
    // Zu den Rändern läuft jede Kurve aus.
    let ends = smoothstep(0.0, 0.03, at.x) * smoothstep(1.0, 0.97, at.x);

    var color = vec3f(0.0);
    var open = 1.0;
    // Von vorn nach hinten: Was verdeckt ist, wird nicht mehr gezeichnet.
    for (var row = max(i32(ceil(high - REACH * p.lift - 0.2)), 0); row <= min(i32(floor(high)) + 1, ROWS - 1); row++) {
        let here = curve(row, at.x);
        let top = f32(row) + REACH * p.lift * here.x;
        // Abstand zur Kurve in Pixeln, quer zu ihr gemessen.
        let slope = REACH * p.lift * here.y * step / area.x;
        let off = (high - top) * step / sqrt(1.0 + slope * slope);
        let edge = line(off, 1.5 * clamp(g.scale, 0.8, 2.0));
        let below = clamp(0.5 - off, 0.0, 1.0);
        let loud = clamp(here.x, 0.0, 1.0);
        // Unter dem Kamm liegt ein Schein, der nach unten ausläuft. Was eben erst dazukam, leuchtet kurz auf.
        let shade = (0.015 + 0.46 * loud + 1.1 * here.z) * exp(-1.3 * max(top - high, 0.0)) * smoothstep(0.03, 0.34, loud);
        let rim = 0.045 + 0.85 * smoothstep(0.02, 0.60, loud) + 1.6 * here.z;
        color += open * tint * ends * mix(shade * below, rim, edge);
        open *= 1.0 - max(below, edge);
        if open < 0.01 {
            break;
        }
    }
    // Hilfslinien liegen ganz hinten.
    let marks = line((at.x - 0.5) * area.x, 1.0) + 0.4 * (line((at.x - 0.25) * area.x, 1.0) + line((at.x - 0.75) * area.x, 1.0));
    color += open * vec3f(0.035, 0.038, 0.046) * marks;
    return vec4f(color * p.light, 1.0);
}
