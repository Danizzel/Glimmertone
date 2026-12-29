// Klangfiguren. Sand auf einer schwingenden Platte sammelt sich dort, wo sie stillsteht, und jede Schwingung hat ihre eigene Figur.
// Hier schwingt eine ganze Blüte: Der Staub sammelt sich auf Hüllen, die ineinanderliegen wie Blätter. Alle Töne zugleich verbiegen
// Hüllen und Umriss, jeder mit seiner eigenen Welle, siehe sound_at. Das Muster wiederholt sich rundum in jedem Blatt, wie bei Chladni.
// Leise Musik schließt die Blüte, volle öffnet sie. Wie viele Blätter sie hat, wie tief sie eingeschnitten sind und wie stark sie sich
// dreht, folgt langsam dem Charakter der Musik, siehe figure.rs.
// Gerechnet wird in einer Kugel mit dem Halbmesser 1, erst beim Zeichnen bekommt sie ihre Form.
struct Point {
    place: vec4f,   // Ort in der Kugel, Rest der Lebenszeit in s
    motion: vec4f,  // unbenutzt, ganze Lebenszeit (0 = noch nie gesetzt)
}

struct Body {
    petals: f32,    // Zahl der Blätter, auch dazwischen
    depth: f32,     // wie tief sie eingeschnitten sind, 0 bis 1
    twist: f32,     // Drehung von der Mitte bis zum Rand, im Bogenmaß
    shells: f32,    // wie dicht die Hüllen liegen
    turn: f32,      // langsame Drehung
    unused0: f32,
    unused1: f32,
    unused2: f32,
}

@group(2) @binding(0) var<storage, read_write> moving: array<Point>;
@group(2) @binding(1) var<storage, read> body: Body;
@group(2) @binding(2) var<storage, read> points: array<Point>;

// So viele Körner hat jeder Punkt, und so weit liegen sie um ihn herum.
const GRAINS = 14u;
const SPREAD = 0.022;
const STAR = 24u;   // wie in figure.rs
// So stark verbiegt der Klang die Hüllen, gemessen in Wellen.
const BEND = 3.0;
const AWAY = 4.2;

fn camera() -> View {
    return orbit(vec3f(0.0), radians(p.turn), radians(p.tilt), AWAY, 0.42 * AWAY * p.near);
}

// Blattzahl dieses Punkts. Zwischen zwei Zahlen gehören die Punkte teils zur einen, teils zur anderen Figur, so blenden sie ineinander.
fn petals_of(index: u32) -> f32 {
    let few = floor(body.petals);
    return few + f32(random(vec2u(index, 9u)).x < smoothstep(0.2, 0.8, body.petals - few));
}

struct Hull {
    field: Field,
    wave: f32,      // wo im Blatt, 1 in seiner Mitte, -1 dazwischen
    slope: vec3f,   // Richtung quer zur Hülle, in der Kugel
    off: f32,       // Abstand zur nächsten Hülle, gemessen in Wellen
}

fn hull_at(at: vec3f, petals: f32) -> Hull {
    let r = max(length(at), 0.02);
    let s = max(length(at.xz), 0.02);
    let out = at.xz / s;
    let around = vec2f(-out.y, out.x);
    // Rundum gefaltet: Nach jedem Blatt wiederholt sich das Muster. Die Seite im Raum bleibt die Seite im Stereobild.
    let angle = petals * (atan2(at.z, at.x) + body.turn + body.twist * s);
    let c = cos(angle);
    let n = sin(angle);
    let q = vec3f(0.62 * s * c, at.y, 0.62 * s * n);
    let field = sound_at(q, clamp(at.x / max(s, 0.35), -1.0, 1.0), min(led(p.voice), 1.0));
    let along = 0.62 * (field.slope.x * c + field.slope.z * n);
    let across = 0.62 * petals * (field.slope.z * c - field.slope.x * n);

    let bend = 1.3 * body.depth * smoothstep(0.0, 0.5, s);
    let tight = 8.5 * body.shells * p.detail;
    let phase = tight * r - bend * c + BEND * field.high;
    let flat_ = out * BEND * (along + across * body.twist * s) + around * (BEND * across + bend * petals * n / s);
    let slope = tight * at / r + vec3f(flat_.x, BEND * field.slope.y, flat_.y);
    return Hull(field, c, slope, phase - PI * round(phase / PI));
}

@compute @workgroup_size(256)
fn cs_step(@builtin(global_invocation_id) id: vec3u) {
    let index = id.x;
    if index >= arrayLength(&moving) {
        return;
    }
    var point = moving[index];
    let dt = min(g.dt, 0.033);
    point.place.w -= dt;
    if point.place.w <= 0.0 {
        // Gleichmäßig in der Kugel verteilt, von unten nach oben geordnet. Beim ersten Mal sterben nicht alle zugleich.
        let own = random(vec2u(index, u32(g.time * 60.0) + 3u));
        let life = 2.5 + 4.0 * own.w;
        let y = 2.0 * in_order(index, own.x, p.count * 1000.0) - 1.0;
        let way = vec3f(sqrt(1.0 - y * y) * cos(own.y * TAU), y, sqrt(1.0 - y * y) * sin(own.y * TAU));
        point.place = vec4f(way * pow(own.z, 1.0 / 3.0), select(life, life * fract(own.w * 91.0), point.motion.w == 0.0));
        point.motion = vec4f(0.0, 0.0, 0.0, life);
    }
    // Er wandert nur nach innen und außen zur nächsten Hülle. So bleibt er rundum gleichmäßig verteilt und rutscht nicht zu Fäden
    // zusammen. Wo nichts klingt, zieht auch nichts.
    let hull = hull_at(point.place.xyz, petals_of(index));
    let r = max(length(point.place.xyz), 0.02);
    let out = point.place.xyz / r;
    let steep = max(dot(hull.slope, out), 2.5);
    // Ganz innen gibt es keine Hülle mehr, dort geht es zur nächsten hinaus.
    let off = select(hull.off, hull.off - PI, r - hull.off / steep < 0.14);
    let way = -off / steep * (1.0 - exp(-9.0 * smoothstep(0.02, 0.25, hull.field.loud) * dt));
    point.place = vec4f(out * clamp(r + way, 0.02, 1.25), point.place.w);
    moving[index] = point;
}

struct Shown {
    at: vec3f,
    light: f32,
    tint: f32,
    spike: f32,     // wie stark der Anschlag hier ist
    crest: f32,     // 1 auf den Kämmen der Hüllen
}

// `grain` ist die Nummer des Korns, `hull` die Hülle an seiner Stelle.
fn shown(grain: u32, point: Point, hull: Hull, view: View) -> Shown {
    let own = random(vec2u(grain, 1u));
    let place = point.place.xyz;
    let full = openness();
    let field = hull.field;
    let s = length(place.xz);

    // Anschläge laufen als Wellen von der Mitte durch den ganzen Körper.
    let far = length(place) * 0.8;
    let beat = ripple(far);
    let wave = beat.x;
    let glow = beat.y;
    let swell = p.jump * (0.16 * wave + 0.06 * g.body.x);
    let push = field.high * (0.25 + 0.75 * field.loud) * g.hits.w;
    let wide = mix(0.70, 1.0, full) * (0.72 + 0.22 * field.loud + 0.34 * push + swell) * (1.0 + 0.42 * body.depth * hull.wave * smoothstep(0.1, 0.9, s));
    // Je voller die Musik, desto flacher und weiter öffnet sich die Blüte. In ruhigen Teilen stehen die Blätter hoch.
    let open = 0.35 + 0.65 * full;
    let rise = mix(0.95, 0.30, open) * s * s - 0.16;
    // Die Melodie zieht einen Kelch aus der Mitte der Blüte: je höher gesungen, desto weiter nach oben. Die Blätter schwingen sanft mit.
    let lead = led(p.voice);
    let inner = exp(-5.0 * s * s);
    let sung = lead * ((0.36 + 0.42 * g.lead.x) * inner + 0.09 * g.lead.x * s);
    let at = vec3f(place.x * wide * mix(0.75, 1.12, open), 0.60 * place.y * wide + rise * wide + 0.10 * push + sung, place.z * wide * mix(0.75, 1.12, open));
    let deep = in_view(view, at).z;

    let life = point.motion.w - point.place.w;
    // Ganz außen löst sich der Staub auf, sonst blieben dort einzelne Flocken stehen.
    let fade = smoothstep(0.0, 0.5, min(life, point.place.w)) * smoothstep(1.22, 1.0, length(place));
    // Hüllen sind durchscheinend: Wo man an ihnen entlangsieht, sind sie heller. Hinten wird es dunkler.
    let normal = hull.slope / max(length(hull.slope), 1e-3);
    let rim = 1.0 - abs(dot(normal, view.front));
    let shade = 0.35 + 0.85 * rim * rim;
    let depth = clamp(1.0 - 0.55 * (deep - AWAY + 0.25), 0.25, 1.5);
    let there = smoothstep(0.0, 0.15, mix(0.45, 1.0, full) - own.w + field.loud);
    let crest = smoothstep(-0.5, 0.7, field.high);
    let light = shade * (0.05 + 0.04 * full + field.loud * (0.10 + 0.62 * crest * crest) + lead * inner * (0.04 + 0.32 * g.lead.z) * (0.45 + 0.55 * crest) + (2.9 * field.hit + 0.28 * glow) * (0.4 + 0.6 * crest))
        * (0.45 + 0.75 * exp(-1.6 * abs(hull.off))) * 1.6 * depth * fade * there * stage_light() * mix(0.4, 1.0, g.hits.w);
    return Shown(at, light, field.tint, max(field.hit, 0.6 * glow) * crest, crest * fade);
}

fn blur(deep: f32) -> f32 {
    return 0.008 * abs((AWAY - 0.6) / max(deep, 0.1) - 1.0);
}

@compute @workgroup_size(256)
fn cs_dust(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= min(u32(p.count * 1000.0), arrayLength(&points)) {
        return;
    }
    let view = camera();
    let point = points[id.x];
    let petals = petals_of(id.x);
    let hull = hull_at(point.place.xyz, petals);
    let r = max(length(point.place.xyz), 0.02);
    let share = dust_share() * 1050.0 / (f32(GRAINS) * max(p.count, 20.0));
    for (var grain = 0u; grain < GRAINS; grain++) {
        let own = random(vec2u(id.x, 11u + grain));
        let more = random(vec2u(id.x, 31u + grain));
        let off = more.xyz + more.yzw - 1.0;
        // Es liegt neben seinem Punkt auf derselben Hülle. Deren Steigung sagt ungefähr, wo das ist. Dort spürt es selbst jeden Ton und rückt
        // auf die Hülle, so bleiben feine Falten scharf.
        let out = normalize(point.place.xyz / r + off * SPREAD / max(r, 0.15));
        let near = r - dot(hull.slope, out * r - point.place.xyz) / max(dot(hull.slope, out), 2.5);
        let here = hull_at(out * near, petals);
        let gap = here.off - hull.off;
        let place = out * clamp(near - (gap - PI * round(gap / PI)) / max(dot(here.slope, out), 2.5), 0.02, 1.25);
        let now = shown(id.x * GRAINS + grain, Point(vec4f(place, point.place.w), point.motion), here, view);
        let light = now.light * share;
        if light < 0.0002 {
            continue;
        }
        let stray = 0.001 + 0.04 * pow(own.w, 18.0);
        let seen = in_view(view, now.at + off * stray);
        if seen.z < 0.1 {
            continue;
        }
        let angle = own.y * TAU;
        let lens = vec2f(cos(angle), sin(angle)) * sqrt(own.z) * blur(seen.z);
        scatter(seen.xy + lens, light, now.tint, more);
    }
}

@vertex
fn vs_point(@builtin(vertex_index) corner: u32, @builtin(instance_index) instance: u32) -> PointOut {
    let index = instance * STAR;
    let view = camera();
    let point = points[index];
    let now = shown(index * GRAINS, point, hull_at(point.place.xyz, petals_of(index)), view);
    let seen = in_view(view, now.at);
    // Große Lichtpunkte gibt es nur bei Anschlägen.
    let rank = pow(random(vec2u(index, 5u)).x, 7.0);
    let light = now.light * (0.02 + 1.2 * rank) + 0.7 * now.spike * now.spike * rank + 0.35 * glitter(index, now.crest);
    if light < 0.02 || seen.z < 0.1 {
        return no_spark();
    }
    let base = 0.0011 * AWAY / seen.z;
    return spark(corner, seen.xy, seen.xy, base * (1.0 + 0.8 * rank), base, blur(seen.z), hot(band_palette(now.tint), 1.6 * light) * p.light);
}
