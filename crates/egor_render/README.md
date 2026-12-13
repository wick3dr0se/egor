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
let renderer = pollster::block_on(Renderer::new(window.clone(), MemoryHints::Performance));
let mut backbuffer = renderer.create_backbuffer(window, width, height, true);

let Some(mut frame) = renderer.begin_frame(&mut backbuffer) else {
    return;
};
{
    let clear = [0.0, 0.0, 0.0, 1.0];
    let mut pass = Renderer::begin_render_pass(&mut frame.encoder, &frame.view, clear);
    renderer.draw_batch(&mut pass, &mut batch, key);
}
renderer.end_frame(frame);
```

`examples/triangle.rs` is a whole example: a winit window, one triangle without an engine

```bash
cargo run -p egor_render --example triangle
```
