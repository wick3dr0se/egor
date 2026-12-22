struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs(@builtin(vertex_index) i: u32) -> Out {
    var p = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let xy = p[i];
    var out: Out;
    out.pos = vec4<f32>(xy, 0.0, 1.0);
    out.uv = vec2<f32>((xy.x + 1.0) * 0.5, (1.0 - xy.y) * 0.5);
    return out;
}

@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    let uv = in.uv;
    if (uv.x < 0.5) {
        let left = textureSample(tex, samp, uv);
        return vec4<f32>(left.rgb, 1.0);
    }

    let panel = vec2<f32>((uv.x - 0.5) * 2.0, uv.y);
    let shift = vec2<f32>(0.00125, 0.0);
    let r = textureSample(tex, samp, uv + shift).r;
    let g = textureSample(tex, samp, uv).g;
    let b = textureSample(tex, samp, uv - shift).b;
    let scan = 0.86 + 0.14 * sin(panel.y * 520.0);
    let d = length((panel - vec2<f32>(0.5, 0.5)) * vec2<f32>(1.0, 0.75));
    let vignette = 1.0 - smoothstep(0.35, 0.75, d) * 0.55;
    return vec4<f32>(vec3<f32>(r, g, b) * scan * vignette, 1.0);
}
