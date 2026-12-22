@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let uv = input.tex_coords;
    let shift = vec2<f32>(0.0025, 0.0);
    let r = textureSample(t_diffuse, s_diffuse, uv + shift).r;
    let g = textureSample(t_diffuse, s_diffuse, uv).g;
    let b = textureSample(t_diffuse, s_diffuse, uv - shift).b;
    let scan = 0.86 + 0.14 * sin(uv.y * 520.0);
    let d = length((uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(1.0, 0.75));
    let vignette = 1.0 - smoothstep(0.35, 0.75, d) * 0.55;
    return vec4<f32>(vec3<f32>(r, g, b) * scan * vignette, 1.0);
}
