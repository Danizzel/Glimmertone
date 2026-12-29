// Feuerwerk über einem See. Am Ufer stehen feste Batterien für die Tonlagen, der linke Kanal links, der rechte rechts.
// Bei jedem Anschlag knallt es im selben Moment über seiner Batterie, so hoch und groß wie er stark ist. Die Form jeder Blüte
// kommt stetig aus dem Klang beim Anschlag (Weide, Palme, Ring mit Kern, Blätterblüte, Päonie, Kreuzsterne, Knistern und alles
// dazwischen), die Farbe aus Harmonie und Note. Unten wogt ein zusammenhängender Funkenvorhang nach dem gesamten Klang,
// darüber schweben gehaltene Töne als Lichtkugeln.
// Kein Punkt merkt sich etwas: Sein Ort folgt in jedem Bild neu aus dem Schuss und dem Ton.
// Eine Bildhöhe ist 1, y zeigt nach oben, z vom Betrachter weg.
struct Shot {
    power: vec2f,   // Stärke links und rechts
    tone: f32,      // Lage der Batterie am Ufer
    age: f32,       // kleiner 0: kommt erst noch
    lean: f32,      // Neigung zur Seite, -1 bis 1
    life: f32,      // so lange ist er zu sehen, in s
    tint: f32,      // Grundfarbe in band_palette
    tint_span: f32, // Farbverlauf von der Mitte zu den Spitzen
    stars: f32,     // Sternzahl
    wide: f32,      // Ausdehnung
    drag: f32,      // Luftwiderstand
    fall: f32,      // Schwerkraft
    tail: f32,      // Schweiflänge in s
    ring: f32,      // 0 Kugel bis 1 schräger Saturnring
    petal: f32,     // 0 rund bis 1 blättrige Blüte
    lobes: f32,     // Blattzahl, stetig von 3 bis 8
    core: f32,      // kontrastierender innerer Kern, 0 bis 1
    split: f32,     // zweites Aufbrechen (Kreuzsterne), 0 bis 1
    crackle: f32,   // Knistern und Glitzer, 0 bis 1
    spin: f32,      // Drehlage der Blüte
}

struct Scene {
    shots: array<Shot, 48>,
    glows: array<vec4f, 10>,    // Schein der hellsten Explosionen: x, y, Licht, Farbton
}

@group(2) @binding(1) var<storage, read> scene: Scene;
// Dasselbe für den See, der keinen Staub zählt.
@group(2) @binding(0) var<storage, read> lit: Scene;

const STAR = 16u;       // wie in firework.rs
const SLOTS = 56u;      // 48 davon für Schüsse, der Rest für den Funkenvorhang am Ufer
const FIRES = 48u;
const LAKE = -0.27;     // ebenso
const AWAY = 2.4;
const INNER = 0.045;
const SPAN = 0.74;
// Körner je Punkt am Himmel und im Spiegelbild. Im Wasser genügen wenige, die Wellen und der Staubschleier weichen es auf.
const GRAINS = vec2u(10u, 3u);
const JET_GRAINS = vec2u(6u, 2u);
// Nach dieser Zeit ist die Rakete oben und platzt. Kürzer als ein Bild bei 60 Hz, der Knall sitzt also auf dem Schlag.
const CLIMB = 0.012;
// So viel Vorsprung hat das Aufgehen, in s.
const HEAD = 0.07;

fn camera() -> View {
    return orbit(vec3f(0.0), radians(p.turn), radians(p.tilt), AWAY, AWAY * p.near);
}

struct Shown {
    at: vec3f,
    motion: vec3f,  // je Sekunde
    light: f32,
    tint: f32,
    trail: f32,     // Länge des Schweifs in s
    spread: f32,    // wie fein die Körner um den Strahl liegen (1 = fein, > 1 = knisternd)
}

const DARK = Shown(vec3f(0.0), vec3f(0.0), 0.0, 0.0, 0.0, 1.0);

// Jeder gehaltene Ton lässt eine Lichtkugel über dem See schweben, auf der Seite, auf der er klingt. Ihr Platz folgt aus der Note, so
// bildet jeder Akkord sein eigenes Sternbild, und Musik ohne Anschläge lässt den Himmel nicht leer. In vollen Teilen gehört er den
// Raketen.
fn lantern(own: vec4f, more: vec4f, rest: vec4f) -> Shown {
    let wave = g.waves[u32(own.w * f32(WAVES))];
    let side = select(-1.0, 1.0, own.x > 0.5);
    let strong = smoothstep(0.10, 0.80, wave.y) * clamp(1.0 + side * wave.z, 0.0, 1.0);
    if strong < 0.02 {
        return DARK;
    }
    let octave = wave.x * f32(BINS) / BINS_PER_OCTAVE;
    let turn = octave * TAU;
    let bob = 0.006 * sin(g.mood.z * 0.9 + turn);
    let spot = vec3f(side * (0.40 + 0.29 * cos(turn)), LAKE + 0.20 + 0.10 * sin(turn) + 0.030 * octave + 0.08 * strong + bob, 0.10 * sin(turn));
    let y = 2.0 * own.y - 1.0;
    let way = vec3f(sqrt(1.0 - y * y) * cos(own.z * TAU), y, sqrt(1.0 - y * y) * sin(own.z * TAU));
    // Eine Kugel aus feinem Staub, aus der langsam Funken rieseln.
    let size = (0.012 + 0.034 * strong) * p.size;
    let falling = rest.x < 0.30;
    let sink = fract(rest.y + g.time * 0.12);
    var at = spot + way * size * pow(rest.z, 0.4);
    if falling {
        at = spot + way * size * vec3f(0.7, 0.3, 0.7) - vec3f(0.0, 0.16 * strong * sink, 0.0);
    }
    let fade = select(1.0, 1.4 * (1.0 - sink) * smoothstep(0.0, 0.1, sink), falling);
    let tint = clamp(mix(0.5, g.tint.x, 0.8) + 0.32 * cos(turn + 2.1), 0.0, 1.0);
    let light = 2.6 * strong * (0.35 + 0.65 * strong + wave.w) * fade * mix(1.0, 0.12, fullness()) * mix(1.95, 1.12, smoothstep(0.0, 0.85, tint));
    return Shown(at, vec3f(0.0), light * stage_light() * g.hits.w, tint, 0.0, 1.0);
}

// Zusammenhängender, leicht wogender Funkenvorhang am Ufer. Höhe und Farbe kommen an jeder Stelle aus dem Gesamtklang (`sound_at`).
fn fountain(index: u32) -> Shown {
    if g.hits.w < 0.01 || p.jets < 0.01 {
        return DARK;
    }
    let own = random(vec2u(index, 2u));
    let more = random(vec2u(index, 3u));
    if more.w < 0.30 {
        return lantern(own, more, random(vec2u(index, 4u)));
    }
    let side = 2.0 * own.x - 1.0;
    let edge = smoothstep(1.0, 0.58, abs(side));
    // Sanfter Bogen im Klangfeld (Halbmesser ~1), so zeichnen sich Wellen und Farbflüsse klar über das ganze Ufer ab.
    let sway = 0.16 * sin(g.mood.z * 0.42 + side * 2.2);
    let arc = side * 1.35;
    let field = sound_at(vec3f(sin(arc), sway, 0.85 * cos(arc)), side, 0.0);
    let crest = smoothstep(-0.55, 0.72, field.high);
    let wave = ripple(abs(side)).x;
    let loud = pow(clamp(field.loud, 0.0, 1.0), 1.15);
    let body = loud * (0.16 + 0.92 * crest) + 1.3 * field.hit * (0.35 + 0.65 * crest) + 0.25 * wave;
    if body < 0.03 {
        return DARK;
    }
    // Zarter, geschwungener Funkenschleier am Ufer: hoch genug für klare Wellen, flach genug, um den Himmel frei zu lassen.
    let full = fullness();
    let speed = 0.66 + 0.34 * own.z;
    let palette_lift = mix(1.95, 1.12, smoothstep(0.0, 0.85, field.tint));
    let high = p.jets * mix(0.45, 1.0, full) * (0.014 + 0.175 * body) * speed * speed * edge;
    let way = fract(more.x + g.time * 0.68 / speed);
    let drift_x = (more.y - 0.5) * 0.016 * way + 0.010 * clamp(field.slope.x, -3.0, 3.0) * way * way;
    let drift_z = (more.z + more.w - 1.0) * (0.010 + 0.020 * field.loud) * way;
    let at = vec3f(side * 0.78 + drift_x, LAKE + high * 4.0 * way * (1.0 - way), drift_z);
    let motion = vec3f(drift_x * 0.5, 2.6 * high * (1.0 - 2.0 * way), drift_z * 0.5);
    // Feiner Lichtsaum am Wasser, zart schimmernder Kamm oben, seidiges Verlöschen im Fallen.
    let spark_ = 0.68 + 1.30 * pow(0.5 + 0.5 * sin(g.time * (4.5 + 4.0 * own.w) + own.w * 90.0), 5.0);
    let foot_glow = exp(-5.5 * way);
    let crest_glow = exp(-11.0 * (way - 0.48) * (way - 0.48));
    let light = (0.02 + 1.32 * body * (0.38 + 0.62 * crest) + 2.3 * field.hit)
        * mix(0.20, 1.0, full)
        * palette_lift
        * (0.46 * foot_glow + (0.38 + 0.56 * crest_glow) * (1.0 - way))
        * spark_
        * edge;
    return Shown(at, motion, light * stage_light() * g.hits.w * smoothstep(0.03, 0.12, body), field.tint, 0.075, 1.55);
}

// Weg eines Sterns in Teilen der Größe: Er wird gebremst und fällt langsam. Dazu seine Geschwindigkeit.
fn flight(way: vec3f, size: f32, drag: f32, fall: f32, t: f32) -> array<vec3f, 2> {
    let slowed = exp(-drag * t);
    let at = way * size * (1.0 - slowed) - vec3f(0.0, fall / drag * (t - (1.0 - slowed) / drag), 0.0);
    let motion = way * size * drag * slowed - vec3f(0.0, fall / drag * (1.0 - slowed), 0.0);
    return array(at, motion);
}

fn rocket(index: u32, slot: u32) -> Shown {
    let shot = scene.shots[slot];
    let right = (index / SLOTS) % 2u;
    let full = fullness();
    let power = shot.power[right] * mix(0.50, 1.0, full);
    let since = shot.age - CLIMB;
    // Erloschene Schüsse früh verlassen, bevor Zufall und Trigonometrie gerechnet werden.
    if power < 0.04 || shot.age < 0.0 || since > shot.life {
        return DARK;
    }
    let own = random(vec2u(index, 2u));
    let more = random(vec2u(index, 3u));
    let side = f32(right) * 2.0 - 1.0;
    let foot = vec3f(side * (INNER + SPAN * shot.tone), LAKE, 0.0);
    let top = foot + vec3f(side * shot.lean * 0.10, 0.16 + 0.44 * power, 0.0);
    let rising = smoothstep(0.0, CLIMB, shot.age);

    if own.w < 0.10 {
        // Der Lichtschweif vom Ufer bis zum Knall zeigt, welche Batterie geschossen hat.
        let up = more.x * rising;
        let thin = (more.yz + more.zw - 1.0) * 0.004;
        let light = 1.6 * power * exp(-shot.age * 5.0) * (0.25 + 0.75 * up) * stage_light();
        return Shown(mix(foot, top, up) + vec3f(thin.x, 0.0, thin.y), vec3f(0.0, 1.0, 0.0), light, shot.tint, 0.01, 1.0);
    }
    if own.w < 0.22 {
        // Funkengarbe an der Batterie.
        let lean = (more.xy + more.yz - 1.0) * vec2f(0.34, 0.5);
        let speed = (0.5 + 1.1 * more.w) * (0.5 + 0.7 * power);
        let path = flight(vec3f(lean.x, 1.0, lean.y), speed * 0.36, 2.8, 0.9, shot.age);
        let light = 1.1 * power * smoothstep(0.0, 0.01, shot.age) * exp(-shot.age * 3.2) * stage_light();
        let at = foot + path[0];
        return Shown(at, path[1], light * step(LAKE, at.y), shot.tint, min(0.05, shot.age), 1.0);
    }
    if since < 0.0 {
        return DARK;
    }

    let count = max(u32(round(shot.stars)), 8u);
    let star = u32(own.x * f32(count));
    let quirk = random(vec2u(star, 40u + right));

    // Die Sterne sitzen gleichmäßig auf einer Kugel.
    let y0 = 1.0 - 2.0 * (f32(star) + 0.5) / f32(count);
    let turn0 = f32(star) * 2.399963 + shot.spin + shot.lean;
    let r0 = sqrt(max(1.0 - y0 * y0, 0.0));
    var way = vec3f(r0 * cos(turn0), y0, r0 * sin(turn0));
    var shape_shade = 1.0;

    // Ein Drittel der Sterne bildet bei Bedarf den inneren Kern (Päonie, Saturnring, Blütenherz).
    let core_pull = select(0.0, shot.core, star % 3u == 0u);
    if core_pull < 0.5 {
        if shot.ring > 0.01 {
            // Jeder Stern behält seinen eigenen Winkel `turn0`, während die Kugel sich stetig zum schrägen Saturnring abflacht.
            let flat_y = y0 * mix(1.0, 0.025, shot.ring);
            let flat_r = sqrt(max(1.0 - flat_y * flat_y, 0.0)) * mix(1.0, 1.24, shot.ring);
            let local = vec3f(flat_r * cos(turn0), flat_y, flat_r * sin(turn0));
            let tilt_x = (0.74 + 0.16 * sin(shot.spin)) * shot.ring;
            let tilt_z = side * (0.26 + 0.14 * cos(shot.spin)) * shot.ring;
            let cx = cos(tilt_x);
            let sx = sin(tilt_x);
            let cz = cos(tilt_z);
            let sz = sin(tilt_z);
            let r1 = vec3f(local.x, local.y * cx - local.z * sx, local.y * sx + local.z * cx);
            way = vec3f(r1.x * cz - r1.y * sz, r1.x * sz + r1.y * cz, r1.z);
            shape_shade *= 1.0 + 0.30 * shot.ring;
        }
        if shot.petal > 0.01 {
            // Blättrige Blüte: Sterne öffnen sich über die Schale nach außen statt am Pol zu klumpen, mit klaren Tälern.
            let z_flat = way.z * mix(1.0, 0.30, shot.petal);
            let xy_len = max(length(way.xy), 1e-4);
            let xy_r = sqrt(max(1.0 - z_flat * z_flat, 0.0));
            let xy_dir = way.xy / xy_len;
            let ang = atan2(xy_dir.y, xy_dir.x) + shot.spin;
            let lo = floor(shot.lobes);
            let step_l = smoothstep(0.18, 0.82, shot.lobes - lo);
            let wave = mix(cos(lo * ang), cos((lo + 1.0) * ang), step_l);
            let pull = mix(sin(lo * ang) / max(lo, 1.0), sin((lo + 1.0) * ang) / (lo + 1.0), step_l);
            let d_ang = -0.58 * shot.petal * pull;
            let ca = cos(d_ang);
            let sa = sin(d_ang);
            let spun = vec2f(xy_dir.x * ca - xy_dir.y * sa, xy_dir.x * sa + xy_dir.y * ca);
            let profile = 1.0 + shot.petal * (0.44 * wave - 0.02);
            shape_shade *= mix(1.0, 0.28 + 0.96 * smoothstep(-0.35, 0.65, wave), shot.petal);
            way = vec3f(spun * xy_r * profile, z_flat * (0.75 + 0.25 * wave));
        }
    }
    // Kompakter Kern (0,37) lässt beim Ring und bei Blüten einen klaren dunklen Zwischenraum.
    let core_r = mix(0.46, 0.37, max(shot.ring, shot.petal));
    way *= mix(1.0, core_r, core_pull) * (0.93 + 0.11 * quirk.x);

    // Jeder Stern zieht einen Schweif: Weiter hinten im Schweif heißt, wo er vorher war.
    // Beim Ring bleibt der Schweif kurz am Rand, damit die Mitte klar hohl bleibt statt zugestrahlt zu werden.
    let behind = own.y;
    let span = since + HEAD;
    let ring_trim = select(1.0, mix(1.0, 0.32, shot.ring), core_pull < 0.5);
    let trail_span = min(shot.tail, span * ring_trim);
    let t = max(span - behind * trail_span, 0.0);
    let size = shot.wide * (0.50 + 0.62 * power) * p.size * mix(0.75, 1.0, full);
    var path = flight(way, size, shot.drag, shot.fall, t);
    var split_flash = 1.0;
    var split_shift = 0.0;
    let split_at = 0.24;
    if shot.split > 0.04 && core_pull < 0.5 && t > split_at {
        // Zweites Aufbrechen: jeder Stern teilt sich stetig in vier klare Kreuzarme mit leicht verschobener Farbe.
        let arm = f32(u32(own.z * 4.0)) * 0.25 * TAU + quirk.y * TAU;
        let reach = 0.42 * size * smoothstep(0.04, 0.80, shot.split);
        let sub_t = t - split_at;
        let cross_ = flight(vec3f(cos(arm), sin(arm), 0.40 * sin(arm + 1.0)), reach, 3.5, 0.06, sub_t);
        path[0] += cross_[0];
        path[1] += cross_[1];
        split_flash = 1.0 + 0.48 * shot.split * exp(-5.0 * sub_t);
        split_shift = 0.22 * shot.split * smoothstep(0.0, 0.18, sub_t);
    }

    // Wenige Sterne mit langem Schweif fransen nach außen wie Palmwedel aus.
    let palm = smoothstep(34.0, 15.0, shot.stars) * smoothstep(0.50, 0.95, shot.tail);
    if palm > 0.02 {
        path[0] += (more.xyz + more.yzw - 1.0) * 0.022 * palm * (1.0 - exp(-4.0 * t));
    }
    // Nur deutliches Knistern (Rauschanschläge) streut Funken quer, sonst bleiben die Strahlen gestochen scharf.
    let scatter_c = smoothstep(0.45, 1.0, shot.crackle);
    if scatter_c > 0.01 {
        path[0] += (more.xyz + more.yzw - 1.0) * 0.020 * scatter_c * smoothstep(0.0, 0.25, since);
    }

    let part = clamp(since / shot.life, 0.0, 1.0);
    // Farbe gleitet weich vom Kern und der Mitte zu den Spitzen; der Kern setzt sich klar ab.
    let tip = 1.0 - 0.65 * behind;
    let outer = 1.0 - core_pull;
    let across = 0.18 * way.y + 0.12 * way.x;
    let glide = mix(-0.70, 0.52, outer * (0.25 + 0.75 * tip)) + across;
    let core_dir = select(-1.0, 1.0, shot.tint < 0.5);
    let core_contrast = core_dir * 0.44 * core_pull * smoothstep(0.28, 0.05, abs(shot.tint_span));
    let tint = clamp(shot.tint + shot.tint_span * glide + core_contrast + split_shift * core_dir, 0.0, 1.0);

    // Aufgehen, glühen, verlöschen. Der Anfang ist weich, damit es nicht blitzt und das Zentrum nicht weiß ausbrennt.
    var light = smoothstep(0.0, 0.010, since) * (1.85 * exp(-3.2 * part) + 0.75 * exp(-since * 9.0)) * stage_light() * (1.0 - part * part);
    // Im Zentrum enger Blüten leicht zurücknehmen, damit einzelne Blätter und Kerne nicht verschmelzen.
    let center_calm = mix(1.0, smoothstep(0.0, 0.09, t), max(shot.petal, shot.ring) * outer);
    // Tiefere Stellen der Palette sind dunkler, ein sanfter Ausgleich hält jede Farbe klar sichtbar.
    let palette_lift = mix(2.35, 1.38, smoothstep(0.0, 0.85, tint));
    let shape_lift = mix(0.92, 1.20, smoothstep(18.0, 120.0, shot.stars)) * (1.0 + 0.18 * smoothstep(0.65, 1.35, shot.tail));
    light *= palette_lift * shape_lift * shape_shade * center_calm * split_flash * exp(-2.5 * own.y) * (0.30 + 0.85 * power);

    let willow_glint = smoothstep(0.65, 1.35, shot.tail) * part;
    if willow_glint > 0.02 {
        // Lange Schweife funkeln im Fallen (Weide und Glitzerregen).
        let glint = pow(0.5 + 0.5 * sin(g.time * (5.5 + 4.5 * more.x) + more.y * 60.0), 5.0);
        light *= mix(1.0, 0.78 + 1.25 * glint, willow_glint);
    }
    if scatter_c > 0.01 {
        let twinkle = pow(0.5 + 0.5 * sin(since * (12.0 + 8.0 * more.x) + more.y * 60.0), 4.0);
        light *= mix(1.0, 0.35 + 2.5 * twinkle, scatter_c * smoothstep(0.05, 0.30, part));
    }

    let at = top + path[0];
    return Shown(at, path[1], light * step(LAKE, at.y), tint, min(shot.tail * 0.032 + 0.010, t), 0.90 + 0.80 * scatter_c);
}

fn shown(index: u32) -> Shown {
    let slot = index % SLOTS;
    if slot >= FIRES {
        return fountain(index);
    }
    return rocket(index, slot);
}

// Spiegelbild im Wasser: umgeklappt und von Wellen verzogen, die der Bass aufwühlt.
fn mirrored(view: View, at: vec3f, chance: f32) -> vec3f {
    let seen = in_view(view, vec3f(at.x, 2.0 * LAKE - at.y, at.z));
    let shore = in_view(view, vec3f(at.x, LAKE, at.z)).y;
    let deep = max(shore - seen.y, 0.0);
    let wave = sin(seen.y * 190.0 + g.mood.z * 1.6 + 3.0 * sin(seen.x * 9.0)) + sin(seen.y * 83.0 - g.mood.z * 1.1 + seen.x * 14.0);
    let ripple = wave * (0.0015 + 0.022 * deep) * (0.4 + 1.2 * struck().x);
    return vec3f(seen.x + ripple, seen.y - (chance - 0.5) * 0.10 * deep, seen.z);
}

fn blur(deep: f32) -> f32 {
    return 0.010 * abs(AWAY / max(deep, 0.1) - 1.0);
}

@compute @workgroup_size(256)
fn cs_dust(@builtin(global_invocation_id) id: vec3u) {
    // Erst alle Punkte eines Schusses, dann die des nächsten, siehe `in_order`.
    let each = u32(p.count * 1000.0) / SLOTS;
    if id.x >= each * SLOTS {
        return;
    }
    let index = id.x % each * SLOTS + id.x / each;
    let now = shown(index);
    let light = now.light * dust_share() * (188.0 / max(p.count, 20.0));
    // Was fast erloschen ist, sieht man nicht mehr, es kostet nur Zeit.
    if light < 0.0022 {
        return;
    }
    let view = camera();
    let grains = select(GRAINS, JET_GRAINS, index % SLOTS >= FIRES);
    let shares = light * vec2f(8.0, 2.25) / vec2f(grains);
    for (var grain = 0u; grain < grains.x + grains.y; grain++) {
        let own = random(vec2u(index, 11u + grain));
        let more = random(vec2u(index, 31u + grain));
        let stray = (0.0009 + 0.008 * pow(own.w, 20.0)) * now.spread;
        let at = now.at - now.motion * now.trail * own.x + (more.xyz + more.yzw - 1.0) * stray;
        if at.y < LAKE {
            continue;
        }
        let glass = grain >= grains.x;
        var seen: vec3f;
        // Echtes `if` statt `select`: vermeidet die teure Wasser-Spiegelung bei allen Himmelskörnern.
        if glass {
            seen = mirrored(view, at, more.w);
        } else {
            seen = in_view(view, at);
        }
        if seen.z < 0.1 {
            continue;
        }
        let angle = own.y * TAU;
        let lens = vec2f(cos(angle), sin(angle)) * sqrt(own.z) * blur(seen.z);
        // Der Schweif wird nach hinten dunkler.
        scatter(seen.xy + lens, select(shares.x, shares.y, glass) * (1.2 - own.x), now.tint, more);
    }
}

@vertex
fn vs_point(@builtin(vertex_index) corner: u32, @builtin(instance_index) instance: u32) -> PointOut {
    // So kommt jeder Schuss auf beiden Seiten gleich oft an die Reihe.
    let index = instance * STAR + (instance / 8u) % STAR;
    let is_curtain = index % SLOTS >= FIRES;
    // Im Funkenvorhang nur einzelne zarte Funken oben in den Kämmen (ohne Nadeln an der Wasserlinie).
    if is_curtain && (instance % 6u != 0u) {
        return no_spark();
    }
    let now = shown(index);
    if now.light < 0.02 || (is_curtain && now.at.y < LAKE + 0.028) {
        return no_spark();
    }
    let view = camera();
    let head = in_view(view, now.at);
    if head.z < 0.1 {
        return no_spark();
    }
    let rank = pow(random(vec2u(index, 5u)).x, 6.0);
    let light = now.light * select(0.06 + 2.4 * rank, 0.10 + 0.85 * rank, is_curtain);
    var tail = head;
    if !is_curtain {
        tail = in_view(view, now.at - now.motion * min(now.trail, 0.04));
    }
    let base = select(0.0013, 0.0008, is_curtain) * AWAY / head.z;
    return spark(corner, head.xy, tail.xy, base * (1.0 + 1.1 * rank), base, blur(head.z), hot(band_palette(now.tint), 1.5 * light) * p.light);
}

// Schein aller Explosionen an einer Stelle im Bild. `tall` zieht ihn in die Länge, wie es Wasser tut.
fn glow_at(view: View, at: vec2f, tall: f32) -> vec3f {
    var sum = vec3f(0.0);
    for (var i = 0; i < 10; i++) {
        let glow = lit.glows[i];
        if glow.z < 0.01 {
            break;
        }
        let spot = in_view(view, vec3f(glow.xy, 0.0)).xy;
        let off = (at - spot) / vec2f(0.17, 0.17 * tall) / p.near;
        let d2 = dot(off, off);
        if d2 < 9.0 {
            sum += band_palette(glow.w) * glow.z * exp(-d2);
        }
    }
    return sum;
}

// Himmel und See: Explosionen erhellen den Rauch und das Wasser, am Ufer liegt ein Schein aus der Harmonie, davor glitzern Wellen.
@fragment
fn fs_lake(in: Screen) -> @location(0) vec4f {
    let view = camera();
    let at = (in.uv - 0.5) * vec2f(g.size.x / g.size.y, -1.0);
    // Wo der Blick das Wasser trifft.
    let ray = view.front * view.zoom + view.right * at.x + view.up * at.y;
    let energy = 0.12 + 0.16 * struck().x + 0.08 * struck().y + 0.05 * struck().z + 0.8 * g.mood.y;
    let shine = band_palette(g.tint.x) * energy;
    // Am Horizont gehen Himmel und Wasser im selben Dunst ineinander über.
    let haze = shine * stage_light() * 0.06 * exp(-abs(ray.y) * select(9.0, 5.0, ray.y > 0.0)) * g.hits.w;
    if ray.y > -0.004 {
        // Rauchschwaden, sichtbar nur dort, wo eine Explosion sie beleuchtet.
        let sky_glow = glow_at(view, at, 1.0);
        if dot(sky_glow, vec3f(1.0)) < 0.004 {
            return vec4f(haze * p.light, 1.0);
        }
        let drift = vec3f(at * vec2f(3.2, 4.6) + 50.0, g.mood.z * 0.10);
        let smoke = noise3(drift) * 0.65 + noise3(drift * 2.3 + 7.0) * 0.35;
        let sky = sky_glow * (0.10 + 1.5 * smoothstep(0.32, 0.72, smoke));
        return vec4f((haze + 0.060 * sky) * p.light, 1.0);
    }
    let far = (LAKE - view.eye.y) / ray.y;
    let spot = view.eye.xz + ray.xz * far;
    let wave = noise3(vec3f(spot * vec2f(7.0, 22.0) + 60.0, 20.0 + g.mood.z * 0.6)) * noise3(vec3f(spot * vec2f(17.0, 55.0) + 90.0, 30.0 + g.mood.z * 0.9));
    let glint = smoothstep(0.34, 0.62, wave) * exp(-0.5 * dot(spot, spot));
    // Der Schein der Explosionen liegt gespiegelt auf dem Wasser.
    let shore = in_view(view, vec3f(0.0, LAKE, 0.0)).y;
    let mirror = glow_at(view, vec2f(at.x, 2.0 * shore - at.y), 1.7);
    let water = mirror * (0.035 + 0.55 * smoothstep(0.22, 0.55, wave));
    return vec4f((haze + 0.22 * glint * shine * stage_light() * mix(0.3, 1.0, g.hits.w) + 0.30 * water) * p.light, 1.0);
}
