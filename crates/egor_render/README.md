<div align="center">
<h1>egor_render</h1>
<p>The wgpu layer behind <a href="https://github.com/wick3dr0se/egor">egor</a></p>

<a href="https://crates.io/crates/egor_render"><img src="https://img.shields.io/crates/v/egor_render?style=flat-square&color=fc8d62&logo=rust"></a>

</div>

**egor_render** owns the GPU side of [egor](https://github.com/wick3dr0se/egor): the instance, adapter and device, the surface and offscreen targets, the pipelines, the geometry batches, the uniforms and the frame encoder.

A program that wants batched 2D drawing over raw wgpu can take this crate without the entire engine.

## Install

```bash
cargo add egor_render
```

## Use it alone

```rust
let renderer = pollster::block_on(Renderer::new(window.clone(), MemoryHints::Performance, Msaa::Off));
let mut backbuffer = renderer.create_backbuffer(window, width, height, true);

let Some(mut frame) = renderer.begin_frame(&mut backbuffer) else {
    return;
};
{
    let clear = [0.0, 0.0, 0.0, 1.0];
    let mut pass = Renderer::begin_render_pass(&mut frame.encoder, &frame.view, frame.resolve.as_ref(), clear);
    renderer.draw_batch(&mut pass, &mut batch, key);
}
renderer.end_frame(frame);
```

`examples/triangle.rs` is a whole example: a winit window, one triangle without an engine

```bash
cargo run -p egor_render --example triangle
```

## Pass graph

`graph` builds and executes a small frame graph above the raw passes. Named color and depth resources are declared up front; passes declare the resources they write and sample, and `PassGraph::compile` orders every writer before its readers. `CANVAS` and `FRAME` are built in: `CANVAS` aliases `FRAME` unless a pass samples it, so a 2D-only graph allocates no extra target. The first managed pass writing `CANVAS` clears it with the graph's clear color when it declares `ColorLoad::Load`; later writers load the result. `GraphCache` keeps intermediate textures alive across frames, and `CompiledGraph::execute` opens each pass with its declared load ops and hands out the GPU context. egor's 2D layer, 3D stages and post-processing all use this path.

`Renderer::new`, `Renderer::headless` and `Renderer::try_headless` take any `Msaa` count (`Off`, `X2`, `X4`, `X8`, `X16`); backbuffer and offscreen targets inherit the sample count. `begin_render_pass` takes the resolve view (`frame.resolve.as_ref()`), `RenderTarget::acquire` returns the view, optional resolve view and presentable, `Frame::resolved_view()` is the post-resolve view, and `OffscreenTarget::resolve_view()` returns the single-sampled view a multisampled offscreen pass resolves into. `Msaa` resolves geometry edges into the existing single-sample target: a 4x color target adds 5.76 MB at 800x600 (24.88 MB at 1920x1080), and on a Radeon Pro WX 2100 a headless textured-quad scene went from 0.56 to 0.65 ms at 10,000 quads, 1.88 to 2.44 ms at 50,000 and 4.43 to 6.10 ms at 130,000. 2x, 8x and 16x use adapter-specific format features where available; if the format cannot resolve the requested count, the renderer falls back to the highest supported lower count and `Renderer::samples()` reports the active count.

## Image formats

PNG decoding is enabled by default through the `png` feature. JPEG, GIF and WebP are opt-in features (`jpeg`, `gif`, `webp`) on this crate and on `egor`; without the matching feature, `Renderer::add_texture` cannot decode that format and falls back to the blank 1x1 texture.
