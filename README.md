<div align="center">
<h1>egor</h1>
<p>A dead simple cross-platform 2D graphics engine</p>

![Demos](media/demos.gif)

<a href="https://crates.io/crates/egor"><img src="https://img.shields.io/crates/v/egor?style=flat-square&color=fc8d62&logo=rust"></a>
<a href='#'><img src="https://img.shields.io/badge/Maintained%3F-Yes-green.svg?style=flat-square&labelColor=232329&color=5277C3"></img></a>  
<a href="https://opensourceforce.net/discord"><img src="https://discordapp.com/api/guilds/913584348937207839/widget.png?style=shield"/></a>

</div>

## Why Egor?

**Egor** is dead **simple**, **lightweight** and **cross-platform**. The same code runs on desktop, web (WASM) and mobile with minimal boilerplate. It's built from small, composable crates on top of modern graphics and windowing abstractions

## Features

- **Shapes and paths:** rectangles with rotation and pivots, polygons, polylines and filled or stroked curves
- **Anti-aliasing:** optional 2x, 4x, 8x or 16x MSAA for shape edges via `App::msaa`, off by default
- **Text:** glyphs rasterized from loaded fonts, with size, color, alignment and anchoring; batches, clips and layers like a shape
- **Textures:** PNG by default, JPEG/WebP/GIF opt-in, raw pixels, region updates and mipmap filtering
- **Camera:** zoom, rotation and panning, with world/screen coordinates
- **View scaling:** fixed logical resolution with stretch, letterbox or crop
- **Draw control:** clips that nest, layers and per-draw world/screen space
- **Custom shaders:** a WGSL pipeline per effect, with uniforms written each frame
- **Render graph:** hooks declare color and depth passes that compose around the 2D layer, with owned targets and ordering
- **Offscreen targets:** draw into a target then sample it as a texture
- **Efficiency:** one batched pipeline for shapes, textures and glyphs over raw wgpu; a crowded scene costs few draws and steady frames reuse their buffers instead of rebuilding them
- **Input:** keyboard and mouse state with pressed and released edges
- **Timing:** a frame timer with delta and fps
- **UI:** optional egui integration behind the `ui` feature
- **Hot reloading:** optionally patch code into a running app with the `hot_reload` feature
- **Headless:** frames with no window or event loop

## Platform Support

| Target     | Default  | Opt-in backends                                   | Status     |
| ---------- | -------- | ------------------------------------------------- | ---------- |
| Windows    | DX12     | `vulkan` (Vulkan), `gles` (OpenGL)                | ✅ Stable  |
| macOS      | Metal    | `vulkan-portability` (MoltenVK), `angle` (OpenGL) | ✅ Stable  |
| Linux      | Vulkan   | `gles` (OpenGL)                                   | ✅ Stable  |
| Web (WASM) | WebGPU   | `webgl` (WebGL2)                                  | ✅ Stable  |
| Android    | Vulkan   | `gles` (OpenGL)                                   | ✅ Working |
| iOS        | Metal    | `vulkan-portability` (MoltenVK)                   | ✅ Working |

MoltenVK and ANGLE need their libraries installed; OpenGL/GLES and WebGL2 are wgpu's downlevel backends.

## Getting Started

Add **egor** to your project:

```bash
cargo add egor
```

Simple example:

```rust
fn main() {
    App::default().run(|FrameContext { gfx, .. }| {
        gfx.rect().at(vec2(150.0, 100.0)).size(vec2(200.0, 120.0)).color(Color::RED);
    });
}
```

For full documentation see the [official docs](https://docs.rs/egor/latest)

### Running a Native Build

Simply run `cargo`:

```bash
cargo run
```

### Running a WASM Build

**Setup**

Create an `index.html` next to your `Cargo.toml`:

```html
<!DOCTYPE html>
<html>
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width,initial-scale=1" />
    <link data-trunk rel="rust" />
    <style>
      body {
        margin: 0;
      }
      canvas {
        display: block;
        width: 100vw;
        height: 100vh;
      }
    </style>
  </head>
</html>
```

Run `trunk` (defer to [Trunk docs](https://docs.rs/crate/trunk/latest) for setup):

```bash
trunk serve
```

### Running an Android Build

**Setup**

Make sure your crate is a library:

```toml
[lib]
crate-type = ["cdylib", "rlib"]
```

Have a lib.rs with your `egor::main` function:

```rust
egor::main!(main);
pub fn main() {
    App::default().run(...)
}
```

The `egor::main!(main)` macro defines the required `android_main()` entry point on Android and forwards execution to your `main()` function. On other platforms it expands to nothing (see the [particles demo](demos/particles) for reference)

Add an Android build target (if needed):

```bash
rustup target add aarch64-linux-android
```

Egor defers Android toolchain setup and build workflow to xbuild. See the [xbuild - getting started](https://github.com/rust-mobile/xbuild?tab=readme-ov-file#getting-started) for SDK/NDK and device setup

Build with `xbuild`

```bash
x build
```

### Running an iOS Build

**Setup**

iOS runs the binary itself, so `fn main()` is the app's entry; winit calls `UIApplicationMain` from the event loop when it runs.

Add the target for the device and the simulator one on an arm64 mac:

```bash
rustup target add aarch64-apple-ios
rustup target add aarch64-apple-ios-sim
```

Egor defers iOS toolchain setup to [Xcode](https://developer.apple.com/xcode/). An iOS app is a bundle whose executable is the binary cargo builds, so build for the target and copy it in:

```bash
cargo build --release --target aarch64-apple-ios-sim
```

The bundle needs an `Info.plist` naming that binary as `CFBundleExecutable`, with a `CFBundleIdentifier` and an empty `UILaunchScreen`. A simulator bundle installs unsigned; a device build needs a signing identity and a provisioning profile.

```bash
xcrun simctl install booted YourApp.app
xcrun simctl launch --console-pty booted com.example.yourapp
```

### Try Out Subsecond Hot-reloading

There are two ways to reload while the app runs. The first needs no tooling at all.

**Assets.** Read the file when you draw it and the edit is live on the next frame.
[demos/hot_postfx](demos/hot_postfx) reads `shaders/{effect}.wgsl` every frame, so a shader edit
shows up in a running app under plain `cargo run`.

**Code.** Compile with the `hot_reload` feature, which wraps `AppHandler::update`, and run the
[Dioxus CLI](https://docs.rs/crate/dioxus-cli/latest). Keep the CLI in the 0.7 line to match
`dioxus-devtools 0.7`.

```bash
dx serve --hot-patch
```

Frame logic and state both survive a patch. When you change how the state is built and want the old
one thrown away, diff the setup function's address each frame:

```rust
use egor::hot::{HotFn, HotFnPtr};

let mut game: Option<Game> = None;
let mut game_ptr: Option<HotFnPtr> = None;

// in the frame
let mut setup = HotFn::current(new_game);
let ptr = setup.ptr_address();
if game_ptr != Some(ptr) {
    game_ptr = Some(ptr);
    game = Some(setup.call((&mut ctx.gfx,)));
}
let game = game.as_mut().unwrap();
```

The setup function has to be a function item, not a closure, and everything the state needs belongs
in it. Editing a struct field used elsewhere, without touching that function, is still unsafe.
[demos/hot_postfx](demos/hot_postfx) uses this, holding the effect name in its setup function so
the rebuild shows on screen.

> [!NOTE]
> Subsecond hot-reloading is experimental; native is working. The watcher needs a terminal: piping
> `dx serve` to a file runs the app but never rebuilds, and the first patch after it starts can land
> one save late.

### Rendering Without a Window

`egor::render::render_image` draws one frame into a buffer, no window and no event loop:

```rust
let pixels = egor::render::render_image(640, 360, Msaa::Off, |gfx| {
    gfx.clear(Color::BLACK);
    gfx.rect().screen().at(pos).size(size).color(Color::WHITE);
    gfx.text("hello").at(pos).size(32.0);
});
```

It returns tightly packed RGBA8, top row first, `width * height * 4` bytes, ready for a texture or an encoder. Shapes, text and clipping behave as they do in a window, which makes it usable for thumbnails, image tests and hosts with no display.

## Performance

To stress test **egor**, [ferrismark](demos/ferrismark) is a bunnymark like demo: 129,989 Ferris crabs at 55 FPS on a Ryzen 5 1600 and a Radeon Pro WX 2100.

| Radeon Pro WX 2100, 129,989 crabs | llvmpipe, 10,000 crabs |
| --- | --- |
| <img src="media/ferrismark.png" height="320" /> | <img src="media/ferrismark-sw.png" height="320" /> |

### Software Rendering

wgpu picks the adapter, so a CPU driver works like any other. Mesa's lavapipe is its software Vulkan driver, packaged as `vulkan-swrast` on Arch:

```bash
sudo pacman -S vulkan-swrast
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json cargo xtask run ferrismark --features log
```

`RUST_LOG=info` prints the adapter it picked: `adapter: llvmpipe (LLVM 23.1.5, 256 bits) (Vulkan, Cpu, driver llvmpipe)`.

## Demos

To try ferrismark or see more of **egor** in action, check out [demos/](demos)

Run any demo with (see `--help` usage) xtask:

```bash
cargo xtask run <demo>
```

## Made with egor

- **[logic-paint](https://github.com/EdgeCaseBerg/logic-paint):** a picross game, with write-ups on [building it](https://peetseater.space/blag/2026-02-28-egor-paint-twenty-games-challenge) and [its level editor](https://peetseater.space/blag/2026-03-08-nonogram-nonsense-for-logic-paint)
- **[dyrah](https://github.com/open-source-force/dyrah):** a Tibia-like MORPG
- **[egor_editor](https://github.com/wick3dr0se/egor_editor):** a scene editor and level design tool
- **[minesweeper](https://github.com/markusmueller73/Minesweeper):** a minesweeper clone, with translations
- **[egor_sokoban](https://github.com/puppysh43/egor_sokoban):** a sokoban ported over from macroquad
- **[egor_bunny_mmo](https://github.com/ValorZard/egor_bunny_mmo):** an MMO client and server, over QUIC

## Contributing

**egor** is moving fast. Before opening a PR or submitting a change, please read [CONTRIBUTING.md](CONTRIBUTING.md)

Check out some [issues](https://github.com/wick3dr0se/egor/issues), open a new one, drop a PR or come hang in [Discord](https://opensourceforce.net/discord)

---

**egor** is maintained with ❤️ by [Open Source Force](https://github.com/open-source-force)
