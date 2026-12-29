// Modus 1: Spektrum-Ring. Längen in Bildhöhen, Mittelpunkt ist 0.
struct Waves {
    waves: array<vec4f, 8>,   // Alter in s, Stärke
}

struct Spark {
    position: vec2f,
    size: f32,
    light: f32,
}

@group(2) @binding(0) var<uniform> w: Waves;
@group(2) @binding(1) var<storage, read> sparks: array<Spark>;

// Bei ruhigen Stellen bleibt der Ring klein, bei vollen greift er weit aus. Wie `reach` in ring.rs.
fn reach() -> f32 {
    return p.reach * (0.65 + 0.45 * g.mood.x + 0.35 * g.mood.y);
}

fn value_noise(q: vec3f) -> f32 {
    let i = floor(q);
    let f = fract(q);
    let u = f * f * (3.0 - 2.0 * f);
    let a = i.xy + vec2f(i.z * 37.0, i.z * 17.0);
    let b = a + vec2f(37.0, 17.0);
    let low = mix(mix(hash(a), hash(a + vec2f(1.0, 0.0)), u.x), mix(hash(a + vec2f(0.0, 1.0)), hash(a + vec2f(1.0, 1.0)), u.x), u.y);
    let high = mix(mix(hash(b), hash(b + vec2f(1.0, 0.0)), u.x), mix(hash(b + vec2f(0.0, 1.0)), hash(b + vec2f(1.0, 1.0)), u.x), u.y);
    return mix(low, high, u.z);
}

fn flow(q: vec3f) -> f32 {
    return 0.55 * value_noise(q) + 0.30 * value_noise(q * 2.1 + 5.0) + 0.15 * value_noise(q * 4.3 + 11.0);
}

// Der Kern: eine leuchtende Hülle. Ihre Größe folgt dem Bass, ihre Form den einzelnen tiefen Tönen.
fn core(c: vec2f, r: f32, angle: f32) -> vec3f {
    // Hoch drei: Zwischen den Schlägen fällt der Kern deutlich zusammen, auch wenn der Pegel nur wenig sinkt.
    let bass = g.bands.x * g.bands.x * g.bands.x;
    var radius = p.radius * (0.36 + 0.30 * bass + 0.12 * g.hits.x);
    for (var k = 1u; k <= 5u; k++) {
        // Stufen 12, 24, …: 35 bis 87 Hz.
        let tone = spectrum[k * 12u];
        let phase = g.time * (0.15 + 0.07 * f32(k)) * select(-1.0, 1.0, (k & 1u) == 0u);
        radius += p.radius * 0.016 * (tone.x + tone.y) * cos(f32(k + 1u) * angle + phase * 4.0);
    }
    let edge = r - radius;
    let depth = clamp(1.0 - r / radius, 0.0, 1.0);
    let smoke = flow(vec3f(c * 9.0 / p.radius * 0.24, g.time * 0.25 + bass * 0.4));
    let shell = exp(-abs(edge) * mix(260.0, 120.0, bass)) * (0.25 + 1.0 * bass + 0.8 * g.hits.x);
    let inner = step(edge, 0.0) * (0.08 + 0.7 * bass) * smoke * smoke * (1.0 - 0.75 * depth);
    let halo = exp(-max(edge, 0.0) * 30.0) * 0.06 * (0.2 + bass + g.hits.x);
    return (palette(0.40 + 0.45 * bass) * shell + palette(0.30 + 0.55 * smoke * bass) * inner
        + palette(0.55) * halo) * p.core;
}

@fragment
fn fs_ring(in: Screen) -> @location(0) vec4f {
    let c = (in.pos.xy - 0.5 * g.size) / g.size.y;
    let r = length(c);
    let pixel = 1.0 / g.size.y;
    let presence = g.hits.w;
    let base = p.radius * (1.0 + 0.035 * g.bands.x);

    // Von unten (tief) nach oben (hoch), auf beiden Seiten gleich.
    let half_turn = atan2(abs(c.x), c.y) / PI;
    let lines = floor(p.lines);
    let index = min(floor(half_turn * lines), lines - 1.0);
    let center = (index + 0.5) / lines;

    // Lauteste Stufe innerhalb der Linie. An der Naht unten und oben laufen beide Kanäle zusammen.
    let bins = f32(BINS) / lines;
    var both = spectrum_at(index * bins + 0.5 * bins - 0.5);
    if bins > 1.5 {
        both = max(both, spectrum_at(index * bins));
        both = max(both, spectrum_at((index + 1.0) * bins - 1.0));
    }
    let seam = 0.5 * smoothstep(0.03, 0.0, min(center, 1.0 - center));
    let own = select(both.y, both.x, c.x < 0.0);
    let other = select(both.x, both.y, c.x < 0.0);
    let value = mix(own, other, seam);
    let shaped = value * value * (1.6 - 0.6 * value);

    // Abstand zur Linie als Kapsel mit runden Enden.
    let along = (half_turn - center) * PI * r;
    let width = max(0.30 * PI * base / lines, 0.55 * pixel);
    let top = base + reach() * shaped + width;
    let beyond = max(max(r - top, base - r), 0.0);
    let distance = length(vec2f(along, beyond)) - width;
    let cover = clamp(0.5 - distance / pixel, 0.0, 1.0);
    let height = clamp((r - base) / max(reach(), 1e-3), 0.0, 1.0);
    let tip = smoothstep(0.0, 1.0, (r - base) / max(top - base, pixel));
    var color = palette(0.30 + 0.25 * value + 0.36 * height * (0.5 + value))
        * cover * (0.35 + 0.65 * value) * (0.35 + 1.1 * tip * value + 0.3 * value);

    // Kurzes Spiegelbild nach innen, macht den Ring räumlich.
    let mirrored = (base - r) / max(0.38 * reach() * shaped, pixel);
    if mirrored > 0.0 && mirrored < 1.0 {
        let near = clamp(0.5 - (abs(along) - width) / pixel, 0.0, 1.0);
        color += palette(0.25 + 0.4 * value) * near * 0.22 * value * (1.0 - mirrored) * (1.0 - mirrored);
    }

    // Grundlinie: bleibt auch bei Stille als feiner Kreis stehen.
    color += palette(0.42) * (0.10 + 0.25 * value) * clamp(1.0 - abs(r - base) / (1.2 * pixel), 0.0, 1.0);

    // Wellen der Schläge laufen vom Ring nach außen und werden dabei breiter und schwächer.
    for (var i = 0u; i < 8u; i++) {
        let wave = w.waves[i];
        if wave.y <= 0.0 {
            continue;
        }
        let front = base + 0.62 * (1.0 - exp(-1.5 * wave.x));
        let thickness = 0.0015 + 0.012 * wave.x;
        let shape = exp(-pow((r - front) / thickness, 2.0));
        // Hinter der Front bleibt ein leichter Schleier.
        let trail = 0.10 * exp(-max(front - r, 0.0) * 14.0) * step(r, front) * smoothstep(base, base + 0.02, r);
        color += palette(0.62) * (shape + trail) * wave.y * p.waves * 0.55 * exp(-2.4 * wave.x);
    }

    color += core(c, r, atan2(c.x, c.y));
    // Sehr leiser Schein im Hintergrund, folgt dem Gesamtpegel.
    color += palette(0.22) * 0.10 * g.bands.w * exp(-2.6 * r);
    return vec4f(color * mix(0.25, 1.0, presence), 1.0);
}

struct SparkOut {
    @builtin(position) pos: vec4f,
    @location(0) at: vec2f,
    @location(1) light: f32,
}

@vertex
fn vs_spark(@builtin(vertex_index) corner: u32, @builtin(instance_index) index: u32) -> SparkOut {
    let spark = sparks[index];
    let at = vec2f(f32((0x32u >> corner) & 1u), f32((0x2Cu >> corner) & 1u)) * 2.0 - 1.0;
    // Mindestens zwei Pixel groß, sonst flimmern die Funken.
    let size = max(spark.size, 1.6 / g.size.y);
    let position = spark.position + at * size;
    let ndc = vec2f(position.x * g.size.y / g.size.x, -position.y) * 2.0;
    return SparkOut(vec4f(ndc, 0.0, 1.0), at, spark.light);
}

@fragment
fn fs_spark(in: SparkOut) -> @location(0) vec4f {
    let falloff = max(1.0 - dot(in.at, in.at), 0.0);
    return vec4f(palette(0.92) * falloff * falloff * in.light * 1.4, 1.0);
}
