// Bild aus dem gezählten Staub, siehe dust.wgsl.
@group(2) @binding(0) var<storage, read> seen: array<u32>;

// Ein Pixel aus einer Zahl (Licht, Licht mal Farbton) oder aus zweien (Rot, Grün, Blau).
fn count(cell: vec2i, numbers: u32) -> vec3f {
    let size = vec2i(g.grid);
    let c = clamp(cell, vec2i(0), size - 1);
    let at = numbers * u32(c.y * size.x + c.x);
    let first = seen[at];
    let last = seen[at + numbers - 1u];
    return vec3f(vec3u(first >> 16u, first & 0xFFFFu, last)) / UNIT;
}

// `wide` ist die Weite des Schleiers in Pixeln bei 1440 Zeilen, `sharp` der Anteil der einzelnen Körner.
fn gathered(uv: vec2f, numbers: u32, wide: f32, sharp: f32) -> vec3f {
    let at = uv * g.grid - 0.5;
    let c = vec2i(floor(at));
    let f = fract(at);
    let sum = mix(
        mix(count(c, numbers), count(c + vec2i(1, 0), numbers), f.x),
        mix(count(c + vec2i(0, 1), numbers), count(c + vec2i(1, 1), numbers), f.x),
        f.y,
    );
    // Unter den einzelnen Körnern liegt ein weicher Schleier aus der Umgebung, sonst wirkt es wie Sand.
    var veil = vec3f(0.0);
    for (var i = 0; i < 12; i++) {
        let angle = 2.399963 * f32(i);
        let reach = 0.29 * wide * sqrt(f32(i) + 0.8) * g.grid.y / 1440.0;
        veil += count(c + vec2i(round(vec2f(cos(angle), sin(angle)) * reach)), numbers) / 12.0;
    }
    return 1.04 * mix(veil, sum, sharp);
}

@fragment
fn fs_dust(in: Screen) -> @location(0) vec4f {
    let mixed = gathered(in.uv, 1u, 5.5, 0.4);
    // Logarithmisch: Dünne Schleier bleiben sichtbar, dichte Stellen brennen nicht aus.
    let shine = 0.60 * log(1.0 + 1.3 * mixed.x) * smoothstep(-0.25, 1.0, mixed.x);
    let tint = mixed.y / max(mixed.x, 1e-4);
    return vec4f(hot(band_palette(tint), shine) * p.light, 1.0);
}

@fragment
fn fs_color(in: Screen) -> @location(0) vec4f {
    // Enger als oben, sonst verschwömme Schrift, und glatter, denn hier ist es eine Fläche.
    let color = gathered(in.uv, 2u, 3.2, 0.2);
    // Auch hier brennt nichts aus, und die Farben des Covers bleiben.
    return vec4f(color / (1.0 + 0.25 * max(color.r, max(color.g, color.b))) * p.light, 1.0);
}
