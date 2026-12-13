<div align="center">
<h1>egor_app</h1>
<p>The winit layer behind <a href="https://github.com/wick3dr0se/egor">egor</a></p>

<a href="https://crates.io/crates/egor_app"><img src="https://img.shields.io/crates/v/egor_app?style=flat-square&color=fc8d62&logo=rust"></a>

</div>

**egor_app** owns the platform side of [egor](https://github.com/wick3dr0se/egor): the window, the event loop, input state and the frame timer.

Implement `AppHandler` for your app and let `AppRunner` drive the loop; every hook has a default, so a working app is one required method.

## Install

```bash
cargo add egor_app
```

## Use it alone

```rust
use egor_app::input::Input;
use egor_app::time::FrameTimer;
use egor_app::{AppConfig, AppHandler, AppRunner, Window};
use std::sync::Arc;

struct MyApp;

impl AppHandler<()> for MyApp {
    async fn with_resource(&mut self, _window: Arc<Window>) {}

    fn frame(&mut self, _window: &Window, _: &mut (), _input: &Input, _timer: &FrameTimer) {}
}

fn main() {
    AppRunner::new(MyApp, AppConfig::default()).run();
}
```

`with_resource` builds whatever the app owns once the window exists, and `frame` is called every tick with the input state and the timer. `resumed`, `suspended`, `on_window_event`, `on_ready` and `resize` are there when a platform needs them.
