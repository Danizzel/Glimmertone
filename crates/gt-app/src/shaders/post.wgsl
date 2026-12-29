// Nachbearbeitung: Glühen, Überblendung, Tonemapping und Ausgabe in SDR, scRGB oder HDR10.
struct Post {
    texel: vec2f,      // 1 / Größe der Quelle
    bloom: f32,
    mode: u32,         // 0 = SDR, 1 = scRGB, 2 = HDR10
    peak: f32,         // hellster Wert, 1 = Weiß des Desktops
    white_nits: f32,
    overlay: f32,      // 1 = Beschriftung zeichnen
    dither: f32,       // Stufenhöhe der Ausgabe
    backdrop: f32,     // Helligkeit des Covers im Hintergrund
    punch: f32,        // so viel größer erscheint das Bild
    turn: f32,         // Drehung des Hintergrunds
    see_through: f32,  // ab 0 ohne Hintergrund für den Desktop, 1 = volle Stärke
    shade: f32,        // so stark dunkelt die Szene den Desktop hinter sich ab
    unused0: f32,
    unused1: f32,
    unused2: f32,
}

@group(0) @binding(0) var<uniform> post: Post;
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var soft: sampler;
@group(0) @binding(3) var glow: texture_2d<f32>;
@group(0) @binding(4) var overlay: texture_2d<f32>;
// Was hinter der Szene liegt: im Fenster das weiche Cover, auf dem Desktop ihr Schatten.
@group(0) @binding(5) var behind: texture_2d<f32>;

struct Screen {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn vs_screen(@builtin(vertex_index) i: u32) -> Screen {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return Screen(vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}

fn tap(uv: vec2f, x: f32, y: f32) -> vec3f {
    return textureSampleLevel(source, soft, uv + vec2f(x, y) * post.texel, 0.0).rgb;
}

// Unverändert kopieren, für die Überblendung zweier Modi.
@fragment
fn fs_copy(in: Screen) -> @location(0) vec4f {
    return textureSampleLevel(source, soft, in.uv, 0.0);
}

// Verkleinern mit 13 Abtastungen, flimmert nicht bei kleinen hellen Punkten.
@fragment
fn fs_down(in: Screen) -> @location(0) vec4f {
    let uv = in.uv;
    var c = tap(uv, 0.0, 0.0) * 0.125;
    c += (tap(uv, -2.0, -2.0) + tap(uv, 2.0, -2.0) + tap(uv, -2.0, 2.0) + tap(uv, 2.0, 2.0)) * 0.03125;
    c += (tap(uv, 0.0, -2.0) + tap(uv, -2.0, 0.0) + tap(uv, 2.0, 0.0) + tap(uv, 0.0, 2.0)) * 0.0625;
    c += (tap(uv, -1.0, -1.0) + tap(uv, 1.0, -1.0) + tap(uv, -1.0, 1.0) + tap(uv, 1.0, 1.0)) * 0.125;
    return vec4f(c, 1.0);
}

// Vergrößern mit weichem 3×3-Filter, wird auf die nächste Stufe addiert.
@fragment
fn fs_up(in: Screen) -> @location(0) vec4f {
    let uv = in.uv;
    var c = tap(uv, 0.0, 0.0) * 4.0;
    c += (tap(uv, 0.0, -1.0) + tap(uv, -1.0, 0.0) + tap(uv, 1.0, 0.0) + tap(uv, 0.0, 1.0)) * 2.0;
    c += tap(uv, -1.0, -1.0) + tap(uv, 1.0, -1.0) + tap(uv, -1.0, 1.0) + tap(uv, 1.0, 1.0);
    return vec4f(c / 16.0, 1.0);
}

// Bis drei Viertel der größten Helligkeit unverändert, darüber weich begrenzt. Der Farbton bleibt,
// nur sehr helle Stellen laufen zu Weiß.
fn tonemap(c: vec3f) -> vec3f {
    let brightest = max(max(c.r, c.g), c.b);
    let knee = 0.75 * post.peak;
    if brightest <= knee {
        return c;
    }
    let room = post.peak - knee;
    let limited = knee + room * (1.0 - exp((knee - brightest) / room));
    let to_white = 0.6 * smoothstep(post.peak, 8.0 * post.peak, brightest);
    return mix(c * (limited / brightest), vec3f(limited), to_white);
}

fn srgb_encode(c: vec3f) -> vec3f {
    let x = clamp(c, vec3f(0.0), vec3f(1.0));
    return select(1.055 * pow(x, vec3f(1.0 / 2.4)) - 0.055, 12.92 * x, x <= vec3f(0.0031308));
}

fn srgb_decode(c: vec3f) -> vec3f {
    return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
}

// SMPTE ST 2084, Eingang in nits.
fn pq_encode(nits: vec3f) -> vec3f {
    let y = pow(clamp(nits / 10000.0, vec3f(0.0), vec3f(1.0)), vec3f(0.1593017578125));
    return pow((0.8359375 + 18.8515625 * y) / (1.0 + 18.6875 * y), vec3f(78.84375));
}

// Verteiltes Rauschen (Jimenez), verhindert Streifen in dunklen Verläufen.
fn noise(pos: vec2f) -> f32 {
    return fract(52.9829189 * fract(dot(pos, vec2f(0.06711056, 0.00583715)))) - 0.5;
}

// Das weiche Cover dreht sich langsam und verzieht sich dabei ein wenig. Die Mitte bleibt dunkel, dort steht der Modus.
fn backdrop(uv: vec2f) -> vec3f {
    let aspect = post.texel.y / post.texel.x;
    let at = (uv - 0.5) * vec2f(aspect, 1.0) / max(aspect, 1.0);
    let bent = at + 0.05 * sin(5.0 * at.yx + vec2f(1.7, 1.1) * post.turn * 4.0 + vec2f(0.0, 2.0));
    let turned = mat2x2f(cos(post.turn), sin(post.turn), -sin(post.turn), cos(post.turn)) * bent;
    let far = length((uv - 0.5) * vec2f(1.0, 1.1));
    let shape = mix(0.25, 1.0, smoothstep(0.08, 0.42, far)) * smoothstep(1.05, 0.40, far);
    return textureSampleLevel(behind, soft, 0.5 + 0.85 * turned, 0.0).rgb * shape;
}

// Rand für die durchsichtige Ausgabe: Das Licht läuft dort weich aus, sonst sähe man die Kante des Fensters.
fn fade_out(uv: vec2f) -> f32 {
    let from_edge = min(uv, 1.0 - uv) / post.texel;
    let soft = 0.09 * min(1.0 / post.texel.x, 1.0 / post.texel.y);
    let fade = smoothstep(vec2f(0.0), vec2f(soft), from_edge);
    // Quadriert, denn das Auge sieht auch schwaches Licht noch.
    return pow(fade.x * fade.y, 2.0);
}

fn brightest(c: vec3f) -> f32 {
    return max(max(c.r, c.g), c.b);
}

// Licht weit um die Szene, für ihren Schatten auf dem Desktop. Es wird träge in das vorige Bild gemischt, außer im Alphakanal.
@fragment
fn fs_shadow(in: Screen) -> @location(0) vec4f {
    return vec4f(brightest(textureSampleLevel(source, soft, in.uv, 0.0).rgb));
}

@fragment
fn fs_final(in: Screen) -> @location(0) vec4f {
    let uv = 0.5 + (in.uv - 0.5) / (1.0 + post.punch);
    let scene = textureSampleLevel(source, soft, uv, 0.0).rgb;
    let halo = textureSampleLevel(glow, soft, uv, 0.0).rgb;
    // Auf hellem Grund läge das Glühen sonst wie ein Schleier um die Szene.
    let glowing = select(1.0, 0.6, post.see_through >= 0.0);
    var light = max(scene + halo * post.bloom * glowing, vec3f(0.0));
    if post.backdrop > 0.0 {
        // Helle Stellen des Modus bleiben, wie sie sind, der Hintergrund füllt nur das Dunkle.
        let bright = max(max(light.r, light.g), light.b);
        light += backdrop(in.uv) * post.backdrop / (1.0 + 5.0 * bright);
    }
    var c = tonemap(light);
    // Vormultipliziert: Die Deckkraft ist die Helligkeit. So bleibt die Farbe auf hellem Grund stehen, und wo nichts
    // leuchtet, ist nichts. Rund um das Licht wird der Desktop weich abgedunkelt, sonst ginge es auf hellem oder unruhigem Grund unter.
    var alpha = 1.0;
    if post.see_through >= 0.0 {
        let there = fade_out(in.uv) * post.see_through;
        c *= there;
        let own = srgb_encode(vec3f(max(max(c.r, c.g), c.b))).r;
        let far = textureSampleLevel(behind, soft, uv, 0.0);
        let near = max(brightest(halo) - far.a, 0.0);
        let around = 1.0 - exp(-4.0 * near - 2.9 * far.r);
        // In HDR mischt Windows linear, dort bräuchte das Auge für denselben Eindruck viel mehr Schwarz.
        let kept = pow(1.0 - post.shade * around * there, select(1.0, 2.2, post.mode == 1u));
        alpha = 1.0 - (1.0 - own) * kept;
    }

    // egui mischt im sRGB-Raum, daher hier zurück nach linear. Weiß ist das Weiß des Desktops.
    if post.overlay > 0.5 {
        let o = textureSampleLevel(overlay, soft, in.uv, 0.0);
        if o.a > 0.0 {
            c = c * (1.0 - o.a) + srgb_decode(min(o.rgb / o.a, vec3f(1.0))) * o.a;
            alpha = alpha * (1.0 - o.a) + o.a;
        }
    }

    let grain = noise(in.pos.xy) * post.dither * alpha;
    if post.mode == 0u {
        return vec4f(srgb_encode(c) + grain, alpha);
    }
    if post.mode == 1u {
        // In Windows entspricht 1.0 in scRGB immer 80 nits, egal wie hell das Weiß des Desktops ist.
        return vec4f(c * post.white_nits / 80.0, alpha);
    }
    let bt2020 = mat3x3f(
        0.6274039, 0.0690973, 0.0163914,
        0.3292830, 0.9195404, 0.0880133,
        0.0433131, 0.0113623, 0.8955953,
    ) * c;
    return vec4f(pq_encode(bt2020 * post.white_nits) + grain, 1.0);
}
