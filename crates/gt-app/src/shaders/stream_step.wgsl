// Partikelstrom, ruhige Grundbewegung in der Scheibe. Sie liegt in x und z, y zeigt nach oben. Eine Bildhöhe ist 1.
// Der Staub verteilt sich gleichmäßig über die ganze Fläche und fließt in feinen Strähnen um die Mitte. Alles, was der
// Klang an Falten, Höhe und Licht daraus formt, rechnet stream.wgsl in jedem Bild neu, damit es keine Verzögerung gibt.
struct Point {
    place: vec4f,   // Ort, Rest der Lebenszeit in s
    motion: vec4f,  // Geschwindigkeit, ganze Lebenszeit
}

@group(2) @binding(0) var<storage, read_write> points: array<Point>;

// Zieht die Punkte auf die Grate eines langsam wandernden Musters, so entstehen feine Strähnen.
fn gather(at: vec2f, time: f32) -> vec2f {
    let d = 0.02;
    // Zwei gegeneinander gedrehte Lagen, sonst zeichnen sich die Kästchen des Rauschens als Knicke ab.
    let q = vec3f(at + 90.0, time);
    let o = vec3f(mat2x2f(0.8, 0.6, -0.6, 0.8) * at * 1.26 + 20.0, time * 1.3);
    let e = vec3f(d, 0.0, 0.0);
    let here = noise3(q) + noise3(o) - 1.0;
    let x = noise3(q + e) + noise3(o + vec3f(0.8, 0.6, 0.0) * d * 1.26) - 1.0;
    let y = noise3(q + e.yxz) + noise3(o + vec3f(-0.6, 0.8, 0.0) * d * 1.26) - 1.0;
    // Weicher Betrag: Der Grat ist eine Rinne, in der die Punkte zur Ruhe kommen.
    let soft = here / sqrt(here * here + 0.002);
    return -soft * vec2f(x - here, y - here) / d;
}

// Grundhalbmesser der Scheibe, wie in stream.wgsl und stream.rs.
const RADIUS = 0.58;

@compute @workgroup_size(256)
fn cs_step(@builtin(global_invocation_id) id: vec3u) {
    let index = id.x;
    if index >= arrayLength(&points) {
        return;
    }
    var point = points[index];
    let dt = min(g.dt, 0.033);
    let own = random(vec2u(index, 1u));
    // Von innen nach außen geordnet. Die Wurzel verteilt sie gleichmäßig über die Fläche, ohne Loch in der Mitte.
    let home = RADIUS * sqrt(in_order(index, own.x, p.count * 1000.0));

    point.place.w -= dt;
    if point.place.w <= 0.0 {
        let start = random(vec2u(index, u32(g.time * 60.0) + 7u));
        let angle = start.x * TAU;
        let life = 4.0 + 7.0 * start.y;
        // Am Anfang sind alle gleich alt, sonst verschwänden sie später gemeinsam.
        let left = select(life, life * start.z, point.motion.w == 0.0);
        point.place = vec4f(cos(angle) * home, 0.0, sin(angle) * home, left);
        point.motion = vec4f(0.0, 0.0, 0.0, life);
    }

    let at = point.place.xz;
    let r = max(length(at), 0.004);
    let outward = at / r;
    let bright = g.character.x;
    let busy = g.character.y;
    let speed = (0.024 + 0.030 / (0.26 + r)) * (0.35 + 0.65 * g.mood.x) * mix(0.80, 1.25, busy);
    let around = vec2f(-outward.y, outward.x) * smoothstep(0.0, 0.14, r) * speed;
    // Sanfte Spirale ohne Wirbelauge oder Ringe: dunkle Musik weit und ruhig, helle feiner, dichter Rhythmus stärker verwirbelt.
    let wind = mix(0.45, 0.85, busy) * log(r + 0.42) - g.mood.z * 0.035;
    let arms = mat2x2f(cos(wind), sin(wind), -sin(wind), cos(wind));
    let ridges = gather(arms * at * mix(6.5, 11.5, bright), g.mood.z * 0.06) * 0.028;
    let eddy = swirl(at * mix(0.85, 1.35, bright), g.mood.z * 0.08) * 0.028 * mix(0.65, 1.50, busy);
    let flow = around + (eddy + transpose(arms) * ridges) * p.swirl;
    // Sanfte Rückführung hält die Fläche langfristig gleichmäßig, ohne die Punkte in Ringe zu zwingen.
    let back = outward * ((home - r) * 0.75 - max(r - RADIUS, 0.0) * 2.5);
    let push = (flow + back - point.motion.xz) * 2.8;
    let motion = point.motion.xz + push * dt;
    point.motion = vec4f(motion.x, 0.0, motion.y, point.motion.w);
    point.place = vec4f(at.x + motion.x * dt, 0.0, at.y + motion.y * dt, point.place.w);
    points[index] = point;
}
