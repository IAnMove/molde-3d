# Building Molde

If you want to use Molde, start with the [prebuilt downloads](https://github.com/IAnMove/molde-3d/releases/tag/v0.1.0-beta.5). No developer tools are needed to open the two standalone HTML files. Save a copy of the input and validate exports in the target application.

## Native

Use a Rust toolchain with the 2024 edition and a C++ compiler. The release was built with Rust 1.94.1. The declared minimum is 1.90. Linux builds below target Ubuntu 24.04 x86-64. For Windows x64 use the MSVC Rust toolchain with Visual Studio C++ Build Tools and a Windows SDK.

```sh
# Ubuntu build dependencies
sudo apt install build-essential pkg-config libx11-dev libxkbcommon-dev libgl1-mesa-dev libwayland-dev

cargo build --release --locked --bins
cargo test --release --locked
./target/release/molde --help
./target/release/molde gui
```

On Windows the build creates `target/release/molde.exe` (CLI) and `target/release/molde-desktop.exe` (windowed launcher). The release ZIP renames those to `molde-cli.exe` and `Molde.exe` so they can coexist on a case-insensitive filesystem. The Ubuntu command `./molde gui` opens the same desktop studio. Both packages are unsigned.

For a headless build, use `cargo build --release --locked --no-default-features --bin molde`. Processing is CPU-based. The native window needs an OpenGL desktop and X11 or Wayland on Linux.

## Browser

Use Linux or WSL with the Rust toolchain above, Node 22.12 or newer, npm, Clang and LLVM. The version of wasm-bindgen-cli must match the pinned Rust dependency in [web/engine/Cargo.toml](web/engine/Cargo.toml).

```sh
sudo apt install clang llvm
rustup target add wasm32-unknown-unknown
cargo install --locked wasm-bindgen-cli --version 0.2.130
bash web/build.sh
```

`web/build.sh` sets the C and C++ flags for the WebAssembly build, builds `molde-web` with Cargo.lock, generates bindings, installs the JavaScript dependencies from package-lock.json and bundles both editors. The build downloads dependencies unless they are already cached. The standalone editors run without a server or network.

| Path | Use |
| --- | --- |
| `dist/Molde-Escenas.html` | Animated and static GLB editor, distributed as `Molde-Scenes.html` |
| `dist/Molde.html` | Static mesh studio, distributed as `Molde-Studio.html` |
| `dist/web/` | Static studio for a local HTTP server |

For changes to HTML, CSS, JS or dictionaries after the first build, run `npm --prefix web run build`. Use `npm --prefix web start` to serve the static studio on the loopback interface. To serve the GLB editor, copy `dist/Molde-Escenas.html` to an empty directory as `index.html` and serve only that directory with a static file server. No upload API is needed. The hosted marketing page and game media are separate from the editors.

With cached Rust dependencies, `MOLDE_WASM_ONLY=1 bash web/build.sh --offline` rebuilds the bindings without invoking npm. Then run the JavaScript build from an existing install. First-party and third-party notices are embedded in the HTML.

## Reproducing the checks

Set `MOLDE_LANG=en` or `MOLDE_LANG=es` for the CLI and native UI. On the web use the selector or append `?lang=en` or `?lang=es` to the URL. Add `&example=mimo` to the scene editor URL to launch the built-in animation.

The default Rust suite runs without game files. Two opt-in geometry probes require a model and output directory. You can run them on a generated mesh.

```sh
mkdir -p out
./target/release/molde generate flange out/flange.glb --density 24
MOLDE_MODEL="$PWD/out/flange.glb" MOLDE_CAP=640 MOLDE_SEEDS=c_640_50 \
  MOLDE_AUDIT="$PWD/out/extra" cargo test --release --locked --lib -- --ignored
```

The browser tests use the installed Chromium executable through Playwright Core. Adjust the binary path for your system. Run these commands from the repository root after building.

```sh
export MOLDE_CHROMIUM=/usr/bin/chromium
export CHROME="$MOLDE_CHROMIUM"
npm --prefix web test
npm --prefix web run test:languages
node web/tests/recovery.mjs
# Optional round trip for a supported GLB you provide
node web/tests/scene-web.mjs --isolated --quick --input ./character.glb --output ./out/roundtrip
```

The recovery test serves the editor on a loopback origin. It checks byte-for-byte export after reload, playback of both clips, a second tab, user deletion, opting out and storage failures.

The language test uses procedural inputs, checks the English and Spanish UIs at desktop and mobile widths, verifies the retained settings and playback position, and validates the exported GLB offline. See [the evaluation notes](docs/METHODS.md) for what a successful test establishes.

## Source layout

- [src/scene](src/scene) handles GLB structure, edge contractions, skinning, pose samples, audits and serialization.
- [src/reconstruct](src/reconstruct) contains the rigid-object methods, reference decimators and texture transfer.
- [src/metrics](src/metrics) evaluates sampled distances, bounds and projected silhouettes.
- [src/desktop](src/desktop) is the Rust desktop UI. [src/cli.rs](src/cli.rs) defines the commands.
- [web/engine](web/engine) exposes Rust to WebAssembly. [web/gallery](web/gallery) and [web/src](web/src) are the GLB editor and static studio.
- [translations](translations) holds shared diagnostic and native dictionaries. The browser catalogs live beside the UI code.

Keep models, local reports, generated binaries and credentials out of commits. When changing a dependency, review its license and update the third-party notices before distributing builds.

Run the offline Auto preset and download test with `CHROME=/path/to/chrome node web/tests/auto.mjs` after building the editors.

Run `CHROME=/path/to/chrome node web/tests/focus.mjs` to test touch and mouse selection, changing files and exporting an animated GLB. The test creates a procedural fixture and runs offline.
