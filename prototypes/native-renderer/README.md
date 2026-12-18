# TETHERLAB native-renderer prototype (Phase 5A)

Isolated feasibility prototype. It is **not** the production desktop app and
does not connect to the Rust API, Firebase, or any payment provider. All
values are fixtures. Simulated USDT and demo credits are fictional and
nonredeemable.

## What it proves

- Slint 1.19.1 + Rust native window (winit backend), custom title bar with
  `WindowMoveArea` drag, minimize/maximize/close, resize border.
- OS light/dark via `Palette.color-scheme` (no manual theme switch in the
  UI; `--light`/`--dark` CLI flags exist only for evidence screenshots).
- Sidebar with all 11 route labels plus top navigation; Overview,
  USDT Simulator and Transactions are representative screens, the other
  routes are shells. Full migration is Phase 5B.
- Dashboard stat cards, simulator form with Rust validation, scrollable
  selectable `StandardTableView`.
- Local fonts (Space Grotesk, Plus Jakarta Sans, JetBrains Mono, OFL)
  converted from the design-system WOFF2 files to TTF and embedded.
- Clipboard via `arboard`, native message dialog via `rfd`, keyboard
  shortcuts Ctrl+1 / Ctrl+2 / Ctrl+3 / Ctrl+, , DPI scale readout.
- Renderer selection at runtime: `SLINT_BACKEND=winit-femtovg` (OpenGL GPU)
  or `SLINT_BACKEND=winit-software` (CPU). Both renderers are compiled in.
- `AboutSlint` attribution widget (Slint Royalty-free License 2.0).

## Build

Linux evidence build:

```sh
cargo build --release
cargo test --release
```

Windows x64 cross-build (static CRT, GUI subsystem, no WebView2):

```sh
RUSTFLAGS="-C target-feature=+crt-static" \
  cargo xwin build --release --target x86_64-pc-windows-msvc
```

Headless Linux screenshots (software renderer, offscreen):

```sh
TETHERLAB_HEADLESS=1 ./target/release/tetherlab-native-renderer-prototype \
  --page 0 --light --snapshot overview.png
```

Pages: 0 Overview, 1 USDT Simulator, 5 Transactions (others are shells).
