// Testbild. Oben Spektrum (links nach oben, rechts nach unten), unten Helligkeitsstufen.
@fragment
fn fs_main(in: Screen) -> @location(0) vec4f {
    if in.uv.y > 0.86 {
        let step = floor(in.uv.x * 6.0);
        return vec4f(vec3f(0.25 * exp2(step)), 1.0);
    }
    let bin = in.uv.x * f32(BINS);
    let value = spectrum[u32(bin)];
    let y = (0.43 - in.uv.y) / 0.43;
    let height = select(value.y, value.x, y > 0.0) * p.height;
    let bar = step(abs(y), height) * step(0.15, fract(bin));
    let color = palette(abs(y) / p.height) * p.light;
    let beat = 0.06 * g.hits.x * vec3f(1.0, 0.3, 0.2);
    return vec4f(color * bar + beat, 1.0);
}
