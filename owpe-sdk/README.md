# `owpe-sdk` — OWPE Native Addon SDK (Rust)

Build native `.dll` addons for **OWPE (Open Wallpaper Engine)** in Rust with zero boilerplate.

## Package Layout (`.owpe` ZIP)

```text
my_addon.owpe
├── Content.toml
└── Content/
    └── my_addon.dll
```

## Example `Cargo.toml`

```toml
[package]
name = "my_addon"
version = "0.1.0"
edition = "2021"

[lib]
crate-type = ["cdylib"]

[dependencies]
owpe-sdk = { path = "../../owpe-sdk" }
```

## Example `src/lib.rs`

```rust
use owpe_sdk::{export_owpe_addon, OwpeAddon, OwpeFrameContext};

struct MyAddon;

impl OwpeAddon for MyAddon {
    fn new() -> Self {
        Self
    }

    fn render(&mut self, ctx: &OwpeFrameContext, rgba_out: &mut [u8]) {
        for y in 0..ctx.height as usize {
            for x in 0..ctx.width as usize {
                let i = (y * ctx.width as usize + x) * 4;
                rgba_out[i] = ((x as f32 / ctx.width as f32) * 255.0) as u8;
                rgba_out[i + 1] = ((y as f32 / ctx.height as f32) * 255.0) as u8;
                rgba_out[i + 2] = 40;
                rgba_out[i + 3] = 255;
            }
        }
    }
}

export_owpe_addon!(MyAddon);
```

## Example `Content.toml`

```toml
[addon]
id = "my-addon"
name = "My Native Addon"
version = "1.0.0"
author = "you"
description = "Custom native DLL renderer"

[entry]
dll = "Content/my_addon.dll"

[permissions]
native_dll = true
```
