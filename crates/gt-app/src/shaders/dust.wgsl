// Staub streuen. Jedes Korn wird in das Pixel gezählt, in dem es liegt, das ist bei über einer Million viel schneller als Zeichnen.
// Steht vor den Dateien aller Modi aus Staub. Das Bild macht dust_show.wgsl.

// Je Pixel eine Zahl: oben Licht, unten Licht mal Farbton, je 16 Bit. Eine statt zwei Zahlen halbiert die Speicherzugriffe, und die
// kosten hier die meiste Zeit. Die Größe steht in `g.grid` und nicht hier: Läse sie jedes Korn aus dem Speicher, in den alle anderen
// gerade zählen, dauerte das Streuen über DX12 dreimal so lange.
@group(2) @binding(0) var<storage, read_write> dust: array<atomic<u32>>;

// So viele Teile hat eine Einheit Licht im Zähler. Bei 512 Einheiten liefe er über.
const UNIT = 128.0;

// Licht je Korn, damit das Bild bei jeder Auflösung gleich hell ist.
fn dust_share() -> f32 {
    return g.grid.y * g.grid.y / 2.07e6;
}

fn dust_add(cell: vec2i, size: vec2i, light: f32, tint: f32, chance: f32) {
    if any(cell < vec2i(0)) || any(cell >= size) {
        return;
    }
    // Zufällig gerundet, sonst gingen schwache Körner verloren.
    let amount = min(floor(light * UNIT + chance), 8191.0);
    if amount < 1.0 {
        return;
    }
    // Eigener Zufall für den Farbton: Mit demselben rückten alle schwachen Körner zur Farbe der Höhen.
    let hue = min(floor(amount * tint + fract(chance * 911.0)), amount);
    atomicAdd(&dust[u32(cell.y * size.x + cell.x)], (u32(amount) << 16u) + u32(hue));
}

// Ein Korn. `at` in Bildhöhen von der Mitte, y nach oben. Es fällt in ein einziges Pixel. Liegt es zwischen mehreren, entscheidet sein
// eigener, fester Zufall, im Mittel ergibt das dasselbe weiche Bild wie auf vier verteilt. Dafür kostet es nur einen Speicherzugriff statt
// vier, in derselben Zeit sind also dreimal so viele Körner möglich.
fn scatter(at: vec2f, light: f32, tint: f32, chance: vec4f) {
    let spot = 0.5 * g.grid + at * vec2f(g.grid.y, -g.grid.y) - 0.5 + fract(chance.xy * 173.0);
    if !(all(spot > vec2f(-1.0)) && all(spot < g.grid + 1.0)) {
        return;
    }
    dust_add(vec2i(floor(spot)), vec2i(g.grid), light, tint, chance.z);
}

// Ein Korn mit eigener Farbe statt eines Farbtons. Dafür hat jedes Pixel zwei Zahlen, siehe `Dust::colored`.
fn scatter_color(at: vec2f, color: vec3f, chance: vec4f) {
    let spot = 0.5 * g.grid + at * vec2f(g.grid.y, -g.grid.y) - 0.5 + fract(chance.xy * 173.0);
    if !(all(spot >= vec2f(0.0)) && all(spot < g.grid)) {
        return;
    }
    let amount = vec3u(min(color * UNIT + chance.z, vec3f(8191.0)));
    let first = 2u * (u32(spot.y) * u32(g.grid.x) + u32(spot.x));
    atomicAdd(&dust[first], (amount.r << 16u) + amount.g);
    atomicAdd(&dust[first + 1u], amount.b);
}

// Stelle eines von `count` Punkten, 0 bis 1, geordnet nach seiner Nummer. `own` ist sein Zufall. Punkte mit ähnlicher Nummer rechnet die
// Grafikkarte zugleich. Liegen sie auch im Bild beieinander, passt ihr Teil des Zählers in den schnellen Zwischenspeicher, und das Streuen
// dauert nur halb so lange.
fn in_order(index: u32, own: f32, count: f32) -> f32 {
    return min((f32(index) + own) / count, 1.0);
}

// Gleichmäßig verteilte Stellen von 0 bis 1 für beliebig viele Nummern (R2-Folge nach Martin Roberts). Reiner Zufall macht Klumpen und
// Löcher, das sieht wie Sand aus.
fn evenly(i: u32) -> vec2f {
    return vec2f(f32(i * 3242174889u), f32(i * 2447445413u)) / 4294967296.0;
}

// Große Lichtpunkte über dem Staub: scharf mit Schweif, unscharf als runde Scheibe wie durch ein Objektiv.
struct PointOut {
    @builtin(position) pos: vec4f,
    @location(0) at: vec2f,                         // längs und quer, eine Einheit ist die halbe Breite
    @location(1) @interpolate(flat) reach: f32,     // halbe Länge der Spur in derselben Einheit
    @location(2) @interpolate(flat) color: vec3f,
    @location(3) @interpolate(flat) disc: f32,      // 0 = scharfer Punkt, 1 = unscharfe Scheibe
}

fn no_spark() -> PointOut {
    return PointOut(vec4f(0.0, 0.0, 2.0, 1.0), vec2f(0.0), 0.0, vec3f(0.0), 0.0);
}

// Von `tail` nach `head` in Bildhöhen, `size` ist der Halbmesser, `soft_` die Unschärfe. Die Lichtmenge gilt für `base`,
// ein größerer Punkt wird entsprechend dunkler.
fn spark(corner: u32, head: vec2f, tail: vec2f, size: f32, base: f32, soft_: f32, color: vec3f) -> PointOut {
    let sharp = max(size, 0.55 / g.size.y);
    let width = sqrt(sharp * sharp + soft_ * soft_);
    let disc = clamp(soft_ / sharp - 0.6, 0.0, 1.0);
    let run = head - tail;
    let long = min(length(run), 0.03);
    let along = select(vec2f(1.0, 0.0), run / max(length(run), 1e-6), long > 1e-5);
    // Unscharfe sind runde Scheiben ohne Schweif.
    let reach = 0.5 * long / width * (1.0 - disc);
    // Gleiche Lichtmenge, egal wie breit gezeichnet wird. Unscharfe dürfen etwas heller sein, sonst verschwinden sie.
    let thin = pow(base / width, mix(2.0, 1.45, disc)) / (1.0 + 0.10 * reach);

    let side = vec2f(-along.y, along.x);
    let edge = mix(2.6, 1.15, disc);
    let at = (vec2f(f32((0x32u >> corner) & 1u), f32((0x2Cu >> corner) & 1u)) * 2.0 - 1.0) * vec2f(reach + edge, edge);
    let place = mix(0.5 * (head + tail), head, disc) + (along * at.x + side * at.y) * width;
    let pos = vec4f(place.x * 2.0 * g.size.y / g.size.x, place.y * 2.0, 0.0, 1.0);
    return PointOut(pos, at, reach, color * thin, disc);
}

@fragment
fn fs_point(in: PointOut) -> @location(0) vec4f {
    let away = vec2f(max(abs(in.at.x) - in.reach, 0.0), in.at.y);
    let far = dot(away, away);
    // Scharf: weicher Punkt mit hellem Kern. Unscharf: Scheibe mit etwas hellerem Rand, wie durch ein Objektiv.
    let point = exp(-1.6 * far);
    let plate = smoothstep(1.15, 0.75, far) * (0.55 + 0.45 * far);
    // Vorn hell, nach hinten auslaufend.
    let fade = mix(1.0, 0.10, clamp(0.5 - 0.5 * in.at.x / max(in.reach, 0.01), 0.0, 1.0) * min(in.reach, 1.0));
    return vec4f(in.color * mix(point, plate, in.disc) * fade, 1.0);
}
