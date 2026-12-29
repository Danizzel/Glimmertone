// Klangkugel. Ein Planet aus Lichtstaub, dessen Oberfläche schwingt: Jeder Ton schickt seine Welle durch die ganze Kugel, tiefe wölben
// sie weit, hohe kräuseln sie fein. Zusammen ergeben sie eine Landschaft, die nur dieser Klang hat. Die Vorderseite ist das Stereobild
// von links nach rechts. Von Anschlägen laufen Wellen durch den Ring. Alles entsteht in jedem Bild neu aus dem Ton, nur die Fontänen
// fliegen. Die Mitte ist der Ursprung, y zeigt nach oben, z vom Betrachter weg. Eine Bildhöhe ist 1.
struct Point {
    place: vec4f,   // Fontäne: Ort, Rest der Lebenszeit in s
    motion: vec4f,  // Geschwindigkeit, Farbe (kleiner 0 = wartet unsichtbar)
}

@group(2) @binding(0) var<storage, read_write> moving: array<Point>;
@group(2) @binding(1) var<storage, read> points: array<Point>;

// So viele Körner hat jeder Punkt.
const GRAINS = 14u;
// Nur jeder so vielte Punkt ist auch ein großer Lichtpunkt, wie in planet.rs. Danach kommen die Sterne im Hintergrund.
const STAR = 24u;
// Wie in planet.rs.
const RADIUS = 0.225;
const CALM = 0.70;
const AWAY = 1.7;
// Achse des Rings und zwei Richtungen in seiner Ebene.
const AXIS = vec3f(0.1392, 0.9903, 0.0);
const RING_X = vec3f(0.9903, -0.1392, 0.0);
const RING_Z = vec3f(0.0, 0.0, -1.0);

const SURFACE = 0u;
const FOUNTAIN = 1u;
const RING = 2u;

fn camera() -> View {
    return orbit(vec3f(0.0), radians(p.turn), radians(p.tilt), AWAY, AWAY * p.near);
}

// Von 25 Punkten gehören 17 zur Oberfläche, 3 zu den Fontänen und 5 zum Ring.
fn kind_of(index: u32) -> u32 {
    let at = index % 25u;
    return select(select(RING, FOUNTAIN, at < 20u), SURFACE, at < 17u);
}

// Der wievielte Punkt seiner Art ist er?
fn rank_of(index: u32, kind: u32) -> u32 {
    let at = index % 25u;
    return select(select(index / 25u * 5u + at - 20u, index / 25u * 3u + at - 17u, kind == FOUNTAIN), index / 25u * 17u + at, kind == SURFACE);
}

// Der Klang an einer Stelle der Kugel, `n` zeigt von der Mitte dorthin.
// Etwas engere Wellen als in den anderen Szenen: So wachsen Berge und Täler, und die Kugel bleibt eine Kugel.
fn sound_on(n: vec3f) -> Field {
    var field = sound_at(1.30 * n, n.x, min(led(p.voice), 1.0));
    field.slope *= 1.30;
    return field;
}

// Halbmesser der Kugel: in ruhigen Teilen klein, die Bassdrum hebt sie sanft an.
fn size_now() -> f32 {
    return RADIUS * mix(CALM, 1.0, openness()) * (1.0 + 0.07 * g.body.x);
}

// Die Melodie wölbt die Kugel dort aus, wo sie gerade liegt: hoch gesungen oben, tief gesungen unten. So wandert der ganze Umriss mit.
fn sung_at(n: vec3f, field: Field) -> f32 {
    let off = (n.y - 0.95 * g.lead.x - 0.12 * field.high) / 0.45;
    return exp(-off * off) * (0.85 + 0.35 * n.x * g.lead.w);
}

// Anschläge gehen vorn in der Mitte aus und laufen über die Kugel bis zu ihrem Rand (1), danach weiter durch den Ring.
fn way_on(n: vec3f) -> f32 {
    return acos(clamp(dot(n, vec3f(0.0, 0.196, -0.981)), -1.0, 1.0)) / (0.5 * PI);
}

fn mountain(field: Field, wave: f32) -> f32 {
    return p.lift * g.hits.w * (0.030 * field.loud + 0.150 * field.high * (0.25 + 0.75 * field.loud) + 0.030 * wave);
}

@compute @workgroup_size(256)
fn cs_step(@builtin(global_invocation_id) id: vec3u) {
    let index = id.x;
    if index >= arrayLength(&moving) || kind_of(index) != FOUNTAIN {
        return;
    }
    var point = moving[index];
    let dt = min(g.dt, 0.033);
    let r = length(point.place.xyz);
    point.place.w -= dt;
    if point.place.w > 0.0 && r > 0.8 * RADIUS * CALM {
        // Schwerkraft zieht zurück.
        let up = point.place.xyz / max(r, 1e-3);
        point.motion = vec4f(point.motion.xyz - (up * 0.22 * pow(RADIUS / r, 2.0) + point.motion.xyz * 0.5) * dt, point.motion.w);
        point.place = vec4f(point.place.xyz + point.motion.xyz * dt, point.place.w);
        moving[index] = point;
        return;
    }
    // Wartet auf einen Anschlag. Die Fontäne bricht dort aus, wo er die Kugel am stärksten trifft.
    let seed = u32(g.time * 240.0);
    let start = random(vec2u(index, seed + 7u));
    let more = random(vec2u(index, seed + 8u));
    point.motion = vec4f(0.0, 0.0, 0.0, -1.0);
    point.place = vec4f(0.0);
    let fresh = max(g.force.x * exp(-g.since.x * 18.0), max(g.force.y * exp(-g.since.y * 18.0), g.force.z * exp(-g.since.z * 18.0)));
    // Meist ist nichts zu tun, dann bleibt die Rechnung für den Klang aus.
    if start.y < 0.9 * p.jets * fresh * fresh * g.hits.w {
        let y = 2.0 * more.x - 1.0;
        let n = vec3f(sqrt(1.0 - y * y) * cos(more.y * TAU), y, sqrt(1.0 - y * y) * sin(more.y * TAU));
        let field = sound_on(n);
        let there = min(4.0 * field.hit, 1.0) * smoothstep(0.05, 0.5, field.high);
        if start.w < there {
            let way = normalize(n + 0.10 * (more.zwz + random(vec2u(index, seed + 9u)).xyz - 1.0));
            point.place = vec4f(n * (size_now() + mountain(field, 0.0)), 0.8 + 0.9 * start.z);
            point.motion = vec4f(way * (0.14 + 0.34 * fresh * more.w), field.tint);
        }
    }
    moving[index] = point;
}

// Liegt die Kugel zwischen Auge und Ort?
fn hidden(eye: vec3f, at: vec3f) -> bool {
    let to = at - eye;
    let far = length(to);
    let ray = to / far;
    let close = -dot(eye, ray);
    let gap = dot(eye, eye) - close * close;
    let r = size_now() * 0.98;
    return gap < r * r && far > close;
}

struct Shown {
    at: vec3f,
    trail: vec3f,
    light: f32,
    tint: f32,
    spike: f32,     // wie stark der Anschlag hier ist
    crest: f32,     // 1 auf den Bergen
}

// Auf Kugel und Ring hat jedes Korn seinen eigenen Platz und spürt dort selbst jeden Ton. Die einer Fontäne fliegen miteinander.
fn shown(index: u32, grain: u32, view: View) -> Shown {
    let kind = kind_of(index);
    let raw = random(vec2u(index * GRAINS + grain, 2u));
    let own = evenly(rank_of(index, kind) * GRAINS + grain);
    let full = openness();
    let size = size_now();
    let awake = stage_light() * mix(0.35, 1.0, g.hits.w);
    if kind == SURFACE {
        let y = 2.0 * own.x - 1.0;
        let along = own.y * TAU + g.mood.z * 0.03 * p.spin;
        let n = vec3f(sqrt(max(1.0 - y * y, 0.0)) * vec2f(cos(along), sin(along)), y).xzy;
        let field = sound_on(n);
        let far = way_on(n);
        let beat = ripple(far);
        let wave = beat.x;
        let glow = beat.y;
        let lead = led(p.voice);
        let sung = sung_at(n, field);
        // Anderswo gibt sie etwas nach, sonst würde sie nur größer.
        let lift = mountain(field, wave) * (1.0 - 0.10 * min(lead, 1.0)) + p.lift * lead * (0.150 * sung - 0.055);
        // Ein Teil der Punkte liegt genau auf der Oberfläche, der Rest schwebt als Hülle darunter.
        let fill = select(1.6 * raw.z, 1.0, raw.z > 0.62);
        let at = n * (size + lift * fill + 0.003 * raw.w);
        // Die Oberfläche steht quer zu ihrer Steigung, danach richtet sich das Licht.
        let steep = 0.7 * (field.slope - n * dot(field.slope, n)) * (0.25 + 0.75 * field.loud);
        let normal = normalize(n - steep);
        let facing = dot(n, normalize(view.eye - at));
        // Die Rückseite ist verdeckt. Am Rand zeigt sich, was über die Kugel hinausragt.
        let seen = smoothstep(-0.10 - 1.6 * max(lift, 0.0) / size, 0.12, facing);
        // Am Rand liegen viele Punkte hintereinander, das gleicht der Blickwinkel aus.
        let flat_ = mix(0.40, 1.0, smoothstep(0.0, 0.7, facing));
        let there = smoothstep(0.0, 0.15, mix(0.45, 1.0, full) - raw.x + field.loud);
        // Licht von links oben. Kämme leuchten von selbst, Täler bleiben dunkel.
        let day = 0.35 + 0.95 * max(dot(normal, normalize(view.up * 0.5 - view.right * 0.6 - view.front * 0.7)), 0.0);
        let crest = smoothstep(-0.35, 0.75, field.high);
        let light = mix(0.75, 1.0, full) * (0.03 + 0.09 * full + (0.35 + 0.65 * fill * fill) * field.loud * (0.22 + 2.6 * crest * crest) + lead * sung * sung * (0.14 + 0.95 * g.lead.z) * (0.45 + 0.55 * crest) + (0.45 * glow + 6.0 * field.hit) * (0.4 + 0.6 * crest)) * day * seen * flat_ * there;
        return Shown(at, vec3f(0.0), light * awake, field.tint, max(field.hit, 0.6 * glow) * crest, crest * seen);
    }
    if kind == FOUNTAIN {
        let point = points[index];
        let left = clamp(point.place.w * 1.6, 0.0, 1.0);
        return Shown(point.place.xyz, point.motion.xyz * 0.06, 1.1 * left * step(0.0, point.motion.w) * step(0.001, point.place.w), max(point.motion.w, 0.0), 0.0, 0.0);
    }
    // Der Ring: eine einzige Scheibe aus feinen Fäden. Jeder Anschlag läuft als Welle durch sie nach außen.
    let within = pow(own.x, 0.8);
    let angle = own.y * TAU + g.mood.z * 0.10 * p.spin;
    let place = RING_X * cos(angle) + RING_Z * sin(angle);
    let field = sound_at(place * (0.7 + 0.5 * within), place.x, min(led(p.voice), 1.0));
    let r = (0.345 + 0.235 * within) * mix(0.80, 1.0, full) * (1.0 + 0.05 * field.high * field.loud);
    let wave = ripple(0.85 + 0.45 * within).x;
    let at = place * (r + 0.010 * wave) + AXIS * ((raw.y - 0.5) * (0.008 + 0.012 * field.loud) + 0.030 * wave + 0.022 * field.high * field.loud);
    // Der Ring franst innen und außen aus, seine Fäden sind die Wellen des Klangs.
    let edge = smoothstep(0.0, 0.12, within) * smoothstep(1.0, 0.75, within);
    let thread = 0.35 + 0.65 * smoothstep(-0.2, 0.6, field.high);
    let light = (0.05 + 0.05 * full + 0.30 * field.loud * thread + 2.6 * wave * (0.4 + 0.6 * thread)) * edge * awake;
    return Shown(at, vec3f(0.0), light, field.tint, wave * thread, 0.5 * thread * edge);
}

// Halbmesser der Unschärfe in Bildhöhen: Scharf ist die Vorderseite der Kugel.
fn blur(deep: f32) -> f32 {
    return 0.006 * abs(AWAY / max(deep, 0.05) - 1.10);
}

@compute @workgroup_size(256)
fn cs_dust(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= min(u32(p.count * 1000.0), arrayLength(&points)) {
        return;
    }
    let view = camera();
    let flies = kind_of(id.x) == FOUNTAIN;
    let share = dust_share() * 1050.0 / (f32(GRAINS) * max(p.count, 20.0));
    for (var grain = 0u; grain < GRAINS; grain++) {
        let own = random(vec2u(id.x, 11u + grain));
        let more = random(vec2u(id.x, 31u + grain));
        let now = shown(id.x, grain, view);
        let light = now.light * share;
        if light < 0.0002 {
            continue;
        }
        let stray = select(0.0008, 0.0026, flies) + 0.014 * pow(own.w, 18.0);
        let at = now.at - now.trail * own.x + (more.xyz + more.yzw - 1.0) * stray;
        let seen = in_view(view, at);
        if seen.z < 0.1 || hidden(view.eye, at) {
            continue;
        }
        let angle = own.y * TAU;
        let lens = vec2f(cos(angle), sin(angle)) * sqrt(own.z) * blur(seen.z);
        scatter(seen.xy + lens, light, now.tint, more);
    }
}

@vertex
fn vs_point(@builtin(vertex_index) corner: u32, @builtin(instance_index) instance: u32) -> PointOut {
    let view = camera();
    let many = u32(p.count * 1000.0) / STAR;
    if instance >= many {
        // Sterne weit hinten, sie leuchten mit den Becken auf.
        let star = random(vec2u(instance - many, 77u));
        let y = 2.0 * star.x - 1.0;
        let far = vec3f(sqrt(max(1.0 - y * y, 0.0)) * vec2f(cos(star.y * TAU), sin(star.y * TAU)), y) * 14.0;
        let seen = in_view(view, far);
        if seen.z < 1.0 || hidden(view.eye, far) {
            return no_spark();
        }
        let light = 1.4 * pow(star.w, 5.0) * (0.25 + 1.2 * g.body.z * g.body.z) + 0.08;
        return spark(corner, seen.xy, seen.xy, 0.0008 + 0.0007 * pow(star.w, 8.0), 0.0009, 0.0, band_palette(g.tint.x) * light * p.light);
    }
    let index = instance * STAR;
    let now = shown(index, 0u, view);
    let seen = in_view(view, now.at);
    // Große Lichtpunkte gibt es nur bei Anschlägen.
    let rank = pow(random(vec2u(index, 5u)).x, 7.0);
    let light = now.light * (0.02 + 1.2 * rank) + 0.7 * now.spike * now.spike * rank + 0.35 * glitter(index, now.crest);
    if light < 0.02 || seen.z < 0.1 || hidden(view.eye, now.at) {
        return no_spark();
    }
    let tail = in_view(view, now.at - now.trail * 0.6);
    let base = 0.0011 * AWAY / seen.z;
    return spark(corner, seen.xy, tail.xy, base * (1.0 + 0.8 * rank), base, blur(seen.z), hot(band_palette(now.tint), 1.6 * light) * p.light);
}

// Weiche Lufthülle um die Kugel. Sie leuchtet mit der Bassdrum auf.
@fragment
fn fs_air(in: Screen) -> @location(0) vec4f {
    let at = (in.uv - 0.5) * vec2f(g.size.x / g.size.y, -1.0);
    let off = length(at) - size_now() * p.near;
    let rim = select(exp(-off / (0.050 * p.near)), exp(off / (0.045 * p.near)), off < 0.0);
    let light = 0.045 * rim * (0.15 + 0.35 * openness() + 1.6 * g.body.x * g.body.x) * mix(0.3, 1.0, g.hits.w);
    return vec4f(band_palette(g.tint.x) * light * p.light, 1.0);
}
