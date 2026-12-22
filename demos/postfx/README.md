# Egor Post-processing Demo

Same scene and effect, both post-processing paths side by side. The left half renders to an `OffscreenTarget` and samples it through `Shader`; the right half registers a `FrameHook` post pass that reads `CANVAS` and writes `FRAME`.

The right half needs the hook making the whole frame go through the pass graph. So for the sake of this showing both in this demo the left half eats the costs as well

- with hook: `src/hook.rs`
- without hook: `src/offscreen.rs`
- shared scene: `src/scene.rs`
