# Shipping a game

## Assets

Name your files with `aengine::asset_path!`, never with a path from the
current folder:

```rust
let fox = Model::load(aengine::asset_path!("models/fox.glb"))?;
```

While you develop, this is `assets/` in your crate. In a packaged game it
is the `assets` folder the package carries. `AE_ASSETS=/some/dir`
overrides both.

## Desktop

```sh
cargo run --release -p ae_cli -- pack my_game --archive
```

This builds with the `dist` profile (optimized across crates, stripped)
and writes `dist/my_game-linux/` with the executable, `assets/`, the
licenses and a README, plus a `.tar.gz`. `--example` packs an example
(`pack night_garden --example`), and `--name` ships it under a name of
its own: `pack night_garden --example --name lanterns` writes
`dist/lanterns-linux/lanterns` (on macOS `Lanterns.app`). The project's
CI packs Lanterns this way on all three systems, and on a version tag
(`v*`) attaches the archives to a GitHub release.

For other systems, add the Rust target and pass it:

```sh
rustup target add x86_64-pc-windows-gnu
cargo run --release -p ae_cli -- pack my_game --target x86_64-pc-windows-gnu --archive
```

Building for Windows from Linux needs the MinGW linker (on Arch,
`mingw-w64-gcc`). Windows gets a `.zip`, and the executable is made a
windowed program, so no console window opens beside the game. Started
from a terminal it still writes there (and `--term` plays in it);
`--console` keeps the console window. macOS (`aarch64-apple-darwin`,
`x86_64-apple-darwin`) gets a `My Game.app` with the assets inside it.
Building for macOS from Linux needs a macOS linker, so build those on a
Mac or in CI.

## The web

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130   # the version in Cargo.lock
cargo run --release -p ae_cli -- web my_game --serve
```

This writes `dist/my_game-web/` (`index.html`, the game's WebAssembly,
and `assets.pack` with every asset in one file) and serves it on
http://localhost:8000. Copy the folder to any static host. Browsers won't
run it from a `file://` page.

Grid games run on WebGPU, or on WebGL2 where WebGPU is missing. 3D needs
compute shaders, which WebGL2 doesn't have, so 3D on the web waits for
WebGPU support. A 3D game says so on the page instead of failing quietly.

Code that differs in the browser: threads run inline (the same results,
one core), files come from the pack, and sound starts after the first
click. Saves and settings (`Store`) go to the browser's local storage,
kept per site as long as the player keeps the site's data; mods load
from the pack like any other files. Errors show at the bottom of the
page as well as in the browser's console.
