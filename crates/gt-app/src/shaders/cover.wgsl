// Cover aus Licht. Das Albumcover ist ein Tuch aus Lichtstaub: Der Abstand von der Mitte ist die Tonhöhe, links und rechts ist es wie im
// Stereobild. Wo es laut ist, wölbt sich das Tuch weich nach vorn, und jeder Ton leuchtet als feiner Ring. Jede Bassdrum läuft als Welle nach
// außen. Das Bild steht in x und y, z zeigt vom Betrachter weg. Eine Bildhöhe ist 1.
struct Point {
    place: vec4f,   // Ort, dann wie weit es ihn zur Seite gerissen hat
    motion: vec4f,  // Geschwindigkeit, dann 1 plus die Wölbung an seinem Platz (0 = noch nicht gesetzt)
}

@group(2) @binding(0) var<storage, read_write> moving: array<Point>;
@group(2) @binding(1) var<storage, read> points: array<Point>;

// So viele Körner liegen im Feld zwischen vier Punkten.
const GRAINS = 20u;
// Nur jeder so vielte Punkt glitzert, wie in cover_light.rs.
const STAR = 24u;
const AWAY = 1.7;
const ZOOM = 1.85;
// Halbe Seite des Covers.
const HALF = 0.36;

fn camera() -> View {
    // Der Blick wandert langsam hin und her.
    let turn = radians(p.turn) + 0.30 * sin(g.time * 0.21);
    let tilt = radians(p.tilt) + 0.10 * sin(g.time * 0.16);
    return orbit(vec3f(0.0), -turn, -tilt, AWAY, ZOOM * p.near);
}

fn per_side() -> u32 {
    return u32(round(p.side));
}

// So viele Punkte treiben lose um das Bild, wie in cover_light.rs. Sie stehen hinter denen des Tuchs.
fn loose() -> u32 {
    return u32(round(p.dust * 4000.0));
}

// Stelle eines Punkts im Cover, von (-1, 1) links oben bis (1, -1) rechts unten.
fn spot_of(index: u32) -> vec2f {
    let side = per_side();
    if index < side * side {
        return vec2f(f32(index % side), f32(index / side)) / f32(side - 1u) * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0);
    }
    // Der lose Staub kommt vom Rand, so verdeckt er das Motiv nicht.
    let q = 2.0 * random(vec2u(index - side * side, 6u)).xy - 1.0;
    return q * pow(max(max(abs(q.x), abs(q.y)), 0.01), -0.8);
}

fn cover_at(q: vec2f, level: f32) -> vec4f {
    return textureSampleLevel(cover_tex, soft, vec2f(0.5 + 0.5 * q.x, 0.5 - 0.5 * q.y), level);
}

// Helligkeit, wie das Auge sie sieht.
fn luminance(color: vec3f) -> f32 {
    return sqrt(dot(color, vec3f(0.2126, 0.7152, 0.0722)));
}

// Platz im Raum. Ohne Cover (`have` ist 0) wird aus dem Quadrat eine Scheibe, die sich dreht.
fn flat_at(q: vec2f, have: f32) -> vec2f {
    let spin = -g.mood.z * 0.5;
    let disc = mat2x2f(cos(spin), sin(spin), -sin(spin), cos(spin)) * normalize(q + 1e-5) * max(abs(q.x), abs(q.y)) * 0.41;
    return mix(disc, q * HALF, smoothstep(0.0, 1.0, have));
}

// Tonhöhe an einer Stelle, 0 in der Mitte, 1 in den Ecken.
fn tone_at(at: vec2f) -> f32 {
    return clamp(length(at) / 0.50, 0.0, 1.0);
}

// Wie laut der Ton ist, der `off` neben dieser Stelle liegt.
fn loud_at(at: vec2f, off: f32) -> f32 {
    let level = heard(min(abs(tone_at(at) + off), 1.0), at.x / max(length(at), 0.04));
    return level * level * g.hits.w;
}

// Farbe mal Licht an einer Stelle. `clear` ist, wie weit ihr Ton aus seiner Umgebung ragt.
fn color_at(q: vec2f, cover: vec4f, at: vec2f, loud: f32, clear: f32) -> vec3f {
    // Mit anderer Palette zeigt sie die Helligkeit des Covers.
    let bright = luminance(cover.rgb);
    let picture = select(palette(0.12 + 0.75 * bright) * (0.3 + bright), cover.rgb + 0.006, cover_colors());
    // Schallplatte: Rillen, zwei Glanzstreifen und ein Etikett in der Mitte.
    let ring = max(abs(q.x), abs(q.y));
    let grooves = 0.55 + 0.45 * sin(ring * 230.0);
    let sheen = pow(abs(cos(atan2(at.y, at.x) - 0.7)), 14.0);
    let label = smoothstep(0.33, 0.32, ring) * smoothstep(0.035, 0.045, ring);
    let vinyl = palette(0.35 + 0.5 * sqrt(loud)) * (0.05 + 0.25 * grooves * sheen + 0.9 * loud);
    let record = mix(vinyl, palette(0.72) * (0.35 + 0.4 * loud), label) * step(0.035, ring);
    // Ein Anschlag leuchtet dort auf, wo seine Töne liegen: die Bassdrum in der Mitte, Becken am Rand.
    let tone = tone_at(at);
    let far = vec2f(tone / 0.22, (tone - 0.5) / 0.15);
    let near = vec3f(exp(-far * far), smoothstep(0.60, 0.85, tone));
    let strike = dot(struck(), near) * g.hits.w + 0.5 * ripple(length(at) / HALF).z;
    let light = mix(0.30, 0.38 * mix(0.5, 1.0, openness()), g.hits.w) + 0.35 * loud + 7.5 * clear + 0.9 * strike * p.wave;
    return mix(record, picture, cover.a) * light;
}

@compute @workgroup_size(256)
fn cs_step(@builtin(global_invocation_id) id: vec3u) {
    let index = id.x;
    let sheet = per_side() * per_side();
    if index >= min(sheet + loose(), arrayLength(&moving)) {
        return;
    }
    var point = moving[index];
    let dt = min(g.dt, 0.033);
    let own = random(vec2u(index, 5u));

    let q = spot_of(index);
    let cover = cover_at(q, 4.0);
    let place = flat_at(q, cover.a);
    // Die Form folgt dem Klang einer knappen Oktave auf beiden Seiten. Folgte sie jedem einzelnen Ton, zerrisse sie Schrift und Gesichter.
    var swell = 0.0;
    for (var i = -12; i <= 12; i++) {
        swell += (13.0 - abs(f32(i))) / 169.0 * loud_at(place, f32(i) * 0.0075);
    }
    // Helle Flächen treten etwas hervor.
    let relief = cover.a * (luminance(cover.rgb) - 0.4) * (0.03 + 0.05 * g.bands.x * g.hits.w);
    let wave = ripple(length(place) / HALF).z * p.wave;
    var home = vec3f(place, -p.depth * (0.26 * swell + relief) - 0.13 * wave);
    let outward = place / max(length(place), 0.001);
    if index >= sheet {
        let far = own.z * own.z * (0.12 + 0.28 * g.mood.x) * p.dust;
        home += vec3f(outward * far + swirl(place * 0.5 + own.xy * 0.4, g.mood.z * 0.15) * 0.05, (0.3 - own.x) * far * 2.0);
    }

    // Neues Cover: Alles fliegt auseinander, dann findet ein Punkt nach dem anderen zurück.
    let since = 1.0 - g.mood.w;
    let wait = 0.12 + 0.50 * own.y + 0.18 * tone_at(place);
    let back = select(smoothstep(wait, wait + 0.2, since), 1.0, g.mood.w == 0.0);

    if point.motion.w == 0.0 {
        point = Point(vec4f(home, 0.0), vec4f(0.0));
    }
    var at = point.place.xyz;
    var push = (home - at) * mix(0.6, 130.0, back * back) - point.motion.xyz * mix(1.3, 17.0, back);
    if back < 1.0 {
        let flow = vec3f(swirl(at.xy * 0.8, g.time * 0.35), noise3(at * 5.0 + g.time) * 2.0 - 1.0);
        push += (1.0 - back) * flow * 0.9;
        // Der Anstoß dauert eine Zehntelsekunde.
        push += f32(since < 0.034) * (vec3f(outward, 0.0) * (1.0 + 4.5 * own.x) + (own.zwx - 0.5) * 6.0);
    }
    // Ein Einsatz sprengt das Bild kurz auf.
    push += g.mood.y * g.mood.y * own.x * own.x * (vec3f(outward * 26.0, 0.0) + vec3f(own.yz - 0.5, -own.w) * 34.0);

    let motion = point.motion.xyz + push * dt;
    at += motion * dt;
    moving[index] = Point(vec4f(at, distance(at.xy, home.xy)), vec4f(motion, 1.0 + swell));
}

@compute @workgroup_size(256)
fn cs_dust(@builtin(global_invocation_id) id: vec3u) {
    let index = id.x;
    let side = per_side();
    let sheet = side * side;
    let free = index >= sheet;
    if index >= sheet + loose() || !free && (index % side == side - 1u || index >= sheet - side) {
        return;
    }
    let view = camera();
    // Das Feld zwischen vier Punkten. Um einen losen Punkt liegt nur eine kleine Wolke.
    let next = select(vec3u(index + 1u, index + side, index + side + 1u), vec3u(index), free);
    let corners = array(points[index], points[next.x], points[next.y], points[next.z]);
    let first = spot_of(index);
    let last = spot_of(next.z);
    let own = random(vec2u(index, 11u));
    // Gleich hell bei jeder Auflösung und Anzahl.
    let across = 2.0 * HALF * ZOOM / AWAY * p.near * g.grid.y / f32(side);
    let share = select(0.95, 0.5, free) * across * across / f32(GRAINS);
    for (var grain = 0u; grain < GRAINS; grain++) {
        let f = fract(own.xy + evenly(grain));
        let place = mix(mix(corners[0].place, corners[1].place, f.x), mix(corners[2].place, corners[3].place, f.x), f.y);
        let swell = mix(mix(corners[0].motion.w, corners[1].motion.w, f.x), mix(corners[2].motion.w, corners[3].motion.w, f.x), f.y) - 1.0;
        // Jedes Korn spürt selbst den Ton an seiner Stelle, so ist jeder Ring eine feine, scharfe Falte.
        let q = mix(first, last, f);
        let cover = cover_at(q, 0.0);
        let rest = flat_at(q, cover.a);
        let loud = loud_at(rest, 0.0);
        let clear = max(loud - swell, 0.0);
        let more = random(vec2u(index, 31u + grain));
        let scatter = 0.35 * max(place.w - 0.03, 0.0) + 0.09 * f32(free);
        let at = place.xyz - vec3f(0.0, 0.0, 0.08 * p.depth * clear) + (more.xyz + more.yzw - 1.0) * scatter;
        let seen = in_view(view, at);
        if seen.z < 0.1 {
            continue;
        }
        scatter_color(seen.xy, color_at(q, cover, rest, loud, clear) * share, more);
    }
}

@vertex
fn vs_point(@builtin(vertex_index) corner: u32, @builtin(instance_index) instance: u32) -> PointOut {
    let free = instance < loose() / 3u;
    let index = select((instance - loose() / 3u) * STAR, per_side() * per_side() + instance, free);
    let view = camera();
    let point = points[index];
    let seen = in_view(view, point.place.xyz);
    let own = random(vec2u(index, 8u));
    let q = spot_of(index);
    let cover = cover_at(q, 0.0);
    let rest = flat_at(q, cover.a);
    let loud = loud_at(rest, 0.0);
    let rank = pow(own.x, 6.0);
    // Wo gerade ein hoher Ton klingt, glitzert das Tuch.
    let light = select(6.0 * glitter(index, loud * smoothstep(0.45, 0.8, tone_at(rest))), 0.8 + 3.0 * rank, free);
    if light < 0.02 || seen.z < 0.1 {
        return no_spark();
    }
    let tail = in_view(view, point.place.xyz - 0.012 * point.motion.xyz);
    let base = 0.0010 * AWAY / seen.z;
    // Was dem Betrachter nahe kommt, wird unscharf.
    let blur = 0.004 * max(AWAY / seen.z - 1.3, 0.0);
    let color = color_at(q, cover, rest, loud, max(loud - point.motion.w + 1.0, 0.0)) * light * p.light;
    return spark(corner, seen.xy, tail.xy, base * (0.7 + 1.0 * rank), base, blur, color);
}
