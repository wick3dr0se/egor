# Egor Particles Demo

An interactive particle sandbox with fire, ice, acid, lightning bolts and a purple void that swallows particles and grows. egui controls change spawn intervals, splits/forks, void pull and camera shake; click the canvas to spawn the selected element.

![Particles GIF](/media/particles.gif)

The same code runs on desktop, wasm, Android and iOS. It is split into [main.rs](src/main.rs) and [lib.rs](src/lib.rs) because Android loads the `android_main()` entry point from a library; `egor::main!()` generates that entry point and forwards to `main()`, while `main.rs` calls the same function on binary targets, including iOS.
