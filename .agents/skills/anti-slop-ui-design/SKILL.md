---
name: anti-slop-ui-design
description: Tactile hardware-inspired UI and brand design system for Multi-Audio (Win32/Direct2D + SVG brand assets). Use when updating colors, typography, icons, logos, device cards, meters, or documentation visuals to prevent generic AI-slop aesthetics.
license: GPL-3.0
metadata:
  version: "1.0.0"
---

# Anti-Slop UI & Brand Design Skill (`anti-slop-ui-design`)

Adapted from open-source anti-slop frontend design principles (`anthropics/skills@frontend-design`, `no-slop-ui`) for Multi-Audio's native Windows Direct2D / Win32 audio router.

## 1. Aesthetic Direction: Tactile Audio Hardware + Molten Orange
Multi-Audio is a real-time Windows audio routing console, not a generic SaaS dashboard. Every surface, control, and brand mark should feel like precision studio/broadcast hardware:
- **Warm Obsidian Surfaces (Dark)**: `#0E0D0C` window base, `#151311` header/footer, `#1A1714` status strip, `#1C1916` active device cards, `#2E2823` hairline borders.
- **Warm Alabaster Surfaces (Light)**: `#F6F3EE` window base, `#FFFFFF` header/cards, `#EFEAE2` status strip, `#DDD5CA` hairline borders.
- **Molten Orange Gradient Accent**: `#FF4D00` → `#FF7A1A` → `#FFB020` (Dark) and `#DC3E00` → `#E8530E` → `#FF8C1A` (Light).
  - Reserve the gradient for **purposeful focal energy**: the 2 DIP top accent bar, the vector brand emblem, active streaming card left-edge rails, active slider fills, and live VU meter energy.
  - Keep button, card, and status backgrounds solid and calm so the orange gradient signals live audio flow rather than visual noise.
- **High Contrast Accessibility**: `ThemeKind::HighContrast` must **always** bypass custom palettes and read `GetSysColor` (`COLOR_WINDOW`, `COLOR_WINDOWTEXT`, `COLOR_HIGHLIGHT`, `COLOR_HIGHLIGHTTEXT`, `COLOR_BTNFACE`, `COLOR_GRAYTEXT`) with zero gradient overrides.

## 2. Banned AI-Slop Patterns
Never introduce any of the following:
- Generic cold Tailwind slate (`#0F172A`, `#11161E`) paired with cyan (`#38BDF8`) or purple/indigo-to-blue gradients.
- Plain two-letter text boxes (e.g., `"MA"`) as a substitute for a drawn vector brand mark.
- Proportional fonts on live-updating numeric telemetry (`dB`, `ms`, `%`, `ppm`, `kHz`), which cause horizontal layout jitter.
- Decorative glows, drop-shadow bloat, or unrequested rainbow badges.

## 3. Typography & Telemetry Rules
- **UI Labels & Titles**: `Segoe UI` (native Windows ClearType legibility).
- **Live Numeric Readouts**: `Consolas` (`mono_small`, `mono_right`) for `dB`, `ms`, `%`, `ppm`, and `kHz` values so digits align cleanly in columns and never jitter during 30 Hz meter updates.

## 4. Brand Mark & Asset Consistency
All icons and logos—Direct2D header emblem, `assets/logo.svg`, `assets/logo-banner.svg`, `assets/multi-audio.ico` (`16`–`256` px), and Inno Setup wizard bitmaps—share the exact **multi-output acoustic fan-out** geometry: a source node on the left radiating into three balanced signal arcs/output nodes on a warm obsidian squircle with the molten-orange gradient.
