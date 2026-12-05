# Veyrheim Design System

The **Veyrheim Design System** defines the visual language shared across the Veyrheim repository, Fumadocs documentation site (`docs/site/`), example landing pages (`examples/bookstore/`), and release assets.

---

## 1. Design Philosophy

**Carved Nordic Architecture × Compile-Time Precision.**

Veyrheim is a compile-time JSON-LD and Hydra framework for Rust. Its visual identity reflects the same engineering priorities as the framework itself:

- **Structural clarity over ornament.** Hierarchy comes from crisp `1px` basalt/stone borders, deliberate tonal steps, and typographic scale — never from noisy shadows or decorative gradients.
- **Architectural geometry.** Angles and radii mirror the **Bindrune Shield** mark: tight, carved radii (`3px–8px`), straight alignment grids, and signature `3px` bronze accent bars.
- **Restrained forged bronze.** Bronze is never sprayed across large areas; it marks focal moments — the Bindrune spire, primary calls to action, active navigation, focus rings, and code monolith tops.
- **First-class dark and light parity.** Deep Fjord (`#0E161E`) and crisp Frost (`#F4F6F9`) are equal siblings with WCAG AA/AAA verified contrast ratios across every semantic pairing.

---

## 2. Brand Mark — Bindrune Shield

### Concept & Anatomy

The **Bindrune Shield** combines two mathematically locked geometric forms on a `64 × 64` grid:

1. **Chisel-Beveled Shield V** — Vertical outer shield-pillars with inward Nordic top bevels converging to a sharp apex (`9.0` uniform perpendicular stroke width). Represents a pure compile-time contract boundary.
2. **Forged Bronze Rune Spire** — An elongated diamond spearhead cradled inside the V with a uniform `4.8`-unit parallel negative-space channel on both vertical and diagonal walls. Represents linked data, direction, and zero-overhead runtime speed.

### Canonical SVG Geometry (`viewBox="0 0 64 64"`)

```xml
<!-- Shield V (Iron #131E29 on light | Frost #F4F6F9 on dark) -->
<path d="M9 14.5L18 9.5V25.73L32 42.47L46 25.73V9.5L55 14.5V29L32 56.5L9 29V14.5Z" />

<!-- Forged Bronze Spire (#C8923E on light | #DFA852 on dark) -->
<path d="M32 7L41.2 24L32 35L22.8 24L32 7Z" />
```

### Variants

| Variant | File | Surface |
|---|---|---|
| **Primary Lockup (Light)** | `svg/veyrheim-logo-light.svg` · `png/veyrheim-logo-light.png` | Frost `#F4F6F9`, Birch `#FFFFFF` |
| **Primary Lockup (Dark)** | `svg/veyrheim-logo-dark.svg` · `png/veyrheim-logo-dark.png` | Fjord `#0E161E`, Basalt `#15202B` |
| **Monochrome Lockup** | `svg/veyrheim-logo-mono.svg` | Single-ink / print / `currentColor` |
| **Mark (Light)** | `svg/veyrheim-mark.svg` · `png/veyrheim-mark-512.png` | Light backgrounds |
| **Mark (Dark)** | `svg/veyrheim-mark-dark.svg` · `png/veyrheim-mark-dark-512.png` | Dark backgrounds |
| **Mark (Mono)** | `svg/veyrheim-mark-mono.svg` | Inline UI / watermarks |
| **App Icon / Favicon** | `svg/veyrheim-mark-app.svg` · `png/veyrheim-mark-app-512.png` | Browser tabs, avatars, Apple touch icon |
| **Social Preview** | `svg/veyrheim-social-preview.svg` · `png/veyrheim-social-preview.png` | GitHub social card (`1280 × 640`) |

### Clearspace & Minimum Sizing

- **Clearspace:** Maintain a minimum clear zone around the mark or lockup equal to **`0.5×`** the visual height of the Bindrune Shield.
- **Minimum digital size:** `16 × 16px` for the standalone mark (favicon); `110px` width for the horizontal lockup.
- **Vector lettering:** All distributed lockup SVGs contain outlined `Plus Jakarta Sans Bold` (`-0.026em` tracking) paths so they render identically on GitHub, browsers, and design tools with no font dependency.

### Usage Guardrails

- **Do** use the dark lockup on Fjord/Basalt surfaces and the light lockup on Frost/Birch surfaces.
- **Do** preserve the `4.8`-unit separation between Shield V and Bronze Spire.
- **Do not** rotate, stretch, apply drop shadows/neon glows, swap the bronze accent to unrelated hues, or place the bronze spire directly on warm/low-contrast surfaces.

---

## 3. Color System

Canonical CSS tokens live in [`tokens.css`](./tokens.css) and W3C JSON tokens in [`tokens.json`](./tokens.json).

### Nordic Neutrals

| Token | Hex | Role |
|---|---|---|
| `--vh-fjord-950` | `#090F16` | Deepest chrome, footers, dark code wells |
| `--vh-fjord-900` | `#0E161E` | Dark page canvas, hero backdrop, app icon fill |
| `--vh-basalt-800` | `#15202B` | Dark cards, panels, code monolith surface |
| `--vh-basalt-700` | `#1C2A38` | Dark subtle/hover surfaces, muted fills |
| `--vh-basalt-600` | `#273849` | Dark hairline borders and structural dividers |
| `--vh-slate-500` | `#4B5F73` | Light-mode muted body text (`6.09:1` on Frost) |
| `--vh-slate-400` | `#7C92A8` | Captions, metadata, syntax comments |
| `--vh-ice-300` | `#A3B6C9` | Dark-mode muted body text (`8.76:1` on Fjord) |
| `--vh-stone-200` | `#D5DEE7` | Light hairline borders and horizontal rules |
| `--vh-stone-100` | `#E8EEF4` | Light subtle surfaces, muted badges |
| `--vh-frost-50` | `#F4F6F9` | Light page canvas, dark-mode primary text (`16.68:1`) |
| `--vh-birch-0` | `#FFFFFF` | Light elevated cards and popovers |
| `--vh-iron-900` | `#131E29` | Light-mode primary ink (`15.57:1` on Frost) |

### Forged Bronze Accent Scale

| Token | Hex | Role & Accessibility |
|---|---|---|
| `--vh-bronze-950` | `#2A2012` | Dark-mode bronze tint surface (active nav, callout wash) |
| `--vh-bronze-700` | `#8A5E18` | Light-mode accessible text link / active label (`5.25:1` on Frost, `5.68:1` on Birch) |
| `--vh-bronze-600` | `#A67424` | Light-mode hover accent & bronze rule emphasis |
| `--vh-bronze-500` | `#C8923E` | Signature Brand Bronze — light mark spire, bronze buttons with `#131E29` ink (`6.13:1`) |
| `--vh-bronze-400` | `#DFA852` | Bright Bronze — dark mark spire, dark links/CTAs/focus rings (`8.56:1` on Fjord) |
| `--vh-bronze-300` | `#ECC27A` | Dark-mode bronze hover highlight (`9.56:1` on Bronze 950) |
| `--vh-bronze-100` | `#FAF2E3` | Light-mode bronze tint surface (active pills, subtle callouts) |

### Semantic Status Colors

| Role | Light Ink | Light Surface | Dark Ink | Dark Surface |
|---|---|---|---|---|
| **Success (Pine)** | `#1E6B4B` | `#E8F5EE` | `#6AD1A3` | `#122720` |
| **Info (Glacier)** | `#245B8A` | `#EAF3FB` | `#7AC0F8` | `#132333` |
| **Warning (Amber)** | `#9A5B13` | `#FDF3E3` | `#E8B154` | `#2B2011` |
| **Danger (Ember)** | `#B03030` | `#FBECEC` | `#F07878` | `#2E1619` |

---

## 4. Typography

Veyrheim pairs a crisp geometric sans with an engineered developer monospace:

- **Primary / Display / Wordmark:** `Plus Jakarta Sans` (Weights `400`, `500`, `600`, `700`)
- **Code / Metadata / Tags:** `JetBrains Mono` (Weights `400`, `500`)

| Level | Font | Size | Weight | Line Height | Tracking |
|---|---|---|---|---|---|
| **Display Hero** | Plus Jakarta Sans | `clamp(2.125rem, 4vw, 3.25rem)` | `700` | `1.08` | `-0.03em` |
| **Page Title (H1)** | Plus Jakarta Sans | `clamp(1.75rem, 2.8vw, 2.35rem)` | `700` | `1.18` | `-0.025em` |
| **Section (H2)** | Plus Jakarta Sans | `clamp(1.375rem, 2vw, 1.75rem)` | `600` | `1.24` | `-0.02em` |
| **Card / Pillar (H3)** | Plus Jakarta Sans | `1.125rem` (`18px`) | `600` | `1.35` | `-0.01em` |
| **Body** | Plus Jakarta Sans | `0.9375rem` (`15px`) | `400` | `1.65` | `0` |
| **Code Block** | JetBrains Mono | `0.8125rem` (`13px`) | `400` | `1.65` | `0` |
| **Spec Badge / Eyebrow** | JetBrains Mono | `0.75rem` (`12px`) | `500` | `1.20` | `0.06em` |

Use `font-variant-numeric: tabular-nums` on benchmarks, HTTP status codes, and metrics tables.

---

## 5. Layout, Spacing & Radii

- **Base grid:** `4px` spatial unit (`4 / 8 / 12 / 16 / 24 / 32 / 48 / 64 / 80`).
- **Max content width:** `1120px` for landing pages; `68ch` measure for documentation prose.
- **Architectural corner radii:**
  - `3px–4px` (`--vh-radius-xs`, `--vh-radius-sm`): buttons, code monoliths, technical badges, inputs.
  - `6px–8px` (`--vh-radius-md`, `--vh-radius-lg`): cards, panels, modals, navigation popovers.
  - `13px` (`--vh-radius-badge`): `64 × 64` app icon squircle only.
- **Borders over shadows:** Prefer `1px solid var(--vh-border)` for containment. Reserve `--vh-shadow-monolith` exclusively for the primary hero code block.

---

## 6. Signature UI Patterns

1. **Primary CTA Button (Forged Bronze):**
   - Light: `#C8923E` fill + `#131E29` semibold ink (`6.13:1`), hover `#B78130` or `#DFA852`, `4px` radius.
   - Dark: `#DFA852` fill + `#0E161E` semibold ink (`8.56:1`), hover `#ECC27A`, `4px` radius.
2. **Secondary / Ghost Button:**
   - Transparent or `--vh-surface` fill with `1px solid var(--vh-border)`, hovering to bronze border and `--vh-accent-text`.
3. **Carved Basalt Code Monolith:**
   - Always anchored on dark Basalt (`#15202B`) with `1px solid #273849` perimeter, a **`3px solid #C8923E`** top bronze bar, a mono filename header strip, and balanced Nordic syntax colors (`--vh-code-*`).
4. **Carved Horizon Divider:**
   - Two `1px` rules flanking a rotated `9 × 9px` hollow bronze diamond (`border: 1.5px solid var(--vh-accent)`), used sparingly to separate major page bands.
5. **Pillar / Feature Strip:**
   - Crisp `2px` top iron/bronze rule instead of boxed card clutter, pairing tight technical copy with subtle bronze icons.
6. **Focus Visibility:**
   - `2px solid var(--vh-ring)` with `3px` offset on all interactive elements (`:focus-visible`).

---

## 7. Implementation Map

- **Canonical CSS & JSON tokens:** [`assets/brand/tokens.css`](./tokens.css), [`assets/brand/tokens.json`](./tokens.json)
- **Documentation site (Fumadocs):** `docs/site/app/global.css`, `docs/site/components/brand-mark.tsx`, `docs/site/lib/layout.shared.tsx`, `docs/site/app/icon.svg`, `docs/site/app/apple-icon.png`, `docs/site/app/og/docs/[...slug]/route.tsx`
- **Bookstore landing page:** `examples/bookstore/src/landing.html`
- **Repository header:** `README.md`
