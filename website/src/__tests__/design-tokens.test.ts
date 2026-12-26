import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

/**
 * Design-token accessibility pins.
 *
 * Semantic colours are used as small text (form errors, account status
 * badges on 15% tints, callout labels on 9% tints), so the tokens
 * themselves must clear WCAG AA 4.5:1 on every themed surface AND on
 * their own tinted backgrounds — the tint is the harder case.
 */

const CSS = readFileSync(join(__dirname, '../styles/global.css'), 'utf-8');
const BASE_SRC = readFileSync(join(__dirname, '../layouts/Base.astro'), 'utf-8');

function block(start: string): string {
  const from = CSS.indexOf(start);
  if (from < 0) throw new Error(`missing block ${start}`);
  const to = CSS.indexOf('\n}', from);
  return CSS.slice(from, to);
}

const LIGHT = block('@theme {');
const DARK = block(':root[data-theme="dark"] {');

function token(scope: string, name: string): string {
  const match = scope.match(new RegExp(`${name}:\\s*(#[0-9A-Fa-f]{6})`));
  if (!match) throw new Error(`missing token ${name}`);
  return match[1].toUpperCase();
}

function luminance(hex: string): number {
  const channels = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);
  const [r, g, b] = channels.map((c) =>
    c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4),
  );
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

/** color-mix(in srgb, fg p%, bg) as an opaque hex. */
function mix(fg: string, bg: string, p: number): string {
  const f = [1, 3, 5].map((i) => parseInt(fg.slice(i, i + 2), 16));
  const b = [1, 3, 5].map((i) => parseInt(bg.slice(i, i + 2), 16));
  return (
    '#' +
    f
      .map((v, i) => Math.round(v * p + b[i] * (1 - p)).toString(16).padStart(2, '0'))
      .join('')
      .toUpperCase()
  );
}

const SEMANTIC = ['--color-success', '--color-danger', '--color-warning', '--color-info', '--color-alert'];
const CALLOUT = ['--callout-info', '--callout-warning', '--callout-tip', '--callout-danger'];

describe.each([
  ['light', LIGHT],
  ['dark', DARK],
])('%s semantic tokens clear WCAG AA as small text', (_theme, scope) => {
  const surfaces = ['--color-surface', '--color-bg', '--color-ghost-bg'].map((n) => token(scope, n));

  it.each(SEMANTIC)('%s passes 4.5:1 on surfaces and its 15% badge tint', (name) => {
    const value = token(scope, name);
    for (const surface of surfaces) {
      expect(contrast(value, surface), `${name} ${value} on ${surface}`).toBeGreaterThanOrEqual(4.5);
      expect(
        contrast(value, mix(value, surface, 0.15)),
        `${name} ${value} on its 15% tint over ${surface}`,
      ).toBeGreaterThanOrEqual(4.5);
    }
  });

  it.each(CALLOUT)('%s passes 4.5:1 as a callout label on its 9% tint', (name) => {
    const value = token(scope, name);
    for (const surface of surfaces) {
      expect(contrast(value, surface), `${name} ${value} on ${surface}`).toBeGreaterThanOrEqual(4.5);
      expect(
        contrast(value, mix(value, surface, 0.09)),
        `${name} ${value} on its 9% tint over ${surface}`,
      ).toBeGreaterThanOrEqual(4.5);
    }
  });
});

describe('design-system CSS invariants', () => {
  it('footer links get a taller tap target than the old 0.35rem padding', () => {
    const paddings = [...CSS.matchAll(/\.footer-link\s*\{\s*padding-block:\s*([\d.]+)rem/g)].map((m) =>
      parseFloat(m[1]),
    );
    expect(paddings.length).toBeGreaterThan(0);
    for (const p of paddings) expect(p).toBeGreaterThanOrEqual(0.65);
  });

  it('reduced motion neutralizes pulse/shake and hover transforms', () => {
    const media = CSS.slice(CSS.indexOf('@media (prefers-reduced-motion: reduce)'));
    expect(media).toContain('.animate-pulse');
    expect(media).toContain('.animate-shake');
    expect(media).toMatch(/animation:\s*none/);
    expect(media).toMatch(/transform:\s*none/);
  });

  it('docs copy-code button is styled and positioned in its wrapper', () => {
    expect(CSS).toMatch(/\.code-block-wrapper\s*\{[^}]*position:\s*relative/);
    expect(CSS).toMatch(/\.copy-code-btn\s*\{[^}]*position:\s*absolute/);
  });

  it('metric-matched Inter fallback keeps font-swap CLS under the pin', () => {
    // Slow-4G lab 2026-12-26: swap reflow CLS 0.0225 pricing / 0.0219
    // download at 390px before, <=0.0009 everywhere after. The
    // unthrottled cls.spec cannot see this (font lands pre-paint
    // locally), so the face + stack position are pinned here.
    const face = block("@font-face {\n  font-family: 'Inter Fallback';");
    expect(face).toContain("local('Arial')");
    expect(face).toContain('size-adjust: 107.4%');
    expect(face).toContain('ascent-override: 90.49%');
    expect(face).toContain('descent-override: 22.56%');
    expect(CSS).toContain("--font: 'Inter Variable', 'Inter Fallback',");
  });

  it('Base.astro ships no dead scroll-reveal observer', () => {
    expect(BASE_SRC).not.toContain('initScrollReveal');
    expect(BASE_SRC).not.toContain('IntersectionObserver');
  });
});
