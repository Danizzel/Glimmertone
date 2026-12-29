// Gemeinsam für alle Modi. Felder wie in renderer.rs, Struct `Globals`.
const WAVES = 16;
// Eine Welle, fertig zum Überlagern in sound_at. Siehe Swing in sound.rs.
struct Swing {
    way: vec3f,        // Richtung, so lang, wie die Welle fein ist
    start: f32,        // Phase in der Mitte
    pan: f32,          // Lage im Stereobild
    strong: f32,       // Gewicht
    shy: f32,          // so viel davon überlässt sie einer führenden Melodie
    loud: f32,         // Lautstärke ohne das Muster
    strike: f32,       // Anschlag
    unused0: f32,
    unused1: f32,
    unused2: f32,
}

struct Globals {
    size: vec2f,       // Bildgröße in Pixeln
    scale: f32,        // Pixel je Einheit, 1 bei 1080 Zeilen
    time: f32,         // Sekunden
    bands: vec4f,      // Bass, Mitten, Höhen, Gesamtpegel (0 bis 1)
    hits: vec4f,       // Anschläge tief, mittel, hoch (klingen ab), Präsenz (0 = Stille)
    stereo: vec4f,     // Breite, Korrelation, Pegel L, Pegel R
    dt: f32,
    unused: f32,
    grid: vec2f,       // Größe des Zählers für Lichtstaub in Pixeln, siehe dust.wgsl
    db: vec4f,         // Bezugspegel oben, sichtbarer Bereich, Anhebung je Oktave, Alter des neuesten Frames in s
    mood: vec4f,       // Energie (0 ruhig, 1 voll), Einsatz (klingt ab), eigene Zeit (läuft bei voller Musik schneller), neues Cover (1 bis 0 in 3 s)
    force: vec4f,      // Stärke des letzten Anschlags tief, mittel, hoch (0 bis 1)
    since: vec4f,      // Sekunden seit diesem Anschlag
    pulse: vec4f,      // Anschläge tief, mittel, hoch als weiche Welle
    character: vec4f,  // Klang der letzten Sekunden: hell, dicht angeschlagen, breit, viele Töne (0 bis 1)
    tint: vec4f,       // Mitte der Farben (0 bis 1), folgt der Harmonie, dann die Zahl der klingenden Wellen in `swings`
    body: vec4f,       // Bassdrum und Fülle der Musik für Größe und Form der Körper, dann hohe Anschläge, alle fließend
    lead: vec4f,       // Führende Melodie: Höhe (-1 tief bis 1 hoch) und Deutlichkeit, beide fließend, dann Silbe als Licht und Lage im Stereobild
    waves: array<vec4f, WAVES>, // Wellen: Tonhöhe, Lautstärke (fließend), Lage, Anschlag (sofort). Siehe sound.rs
    swings: array<Swing, WAVES>, // Dieselben Wellen zum Überlagern, die klingenden zuerst
}

@group(0) @binding(0) var<uniform> g: Globals;
// Je Stufe links und rechts, 0 bis 1. Dahinter noch einmal alle Stufen beruhigt, siehe Visual::calm.
@group(0) @binding(1) var<storage, read> spectrum: array<vec2f>;
@group(0) @binding(2) var palette_tex: texture_2d<f32>;
@group(0) @binding(3) var soft: sampler;
// Albumcover, linear. Alpha 0 heißt: kein Cover.
@group(0) @binding(4) var cover_tex: texture_2d<f32>;
// Wellen der Anschläge für Abstände vom Ursprung von 0 bis 2, siehe `ripple`.
@group(0) @binding(5) var ripple_tex: texture_2d<f32>;

const PI = 3.14159265359;
const TAU = 6.28318530718;
const BINS = 336u;
const BINS_PER_OCTAVE = 36.0;

struct Screen {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
}

// Ein Dreieck, das den ganzen Bildschirm bedeckt. uv (0, 0) ist oben links.
@vertex
fn vs_fullscreen(@builtin(vertex_index) i: u32) -> Screen {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return Screen(vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}

// Farbe der gewählten Palette, linear. Werte über 1 leuchten in HDR.
fn palette(x: f32) -> vec3f {
    let u = (clamp(x, 0.0, 1.0) * 255.0 + 0.5) / 256.0;
    return textureSampleLevel(palette_tex, soft, vec2f(u, 0.25), 0.0).rgb;
}

// Farbe von Bass (0) über Mitten (0,5) bis Höhen (1). Die drei sind immer gut zu unterscheiden.
fn band_palette(x: f32) -> vec3f {
    let u = (clamp(x, 0.0, 1.0) * 255.0 + 0.5) / 256.0;
    return textureSampleLevel(palette_tex, soft, vec2f(u, 0.75), 0.0).rgb;
}

// Leuchten: Schwaches zeigt die reine Farbe, Starkes wird im Kern weiß.
fn hot(color: vec3f, shine: f32) -> vec3f {
    let peak = max(color.r, max(color.g, color.b));
    return mix(color, vec3f(peak), 0.65 * smoothstep(0.7, 3.0, shine)) * shine;
}

// Spektrum mit weichem Übergang zwischen den Stufen (Catmull-Rom): x = links, y = rechts.
fn spectrum_at(bin: f32) -> vec2f {
    return curve_at(bin, 0);
}

// Dasselbe beruhigt. Danach richten sich die Formen der Szenen.
fn calm_at(bin: f32) -> vec2f {
    return curve_at(bin, i32(BINS));
}

fn curve_at(bin: f32, first: i32) -> vec2f {
    let x = clamp(bin, 0.0, f32(BINS - 1u));
    let i = i32(floor(x));
    let f = x - f32(i);
    let last = i32(BINS) - 1;
    let a = spectrum[first + max(i - 1, 0)];
    let b = spectrum[first + i];
    let c = spectrum[first + min(i + 1, last)];
    let d = spectrum[first + min(i + 2, last)];
    let v = b + 0.5 * f * (c - a + f * (2.0 * a - 5.0 * b + 4.0 * c - d + f * (3.0 * (b - c) + d - a)));
    return clamp(v, vec2f(0.0), vec2f(1.0));
}

// Lage eines Tons im Stereobild aus seinen Pegeln: -1 links, 1 rechts. Wie `pan_of` in modes/tones.rs.
fn pan_at(levels: vec2f) -> f32 {
    return atan(exp2((levels.y - levels.x) * g.db.y * 0.166096)) / (0.25 * PI) - 1.0;
}

// Wie laut ein Ton (0 bis 1) an einer Stelle zwischen links (-1) und rechts (1) klingt: am lautesten dort, wo er im Stereobild
// liegt, daneben leiser.
fn heard(tone: f32, side: f32) -> f32 {
    let levels = calm_at(tone * f32(BINS - 1u));
    let off = side - pan_at(levels);
    return max(levels.x, levels.y) * exp(-0.35 * off * off);
}

// Anschläge tief, mittel, hoch: so stark, wie sie laut waren. In wenigen Bildern da und weich verklingend, damit nichts blitzt.
// `g.hits` sagt dagegen nur, dass einer kam.
fn struck() -> vec3f {
    return g.pulse.xyz;
}

// Der ganze Klang an einer Stelle eines Körpers, siehe sound_at.
struct Field {
    high: f32,      // Ausschlag aller Wellen zusammen, etwa -1 bis 1
    slope: vec3f,   // in welche Richtung er wie steil steigt
    loud: f32,      // wie laut es hier klingt, ohne das Muster, 0 bis 1
    hit: f32,       // wie stark es hier gerade angeschlagen wird, 0 bis 1
    tint: f32,      // Stelle in band_palette
}

// Überlagert die Wellen aller Töne. `at` liegt in einem Körper mit dem Halbmesser 1, `side` ist seine Seite von links (-1) bis rechts (1).
// Die Tonhöhe bestimmt nicht den Ort, sondern die Welle: tiefe Töne wölben den ganzen Körper, hohe kräuseln ihn fein. Die Richtung kommt
// aus der Note, darum hat jeder Akkord sein eigenes Muster. Nichts daran ist Zufall, derselbe Klang sieht immer gleich aus.
// Mit `lead` (0 bis 1) treten die Bässe weiter zurück, dann formt die Melodie die großen Falten.
fn sound_at(at: vec3f, side: f32, lead: f32) -> Field {
    var sum = 0.0;
    var high = 0.0;
    var slope = vec3f(0.0);
    var loud = 0.0;
    var hit = vec3f(0.0);
    var tint = 0.0;
    // Der Raum ist leicht verbogen, sonst sähe man ein Gitter, und die Biegung fließt langsam mit der Musik. Verbögen ihn die lauten Töne,
    // schöbe jeder Bassschlag alle feinen Wellen auf einmal zur Seite.
    let bent = at + 0.20 * sin(1.9 * at.yzx + vec3f(0.7, 2.9, 5.1) + vec3f(0.23, 0.19, 0.27) * g.mood.z)
        + 0.09 * sin(3.7 * at.zxy + vec3f(4.1, 1.3, 2.2) - vec3f(0.17, 0.29, 0.21) * g.mood.z);
    let count = min(i32(g.tint.y), WAVES);
    for (var i = 0; i < count; i++) {
        let wave = g.swings[i];
        let near = exp(-0.45 * (side - wave.pan) * (side - wave.pan));
        let strong = near * (wave.strong - lead * wave.shy);
        // Die Farbe wechselt halb so oft wie die Form, das gibt ruhige Flächen. Aus dem halben Winkel folgt der ganze, das spart ein Drittel
        // der teuren Winkelfunktionen.
        let part = 0.5 * (dot(wave.way, bent) + wave.start);
        let sine = sin(part);
        let cosine = cos(part);
        let s = 2.0 * sine * cosine;
        let c = 1.0 - 2.0 * sine * sine;
        high += strong * c;
        slope -= strong * s * wave.way;
        sum += strong;
        loud += wave.loud * near;
        let struck = wave.strike * near;
        hit += vec3f(struck, struck * c, struck * struck);
        // cos(part + 2.1)
        tint -= strong * (0.504846 * cosine + 0.863209 * sine);
    }
    let share = 1.0 / (0.4 + 0.6 * sum);
    // Je mehr Töne, desto weiter liegen die Farben auseinander.
    let far = 2.6 * tint / (0.15 + sum);
    let color = mix(0.5, g.tint.x, 0.8) + (0.30 + 0.20 * g.character.w) * far / sqrt(1.0 + far * far);
    // Ein Anschlag leuchtet auf den Kämmen seiner eigenen Töne. So hat jeder sein Muster, und es blitzt nicht der ganze Körper.
    let own = smoothstep(-0.1, 1.2, hit.y / sqrt(hit.z + 1e-4));
    let strike = pow(1.0 - exp(-0.15 * hit.x), 1.8) * (0.05 + 0.95 * own);
    return Field(high * share, slope * share, 1.0 - exp(-0.34 * loud), strike, clamp(color, 0.0, 1.0));
}

// Höhen als feines Glitzern auf den Kämmen: Becken, Zupfen, Zischlaute. Jedes Korn hat seine eigene Schwelle, je lauter die Höhen, desto mehr
// glitzern. Im ersten Bild da, dann verklingend.
fn glitter(index: u32, crest: f32) -> f32 {
    let own = random(vec2u(index, 71u));
    let high = pow(g.pulse.z, 0.7) * g.hits.w;
    return smoothstep(own.x, own.x + 0.3, 1.2 * high) * high * crest * crest * (0.25 + 0.75 * own.y * own.y);
}

// Wie deutlich die Melodie das Bild gerade formt. `share` ist der Regler der Szene.
fn led(share: f32) -> f32 {
    return share * g.lead.y * g.hits.w;
}

// Wellen, die von Anschlägen ausgehen und nach außen laufen: x für die Form, y für das Licht, z nur die der tiefen Anschläge. `far` ist der
// Abstand vom Ursprung, 1 am Rand. Vorgerechnet in `ripples` in sound.rs.
fn ripple(far: f32) -> vec3f {
    return textureSampleLevel(ripple_tex, soft, vec2f((clamp(0.5 * far, 0.0, 1.0) * 255.0 + 0.5) / 256.0, 0.5), 0.0).xyz;
}

// Wie voll die Musik gemessen am Stück gerade ist: 0 ruhig, 1 voll. Danach richten sich Größe und Dichte der Szenen.
fn fullness() -> f32 {
    return clamp(smoothstep(0.10, 0.85, g.mood.x) + g.mood.y, 0.0, 1.0) * g.hits.w;
}

// Dasselbe ohne Sprung, für Größe und Form.
fn openness() -> f32 {
    return g.body.y * g.hits.w;
}

// Wie Visual::spectrum_value: 8-Bit-Wert des Spektrums (0 bis 1 aus der Textur) in einen Bildwert von 0 bis 1.
fn level(code: f32, bin: f32) -> f32 {
    let octave = log2(27.5 / 1000.0) + bin / BINS_PER_OCTAVE;
    let tilt = g.db.z * select(0.5 * octave, octave, octave > 0.0);
    let db = -100.0 + code * 102.0 + tilt;
    return clamp((db - g.db.x) / g.db.y + 1.0, 0.0, 1.0) * step(0.001, code);
}

// Weiche Grenze: Leises bleibt, wie es ist, Lautes rückt nach oben hin zusammen. Abgeschnitten sähe alles Laute gleich aus.
fn shoulder(value: f32) -> f32 {
    let x = max(value, 0.0);
    return min(1.12 * x / pow(1.0 + x * x * x * x, 0.25), 1.0);
}

// Kantenglättung: 1 innerhalb von `width` Pixeln um 0, weicher Rand.
fn line(distance: f32, width: f32) -> f32 {
    return clamp(0.5 * width + 0.5 - abs(distance), 0.0, 1.0);
}

// Nimmt der Modus seine festen Farben oder die gewählte Palette?
fn fixed_colors() -> bool {
    return textureLoad(palette_tex, vec2i(0), 0).a < 0.5;
}

// Sollen die Farben direkt aus dem Albumcover kommen?
fn cover_colors() -> bool {
    return textureLoad(palette_tex, vec2i(0), 0).a > 1.5;
}

// Ruhige Teile sind dunkler als volle.
fn stage_light() -> f32 {
    return mix(0.40, 1.0, fullness());
}

// Farben der drei Bereiche: 0 Bass, 1 Mitten, 2 Höhen.
fn band_color(band: u32) -> vec3f {
    if !fixed_colors() {
        return palette(0.44 + 0.23 * f32(band));
    }
    return band_palette(0.5 * f32(band));
}

fn hash(p: vec2f) -> f32 {
    var q = fract(vec3f(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

// Vier Zufallszahlen von 0 bis 1 (pcg4d), auch für sehr viele aufeinanderfolgende Nummern gut verteilt.
fn random(seed: vec2u) -> vec4f {
    var v = vec4u(seed.x, seed.y, seed.x ^ 0x9E3779B9u, seed.y + 0x7F4A7C15u) * 1664525u + 1013904223u;
    v.x += v.y * v.w; v.y += v.z * v.x; v.z += v.x * v.y; v.w += v.y * v.z;
    v ^= v >> vec4u(16u);
    v.x += v.y * v.w; v.y += v.z * v.x; v.z += v.x * v.y; v.w += v.y * v.z;
    return vec4f(v >> vec4u(8u)) / 16777216.0;
}

// Weiches Rauschen von 0 bis 1.
fn noise3(q: vec3f) -> f32 {
    let i = floor(q);
    let f = fract(q);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let a = i.xy + vec2f(i.z * 37.0, i.z * 17.0);
    let b = a + vec2f(37.0, 17.0);
    let e = vec2f(1.0, 0.0);
    let low = mix(mix(hash(a), hash(a + e), u.x), mix(hash(a + e.yx), hash(a + e.xx), u.x), u.y);
    let high = mix(mix(hash(b), hash(b + e), u.x), mix(hash(b + e.yx), hash(b + e.xx), u.x), u.y);
    return mix(low, high, u.z);
}

// Strömung ohne Quellen: Sie verwirbelt die Punkte, ohne Löcher zu reißen.
fn swirl(at: vec2f, time: f32) -> vec2f {
    let d = 0.02;
    var sum = vec2f(0.0);
    var scale = 2.6;
    var weight = 1.0;
    for (var octave = 0; octave < 3; octave++) {
        let q = vec3f(at * scale + 40.0, time * (0.5 + 0.3 * f32(octave)) + 11.0 * f32(octave));
        let dx = noise3(q + vec3f(d, 0.0, 0.0)) - noise3(q - vec3f(d, 0.0, 0.0));
        let dy = noise3(q + vec3f(0.0, d, 0.0)) - noise3(q - vec3f(0.0, d, 0.0));
        sum += weight * vec2f(dy, -dx) / (2.0 * d);
        scale *= 2.1;
        weight *= 0.55;
    }
    return sum;
}

// Kamera, die um den Mittelpunkt kreist.
struct View {
    eye: vec3f,
    right: vec3f,
    up: vec3f,
    front: vec3f,
    zoom: f32,  // Bildhöhen je Einheit im Abstand 1
}

// `turn` um die Hochachse, `tilt` nach oben, beide im Bogenmaß.
fn orbit(center: vec3f, turn: f32, tilt: f32, distance: f32, zoom: f32) -> View {
    let front = -vec3f(sin(turn) * cos(tilt), sin(tilt), -cos(turn) * cos(tilt));
    let right = vec3f(cos(turn), 0.0, sin(turn));
    return View(center - front * distance, right, cross(front, right), front, zoom);
}

// Lage im Bild in Bildhöhen von der Mitte (y nach oben) und Abstand nach vorn.
fn in_view(view: View, at: vec3f) -> vec3f {
    let to = at - view.eye;
    let deep = dot(to, view.front);
    return vec3f(vec2f(dot(to, view.right), dot(to, view.up)) * view.zoom / max(deep, 0.02), deep);
}
