# @tetherlab/design-system

Phase 1 extraction of the original SWIPECHAIN design system for TetherLab.
The pristine SWIPECHAIN source remains read-only and untouched. This package
contains no marketplace content, SWIPECHAIN branding, gift-card catalogue,
cart/checkout, shipping, inventory, orders, promotions, or YouTube popup.

## Use in later phases

```css
@import "@tetherlab/design-system/styles.css";
```

```tsx
import { Button, Card, Container } from "@tetherlab/design-system";
```

Phase 1 deliberately does not replace the current desktop/admin interfaces.
Phase 2 owns Tauri/framework adapters; Phases 3–4 own interface replacement.

## Provenance

- `src/provenance.json` maps tokens, fonts, classes, and components to the
  original files/classes/values.
- `src/styles.css` preserves the original `src/app/globals.css` tokens,
  OS-driven dark mode, Tailwind `@theme inline` mapping, and body rules.
- Fonts are locally bundled exact families/weights from Fontsource 5.3.1
  under OFL-1.1; license texts are in `licenses/`.
- No SWIPECHAIN logo, banner, favicon, social, marketplace, or product asset
  is included.

## Catalogue

```bash
npm run dev:catalogue -w @tetherlab/design-system
npm run build:catalogue -w @tetherlab/design-system
```
