// Partikelstrom, Bild. Siehe stream_step.wgsl. Ein einziger strömender Körper aus Lichtstaub, schräg von oben gesehen: Jeder
// Ton schickt seine Welle durch die ganze Scheibe, tiefe wölben sie weit, hohe kräuseln sie fein. Der Staub zieht sich entlang
// der Steigung zu fließenden Falten zusammen, der Umriss atmet mit dem Klang. Anschläge laufen als Wellen nach außen.
// Alles, was der Ton formt, entsteht hier in jedem Bild neu ohne Verzögerung.
struct Point {
    place: vec4f,
    motion: vec4f,
}

@group(2) @binding(1) var<storage, read> points: array<Point>;

// So viele Körner hat jeder Punkt.
const GRAINS = 14u;
// Nur jeder so vielte Punkt ist auch ein großer Lichtpunkt, wie in stream.rs.
const STAR = 22u;
// Wie in stream.rs.
const AWAY = 1.6;
const ZOOM = 1.75;
const RADIUS = 0.58;
const CALM = 0.62;

fn camera() -> View {
    return orbit(vec3f(0.0), radians(p.turn), radians(p.tilt), AWAY, ZOOM * p.near);
}

// Halbmesser der Unschärfe in Bildhöhen: Scharf ist die Mitte der Scheibe, sanft ohne harte Bokeh-Kreise.
fn blur(deep: f32) -> f32 {
    return 0.0032 * abs(AWAY / max(deep, 0.2) - 1.0);
}

struct Shown {
    at: vec3f,
    strand: vec3f,  // Richtung der feinen Faser entlang Strömung und Faltenkamm
    light: f32,
    tint: f32,
    spike: f32,     // wie stark der Anschlag hier ist
    depth: f32,     // Ausgleich der Perspektivdichte
    crest: f32,     // 1 auf den Kämmen der Falten
}

fn shown(index: u32, point: Point, view: View) -> Shown {
    let own = random(vec2u(index, 1u));
    let more = random(vec2u(index, 2u));
    let full = openness();
    let base = point.place.xz / RADIUS;
    let r2 = dot(base, base);
    let r = sqrt(r2);
    let side = clamp(base.x, -1.0, 1.0);

    let bright = g.character.x;
    let busy = g.character.y;
    let wide = g.character.z;
    // Dunkle Musik wölbt weit und ruhig, helle feiner. Sanfte Drehung und 3D-Wölbung biegen Wellen zu Seidenfalten.
    let scale = mix(0.86, 1.18, bright);
    let twist = mix(0.35, 0.72, busy) * log(sqrt(r2 + 0.20) + 0.35);
    let cs = cos(twist);
    let sn = sin(twist);
    let bent = vec2f(cs * base.x - sn * base.y, sn * base.x + cs * base.y);
    let silk = bent + 0.095 * vec2f(sin(2.0 * bent.y + 0.5), sin(2.0 * bent.x - 0.7));
    let warp_y = 0.30 * (bent.x * bent.x - bent.y * bent.y);
    let lead = led(p.voice);
    let field = sound_at(vec3f(silk.x, warp_y, silk.y) * scale, side, min(lead, 1.0));
    let grad_bent = vec2f(field.slope.x + 0.60 * bent.x * field.slope.y, field.slope.z - 0.60 * bent.y * field.slope.y);
    let grad = vec2f(cs * grad_bent.x + sn * grad_bent.y, -sn * grad_bent.x + cs * grad_bent.y);
    let steep = length(grad);
    let crest = smoothstep(-0.50, 0.76, field.high);
    // Auch die Anschlagwelle biegt sich sanft mit dem Klang, statt als starrer Kreis zu laufen.
    let far = r * (1.0 - 0.14 * field.high * field.loud);
    let beat = ripple(far) * p.wave;
    let wave = beat.x;
    let glow_here = beat.y;

    // Ein Teil liegt weich gestreut auf der Faltenhaut, der Rest schwebt als durchscheinende Seide darunter.
    let surface = select(0.32 + 0.68 * more.x, 0.80 + 0.20 * more.z, more.x > 0.45);
    // Zug zum Kamm plus wirbelnde Strömung um die Kuppen: weiche Seidenfalten statt harter Kanten oder Gitter.
    let pull_raw = grad / (2.7 + 1.20 * steep);
    let curl_raw = vec2f(-pull_raw.y, pull_raw.x);
    let fold = (0.44 * pull_raw + 0.56 * curl_raw) * (0.088 + 0.032 * field.loud) * (0.30 + 0.70 * field.loud) * mix(0.42, 1.0, surface) * g.hits.w;

    // Der Umriss atmet organisch mit dem Klang und streckt sich bei breiter Musik über die Bildbreite.
    let aspect = vec2f(mix(1.10, 1.26, wide), mix(0.95, 0.85, wide));
    let breath = 1.0 + 0.15 * field.high * (0.30 + 0.70 * field.loud) * g.hits.w
                     + 0.08 * field.loud * g.hits.w
                     + 0.030 * wave;
    let size = RADIUS * mix(CALM, 1.0, full) * (1.0 + 0.050 * p.wave * g.body.x);
    let pos_xz = (base * breath + fold) * aspect * size;

    let high = p.lift * g.hits.w * (0.025 * field.loud + 0.125 * field.high * (0.25 + 0.75 * field.loud) + 0.040 * wave * (0.35 + 0.65 * crest)) * surface;
    // Die Melodie hebt eine weiche Kuppe aus der Scheibe: je höher gesungen, desto weiter nach oben. Mit den Falten biegt auch sie sich.
    let dome_at = silk + 0.10 * field.high - vec2f(0.45 * g.lead.w, 0.10);
    let dome = exp(-3.2 * dot(dome_at, dome_at));
    let raised = p.lift * lead * (0.105 + 0.125 * g.lead.x) * dome * (0.55 + 0.45 * surface);
    let haze = (more.y - 0.5) * (0.007 + 0.018 * abs(more.y - 0.5));
    let at = vec3f(pos_xz.x, high + raised + haze + 0.030 * wave * (0.4 + 0.6 * more.z), pos_xz.y);

    // Streiflicht auf den Wellenfalten macht die Tiefe lesbar; die Ferne gleicht die Perspektivdichte aus.
    let slant = -6.4 * dome_at * dome * lead * (0.105 + 0.125 * g.lead.x) / RADIUS;
    let tilt_n = grad * (0.28 * p.lift * (0.25 + 0.75 * field.loud)) + p.lift * (transpose(mat2x2f(cs, sn, -sn, cs)) * slant);
    let normal = normalize(vec3f(-tilt_n.x, 1.0, -tilt_n.y));
    let light_dir = normalize(view.up * 0.65 - view.right * 0.45 - view.front * 0.60);
    let shade = 0.46 + 0.76 * max(dot(normal, light_dir), 0.0);
    let deep = clamp(dot(at - view.eye, view.front), 0.75, 2.6);
    let depth = pow(AWAY / deep, 1.30);

    // Außen franst der Strom weich aus; Wellenkämme tragen das Licht weiter hinaus als Täler.
    let rim = smoothstep(1.08 + 0.16 * field.high * field.loud, 0.62 + 0.12 * field.high * field.loud, r);
    let age = clamp(min(point.place.w, point.motion.w - point.place.w) * 1.4, 0.0, 1.0);
    let there = smoothstep(0.0, 0.15, mix(0.38, 1.0, full) - own.w + field.loud + 0.40 * glow_here);
    let skin = 0.46 + 0.66 * surface * surface;
    let glow = 0.026 + 0.060 * full
             + skin * field.loud * (0.38 + 1.50 * crest * crest)
             + lead * dome * (0.10 + 0.75 * g.lead.z) * (0.45 + 0.55 * crest) * skin
             + (3.5 * field.hit + 0.30 * glow_here) * (0.35 + 0.65 * crest);
    let light = glow * shade * depth * rim * there * age * stage_light() * mix(0.35, 1.0, g.hits.w);

    let strand = point.motion.xyz * 0.28 + vec3f(curl_raw.x, 0.0, curl_raw.y) * (0.024 * field.loud);
    let spike = max(field.hit, 0.6 * glow_here) * crest * rim * age;
    return Shown(at, strand, light, field.tint, spike, depth, crest * rim * age);
}

@compute @workgroup_size(256)
fn cs_dust(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= min(u32(p.count * 1000.0), arrayLength(&points)) {
        return;
    }
    let view = camera();
    let point = points[id.x];
    let first = shown(id.x, point, view);
    if first.light < 0.0001 {
        return;
    }
    // Gleich hell bei jeder Auflösung und Anzahl.
    let share = dust_share() * 1100.0 / (f32(GRAINS) * max(p.count, 20.0));
    for (var grain = 0u; grain < GRAINS; grain++) {
        let own = random(vec2u(id.x, 11u + grain));
        let more = random(vec2u(id.x, 31u + grain));
        // Die Körner liegen in der Scheibe hintereinander entlang Strömung und Falte, und jedes spürt an seiner Stelle selbst jeden Ton. So
        // entstehen seidige Fasern, die sich mit den Falten biegen, und feine Wellen bleiben scharf.
        let along = (f32(grain) + own.x) / f32(GRAINS);
        let off = (more.xy + more.zw - 1.0) * 0.0014 - first.strand.xz * along;
        let now = shown(id.x, Point(point.place + vec4f(off.x, 0.0, off.y, 0.0), point.motion), view);
        let light = now.light * share;
        if light < 0.0002 {
            continue;
        }
        // Einzelne fliegen weit heraus.
        let stray = 0.0004 + 0.018 * pow(own.w, 18.0);
        let seen = in_view(view, now.at + (more.xyz + more.yzw - 1.0) * stray);
        if seen.z < 0.1 {
            continue;
        }
        // Unscharf heißt: Jedes Korn sitzt fest an einer anderen Stelle seines Kreises.
        let angle = own.y * TAU;
        let lens = vec2f(cos(angle), sin(angle)) * sqrt(own.z) * blur(seen.z);
        scatter(seen.xy + lens, light, now.tint, more);
    }
}

@vertex
fn vs_point(@builtin(vertex_index) corner: u32, @builtin(instance_index) instance: u32) -> PointOut {
    let index = instance * STAR;
    let view = camera();
    let now = shown(index, points[index], view);
    let seen = in_view(view, now.at);
    // Wenige sind groß, die meisten klein. Große Lichtpunkte glitzern nur in den Falten und bei Anschlägen.
    let rank = pow(random(vec2u(index, 5u)).x, 8.0);
    // Ohne doppelte Verstärkung am nahen Rand, sonst glitzert es vorn viel stärker als hinten.
    let even = now.light / max(now.depth, 1.0);
    let gleam = glitter(index, now.crest);
    let light = even * (0.008 + 0.95 * rank) + 0.55 * now.spike * now.spike * rank + 4.0 * gleam;
    if light < 0.025 || seen.z < 0.1 {
        return no_spark();
    }
    let base = 0.0010 * AWAY / seen.z;
    return spark(corner, seen.xy, seen.xy, base * (1.0 + 0.7 * rank + 1.6 * gleam), base, blur(seen.z), hot(band_palette(now.tint), 1.4 * light) * p.light);
}
