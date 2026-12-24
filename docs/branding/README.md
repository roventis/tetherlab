# TETHERLAB logo — CIRCLE badge

Teal gradient circle, white T/coin mark centered, transparent outside circle.

# TETHERLAB branding

Original abstract mark: a bold geometric **T** inside a **coin ring** that breaks
at the upper-right, where a tangent **upward arrowhead** sits in the gap
(growth / transfer direction). Deliberately not the Tether ₮ symbol — no
double-stroke T, ring + arrow is the distinguishing silhouette.
Tile: circle badge (rx 116/512), diagonal gradient
`#14b8a6 -> #0d9488 -> #0b7264`, soft top-left light, hairline inner edge.
White mark only; no text in the icon. Wordmark: Space Grotesk 700,
"TETHER" ink/white + "LAB" teal `#0d9488` (dark bg: mint `#2dd4bf`).

Small-size optical variant: at 16px (PNG + ICO 16/24 + favicon data-URI) the
arrowhead is dropped and ring/T are thickened — full ring + bold T stays
readable at favicon size. 32px and up use the full mark.

## Files
- `tetherlab-icon.svg` — master vector (512 viewBox)
- `tetherlab-wordmark.svg` / `wordmark-dark.svg` / `wordmark-white.svg` (+ PNG renders)
  SVG text uses Space Grotesk with Inter/system fallback; convert to outlines before print use.
- `tetherlab-icon-{512,192,180,96,72,48,32,16}.png` — rounded tile, transparent corners
  (180 = apple-touch-icon size; 192/512 = PWA)
- `tetherlab-icon-512-fullbleed.png` — square corners, for masks that crop themselves
- `tetherlab-mark-{white,teal}-512.png` — mark only, transparent
- `tetherlab.ico` — Windows icon, 16/24/32/48/64/128/256 embedded PNGs
- `android/mipmap-{mdpi,hdpi,xhdpi,xxhdpi,xxxhdpi}/ic_launcher.png` (48/72/96/144/192)
  and `ic_launcher_round.png` (circle-masked)
- `android/ic_launcher_foreground-432.png` — adaptive-icon foreground,
  mark fitted to the 264px safe zone, transparent
- `logo-sheet.png` — sizes on dark/white, wordmarks, home-screen mock
- `build_logo.py` — regenerates everything (`python3 build_logo.py`, needs Pillow+numpy)

## Integration
- **Android (legacy):** copy `android/mipmap-*` into the app `res/` (merge folders),
  manifest `android:icon="@mipmap/ic_launcher" android:roundIcon="@mipmap/ic_launcher_round"`.
- **Android (adaptive, API 26+):** `res/drawable/ic_launcher_foreground.png` =
  `android/ic_launcher_foreground-432.png`; background = solid color `#0d9488`
  (adaptive backgrounds cannot be gradients via color resource; use
  `tetherlab-icon-512-fullbleed.png` as a bitmap background if the gradient is wanted,
  but then drop the foreground mark to avoid doubling). `res/mipmap-anydpi-v26/ic_launcher.xml`:
  `<adaptive-icon><background android:drawable="@color/ic_launcher_background"/><foreground android:drawable="@drawable/ic_launcher_foreground"/></adaptive-icon>`
  with `<color name="ic_launcher_background">#0d9488</color>`.
- **Windows exe:** embed `tetherlab.ico` as the app icon resource
  (e.g. `winres`/`embed-resource` in build.rs: `res.set_icon("docs/branding/tetherlab.ico")`,
  path relative to crate). Taskbar/title-bar will pick 16/24 simplified frames automatically.
- **Landing/admin favicon:** already wired — simplified-mark SVG data-URI in
  `apps/landing/{index,privacy,terms}.html` and `apps/admin/index.html`;
  landing header logo = `apps/landing/assets/tetherlab-icon.svg` (copy of master).
  Optional: add `<link rel="apple-touch-icon" href="assets/tetherlab-icon-180.png">`
  after copying that PNG into `apps/landing/assets/`.
- **In-app (Slint/desktop/Android UI):** use `tetherlab-icon.svg` or
  `tetherlab-mark-white-512.png` on teal, `tetherlab-mark-teal-512.png` on white;
  wordmark SVGs for headers/about screens.
