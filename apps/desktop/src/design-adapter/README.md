# TetherLab design-system Tauri adapter

Phase 2 compatibility layer for `@tetherlab/design-system`. It does not replace
the existing desktop or admin interfaces.

- `router.ts` preserves the existing eleven hash-route IDs and supports query
  parameters, nested route remainder, history state, back/forward, direct hash
  loading, unknown-route detection, and unsafe-scheme blocking.
- `navigation.ts` maps the eleven TetherLab sections to design-system
  navigation items with active and parent-section state.
- `react.tsx` provides `useHashRoute`, `AdapterLink`, and navigation/footer
  wrappers around the extracted primitives.
- `assets.ts` inventories the six locally bundled WOFF2 fonts and verifies
  them through `document.fonts`; packaged assets must remain local.
- `runtime.ts` detects Tauri vs browser, blocks external opening in Tauri
  until an opener permission/handler is explicitly approved, wraps clipboard
  access, observes OS colour scheme, and maps extracted breakpoints.

Run the isolated harness with `npm run dev:adapter-harness -w @tetherlab/desktop`
or build it with `npm run build:adapter-harness -w @tetherlab/desktop`.
