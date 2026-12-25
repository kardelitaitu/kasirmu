<!-- Audited — full stamp history: docs/records/audits/architecture-UX_GUIDELINES-audit-stamps.md -->

# UX Guidelines: Adaptive Rendering & Fluid Scaling

## 1. The Scaling Strategy

To support a wide range of devices—from small 1366x768 checkout laptops to massive 4K self-service kiosks—kasir.mu employs **Adaptive Fluid Scaling**.

Instead of writing dozens of CSS media queries with rigid break points (e.g., changing sizes suddenly at 1080p, 1440p, etc.), we map the entire application's sizing to a single root value, and smoothly interpolate that value based on the exact width of the user's browser window.

### How It Works

1. **Relative Units (`rem`)**: 
   All typography, padding, margins, and layout widths in kasir.mu must be defined using `rem` units (where `1rem` equals the root `html` font size). 
   
   *Rule of thumb:* Never use hardcoded `px` values for large layout containers (e.g., `width: 500px`), because they will not scale. Use `rem` (e.g., `width: 31.25rem`) instead.

2. **The Base Resolution (1920px)**:
   Our standard design baseline assumes a 1920px window width. At this width, the root font size is exactly `16px`.

3. **Fluid Calculation**:
   We use a ResizeObserver-style hook (`useAppZoom` in `ZoomContext.tsx`) to recalculate the root font size on the fly whenever the window is resized.
   
   The mathematical formula is:
   `scale = window.innerWidth / 1920`
   `font-size = 16 * scale`

4. **Clamping (CSS Locks)**:
   To prevent the UI from becoming unreadably microscopic on tiny screens, we apply a mathematical clamp:
   - **Minimum size:** `14px` (Ensures legibility on 1366x768 monitors).
   - **Maximum size:** `16px` (the 1920px base — the app scales **down** below 1920px but never up above it; see `ZoomContext.tsx`, which caps `font-size` at 16px by design).

## 2. Best Practices for Developers

When building UI components for kasir.mu, adhere to these guidelines to ensure they play nicely with the Adaptive Rendering engine:

- **Do not fight the browser zoom:** Because we scale based on `window.innerWidth`, native browser zoom (`Ctrl + / -`) is intentionally preserved and supported, as zooming physically shrinks or expands the reported `innerWidth` of the document.
- **Use `rem` everywhere:** Borders (1px) are the only exception. Everything else—fonts, padding, shadows, border-radii, container widths and heights—should be built using `rem` so they scale synchronously. Never use fixed `px` for layout containers (e.g., `width: 500px`); use `rem` (e.g., `width: 31.25rem`) instead.
- **Minimum sizing (`min-width` / `min-height`):** 1366×768 is the **minimum resolution that must be 100% supported**. Interactive elements (buttons, inputs) that would become unusable below this resolution **must** set a `min-width` and/or `min-height` in `px` or `rem`. This guarantees tappability at the minimum supported scale while still scaling up on larger screens.  
  Example: a square icon button can use `min-width: 64px; min-height: 64px; aspect-ratio: 1` — at 1366×768 (root font ~11.4px) this stays a comfortable tap target, and on 4K it scales up proportionally.
- **Flexbox and Grid over Absolute Positioning:** Absolute positioning (e.g., pinning something `1.5rem` from the right edge) can cause overlapping on extremely wide or scaled screens. Always prefer robust flexbox or CSS grid layouts for positioning.
- **Support Manual Overrides:** The zoom override exists in code and must keep working: `ZoomLevel` accepts `100`/`125`/`150`/`200` and the hook honours it (`ui/src/contexts/ZoomContext.tsx:44`), and the picker that offers those four values is `ui/src/features/settings/AppearanceSettings.tsx:377-391`. Never assume `window.innerWidth` is the sole source of truth for the active font size. <!-- dead-ref: ok: verified 2026-10-19; cites the zoom arithmetic at :44 exactly; `ZoomLevel`'s union is declared earlier in the file -->

✅ **RESOLVED 2026-10-25 (round 158) — the control is reachable again.**

The 2026-10-07 note below was accurate when written and is kept for the record. It ended by
saying: "if the appearance screen is re-registered, this note is what says the behaviour was
never removed." That is what happened. `SETTINGS_SCREENS` now carries an `appearance` key
(`ui/src/features/settings/screens/registry.ts`), `KEPT_SECTIONS` accepts the deep link, and
`NAV_ITEMS` lists it, so Settings -> Appearance renders `AppearanceSettings` and the zoom
select is a real control. Re-forgetting the registration would reopen the same gap: the
context, the clamp and the FTL keys have never been the fragile part -- the mount is.

**The 2026-10-07 record, unchanged:** the panel this bullet used to name did not mount the
control. It read "Users can disable auto-scaling via the General Settings panel".
`AppearanceSettings` (which owns the zoom select) was imported by exactly one production file,
`sections/AppearanceSection.tsx`, and that section was DEAD: no `appearance` key existed in
`SETTINGS_SCREENS` and no appearance entry in `NAV_ITEMS`, so `renderSection` could never mount
it. `GeneralSection.tsx` has zero `zoom` references. So the override was unreachable from the
UI -- the context, the clamp and the FTL keys (`appearance-zoom-100/125/150/200`) were all
present and tested, but nothing rendered the picker. That section was deleted in round 157 as
dead (labelled DEAD on 2026-09-15 by `13348f9aec`); round 158 mounted the surviving
`AppearanceSettings` through a new `screens/AppearanceScreen.tsx` composition shell.

## 3. Focus Indicator Pattern

All text inputs (and any focusable element with a visible border) **must** use `box-shadow: inset` for their focus ring, not `outline`:

```css
.element:focus {
  border-color: var(--color-accent);
  box-shadow: inset 0 0 0 1px var(--color-accent);
  outline: none;
}
```

This draws the focus ring **inside** the element, sitting on top of the border. Using `outline` places the ring outside the border, which:

- Breaks the visual boundary of the input
- Requires negative `outline-offset` hacks to pull inward
- Inconsistently renders across OS/browser focus engines

Always pair with `outline: none` to suppress the native focus ring.

> last audited 08-12-26 by docs-auditor
