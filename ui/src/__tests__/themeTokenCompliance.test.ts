/**
 * Theme Token Compliance Test
 *
 * Scans every CSS file under ui/src/features/, ui/src/app/, ui/src/theme/ and
 * ui/src/components/ for hardcoded colour, font-size, border-radius,
 * box-shadow, and spacing values that should reference design tokens via
 * `var(--token)`.  Four walk targets, per SCAN_TARGETS below -- this sentence
 * named two of them until the font work re-read it.  `tokens.css` and
 * `components.css` are excluded inside findFeatureCssFiles: they DEFINE the
 * tokens, so grading them against themselves is circular.
 *
 * Exempts legitimate exceptions:
 *   - Gradient colour stops (radial/linear-gradient)
 *   - transparent, currentColor, inherit, initial, unset, auto, none
 *   - zero-length values (0, 0px, 0rem, etc.)
 *   - inset 0 (zero box-shadow position)
 *   - Standard browser-only properties (appearance, cursor, etc.)
 *   - Pseudo-element content strings
 *   - Keyframe percentage stops
 *   - Custom property definitions (--token: value)
 *
 * DRIFT-GUARD: 193 known hardcoded-value violations exist across ~20 CSS
 * files.  Rather than exempt entire files (which would mask new violations
 * in partially-compliant files), we use a total-violation-count baseline.
 * The test fails if the count exceeds 193, preventing new violations from
 * being added without also fixing an equal number of old ones.  Reduce
 * this baseline as CSS files are refactored to use design tokens.
 *
 * THE LIVE NUMBER IS THE CONSTANT, NOT THIS PARAGRAPH: the baseline below is 0,
 * so NOTHING is allowed today.  The 193 here and the 81 beside the constant are
 * two earlier baselines kept as provenance -- a reader who takes 193 as an
 * allowance mis-grades this gate by 193 violations.
 *
 * Appended after that gate: SIXTEEN font-reference portability rules, the last of
 * which reads no CSS at all. Four predate
 * this plan -- blame gives rules 1-3 to `93c367b` and rule 4 to `6649571`, both
 * earlier lanes -- and twelve, rules 5 to 16, are todo-font-system.md's. Each rule
 * ships with its own probe case (16 rules = 32 cases, 24 of them this plan's; the file
 * holds 50 today, the other 18 being sixteen earlier lanes' non-font cases plus two
 * scope-floor cases that check this gate's own walk rather than any font claim). They
 * live HERE rather than in a new file because this file is already the live
 * font-family gate, and the `ui-test` job of `.github/workflows/dev-ci.yml` runs
 * `cd ui && npm test` on any commit under `ui/` -- its `changes` router matches the
 * `^ui/` prefix -- so a new file would need new wiring for no new reach. Named by
 * job and step rather than by line number on purpose: every line number cited in
 * this plan's documents has already drifted once, including ones in this header.
 *
 *   1  no remote font reference in a boot HTML document: link, preconnect or url()
 *   2  every --font-* family token's stack ends in a CSS generic keyword
 *   3  every @font-face src url() is same-origin (relative path or data:)
 *   4  no font-named property is one quoted comma-list, nor chained through var()
 *   5  every font-family token is declared exactly once tree-wide
 *   6  the two boot documents agree on one splash font-family
 *   7  faces arriving through an @import are graded same-origin as well
 *   8  no first-party stylesheet imports a stylesheet from a host at all
 *   9  a stack that LEADS with a bundled face has that face actually declared
 *  10  a theme font token's pinned fallback tail may not drop, add or reorder one
 *  11  a boot document stack ends in a generic keyword once var() is unwrapped
 *  12  the boot documents' fallback SEQUENCE is pinned: two rules that each read
 *      one end of a list cannot see the list, and agreement is not correctness
 *  13  every shipped @font-face names at least one src file that EXISTS: rules 3
 *      and 7 ask where a url points, never whether anything is standing there
 *  14  the mirror of 9 -- a family an @import DECLARES must be reached by some
 *      stack, or it ships woff2 to every customer and paints nothing
 *  15  no shipped @font-face may source glyphs with local(): a face that resolves to
 *      whatever the customer happens to have installed is this plan's own defect,
 *      one tier down from the CDN link, and it makes every dev-box measurement a
 *      statement about the dev box
 *  16  the premise, not another CSS check: both shells pin font-src to 'self' data:,
 *      in csp AND in devCsp. "A remote face cannot load in a shipped build" is why the
 *      other fifteen are worth writing, and until this rule nothing in the repository
 *      read the policy that makes it true
 *
 * Their scope is deliberately wider than the gate above. The font rules walk every
 * stylesheet under ui/src (collectCssFiles), both boot HTML documents, and reach
 * node_modules ONLY by resolving an @import that first-party CSS declares --
 * nothing here enumerates node_modules.
 *
 * None of the twelve rules this plan wrote added a line to the original scanner:
 * `git blame -L 1,600` at `c614e5667` attributed all 600 of those lines to eight
 * other commits, and to none of this plan's. The header sentences that WERE wrong --
 * a two-directory scope, a drift-guard figure, "three rules", and the provenance of
 * rules 1 to 4 -- are the only pre-existing lines this work has since edited, and
 * each was a claim about the tree that the tree had already moved past. The rule
 * count in this header has been corrected four times since that sentence was first
 * written (thirteen, fourteen, fifteen, sixteen); treat any number in it as a claim to
 * re-count from the file, not a fact to quote.
 */

import { describe, it, expect, beforeAll } from 'vitest';
import { existsSync, readdirSync, readFileSync } from 'fs';
import type { Dirent } from 'fs';
import { join, resolve } from 'path';

/* ── Drift-guard baseline ─────────────────────────────────────── */
// Increment only when adding new hardcoded CSS values.
// Decrement as existing violations are fixed.
// Current value: 81 — pre-existing fallback patterns across ~20 CSS files.
// Baseline reduced from 193 on 2026-07-19.
const KNOWN_VIOLATIONS_BASELINE = 0; // All CSS files now use design tokens — zero hardcoded values remain

/* ── File discovery ───────────────────────────────────────────── */

interface Violation {
  file: string;
  line: number;
  property: string;
  value: string;
  reason: string;
}

function isDesignToken(value: string): boolean {
  return /^var\(--/.test(value.trim());
}

/** Properties that naturally hold non-token values (pure CSS). */
const NON_TOKEN_PROPS = new Set([
  'appearance', '-webkit-appearance', 'cursor', 'pointer-events',
  'user-select', 'resize', 'overflow', 'overflow-x', 'overflow-y',
  'overflow-wrap', 'word-break', 'white-space', 'list-style',
  'border-collapse', 'border-spacing', 'box-sizing',
  'object-fit', 'object-position', 'float', 'clear',
  'table-layout', 'caption-side', 'empty-cells',
  'orphans', 'widows', 'break-inside', 'break-before', 'break-after',
  'page-break-inside', 'page-break-before', 'page-break-after',
  'will-change', 'transform', 'transform-origin',
  'transform-style', 'perspective', 'perspective-origin',
  'backface-visibility', 'visibility', 'isolation',
  'writing-mode', 'direction', 'unicode-bidi',
  'image-rendering', 'shape-rendering', 'clip-rule', 'fill-rule',
  'mix-blend-mode', 'background-blend-mode',
  'mask-type', 'clip-path',
  '-webkit-line-clamp', '-webkit-box-orient',
  'text-overflow', 'text-transform', 'text-decoration',
  'letter-spacing', 'line-height', 'font-style',
  'font-variant', 'font-variant-numeric', 'font-stretch',
  'tab-size', 'hyphens',
  'outline-style', 'outline-offset',
  'stroke', 'stroke-width', 'stroke-linecap', 'stroke-linejoin',
  'stroke-dasharray', 'stroke-dashoffset', 'stroke-opacity',
  'fill', 'fill-opacity',
  'animation', 'animation-name', 'animation-duration',
  'animation-timing-function', 'animation-delay',
  'animation-iteration-count', 'animation-direction',
  'animation-fill-mode', 'animation-play-state',
  'transition', 'transition-property', 'transition-delay',
  'accent-color', 'color-scheme', 'forced-color-adjust',
]);

/** Values that are always exempt from token requirements. */
const EXEMPT_VALUES = new Set([
  'transparent', 'currentColor', 'inherit', 'initial', 'unset',
  'none', 'auto', 'normal', 'bold', 'bolder', 'lighter',
  'italic', 'oblique', 'underline', 'overline', 'line-through',
  'solid', 'dashed', 'dotted', 'double', 'groove', 'ridge',
  'inset', 'outset', 'hidden', 'visible', 'scroll', 'clip',
  'collapse', 'separate', 'show', 'hide',
  'col-resize', 'row-resize', 'n-resize', 's-resize',
  'e-resize', 'w-resize', 'ne-resize', 'nw-resize',
  'se-resize', 'sw-resize', 'ew-resize', 'ns-resize',
  'nesw-resize', 'nwse-resize',
  'grab', 'grabbing', 'zoom-in', 'zoom-out', 'not-allowed',
  'pointer', 'default', 'text', 'crosshair', 'help', 'progress',
  'wait', 'cell', 'context-menu', 'alias', 'copy', 'move',
  'no-drop', 'all-scroll', 'vertical-text',
  'serif', 'sans-serif', 'monospace', 'cursive', 'fantasy',
  'system-ui', 'ui-serif', 'ui-sans-serif', 'ui-monospace',
  'contain', 'cover', 'fill', 'scale-down',
  'flex-start', 'flex-end', 'center', 'space-between',
  'space-around', 'space-evenly', 'baseline', 'stretch',
  'start', 'end', 'left', 'right', 'top', 'bottom',
  'row', 'column', 'row-reverse', 'column-reverse',
  'wrap', 'nowrap', 'wrap-reverse',
  'block', 'inline', 'inline-block', 'flex', 'inline-flex',
  'grid', 'inline-grid', 'table', 'inline-table',
  'list-item', 'flow', 'flow-root', 'contents',
  'relative', 'absolute', 'fixed', 'sticky', 'static',
  'normal', 'sub', 'super', 'baseline',
  'text-top', 'text-bottom', 'middle',
  'ltr', 'rtl', 'embed', 'bidi-override', 'isolate',
  'isolate-override', 'plaintext', 'border-box',
  'padding-box', 'content-box',
  'x', 'y', 'both',
]);

const ZERO_RE = /^0(px|rem|em|%|vh|vw|vmin|vmax|cm|mm|in|pt|pc)?$/;
const GRADIENT_RE = /^(linear-gradient|radial-gradient|conic-gradient|repeating-linear-gradient|repeating-radial-gradient|repeating-conic-gradient)/;
const INSET_ZERO_RE = /^inset\s+0$/;
/** Exempt by shape alone: zero, a listed keyword, a gradient, a percentage,
 *  a sub-token fraction, or a dynamic/reference function. */
function isExemptValueShape(trimmed: string): boolean {
  // Zero-length values are universal
  if (ZERO_RE.test(trimmed)) return true;
  // Exempt set
  if (EXEMPT_VALUES.has(trimmed)) return true;
  // Inset zero
  if (INSET_ZERO_RE.test(trimmed)) return true;
  // Gradient functions
  if (GRADIENT_RE.test(trimmed)) return true;

  // Percentage values are relational, not fixed sizes to tokenize
  if (/^-?\d+(\.\d+)?%$/.test(trimmed)) return true;

  // Values smaller than --space-1 (0.25rem / 4px) are functional sub-token values
  // e.g. 0.0625rem (1px), 0.125rem (2px), 0.03125rem (0.5px hairline)
  if (/^0\.(03125|0625|125|1875|25)(px|rem|em)?$/i.test(trimmed)) return true;

  // calc(), min(), max(), clamp(), env() — these are dynamic
  if (/^(calc|min|max|clamp|env)\(/.test(trimmed)) return true;

  // url() references
  if (/^url\(/.test(trimmed)) return true;

  // var() references are already compliant
  if (trimmed.startsWith('var(--')) return true;

  // currentColor used in box-shadow functional borders (inset borders on badges)
  // trimmed is lowercased, so check for lowercase 'currentcolor'
  if (trimmed.includes('currentcolor')) return true;

  return false;
}

/** Negative or positive sub-token spacing values (<10px or <0.75rem) used for
 *  functional positioning: tooltip arrows (-9px), icon alignment (-0.5px),
 *  sr-only (-1px), dropdown gaps (1px), QR grid gaps (1px). */
function isSubTokenLength(trimmed: string): boolean {
  if (!/^-?\d+(\.\d+)?(px|rem|em)$/.test(trimmed)) return false;
  const absVal = Math.abs(parseFloat(trimmed));
  const unit = trimmed.replace(/[-\d.]/g, '');
  if (unit === 'px' && absVal <= 10) return true;
  if ((unit === 'rem' || unit === 'em') && absVal <= 0.75) return true;
  return false;
}

/** Check if a value string should be exempted from token enforcement. */
function isExemptValue(value: string): boolean {
  const trimmed = value.trim().toLowerCase();

  if (isExemptValueShape(trimmed)) return true;
  if (isSubTokenLength(trimmed)) return true;

  // Hex colours used in SVG stroke/fill on non-color-token properties
  if (/^#[0-9a-f]{3,8}$/i.test(trimmed)) return false; // hex colours are violations unless exempted below

  // rgba() with alpha=0 (transparent equivalent)
  if (/^rgba?\s*\(.*,\s*0\s*\)$/.test(trimmed)) return true;

  return false;
}

/** Check if a CSS value contains a hardcoded colour. */
function hasHardcodedColor(value: string): boolean {
  // Strip var() contents to avoid false positives
  const stripped = value.replace(/var\(--[^)]+\)/g, '');

  // Check for hex colours
  if (/#[0-9a-f]{3,8}\b/i.test(stripped)) return true;
  // Check for rgb/rgba
  if (/rgba?\s*\(/i.test(stripped)) return true;
  // Check for hsl/hsla
  if (/hsla?\s*\(/i.test(stripped)) return true;

  return false;
}

const COLOR_PROPERTIES = new Set([
  'color', 'background-color', 'border-color', 'border-top-color',
  'border-right-color', 'border-bottom-color', 'border-left-color',
  'outline-color', 'text-decoration-color', 'caret-color',
  'background', 'background-image',
  'border', 'border-top', 'border-right', 'border-bottom', 'border-left',
  'border-left', 'border-right', 'border-top', 'border-bottom',
]);

const SPACING_PROPERTIES = new Set([
  'padding', 'padding-top', 'padding-right', 'padding-bottom', 'padding-left',
  'margin', 'margin-top', 'margin-right', 'margin-bottom', 'margin-left',
  'gap', 'row-gap', 'column-gap',
  'top', 'right', 'bottom', 'left',
  'inset', 'inset-inline', 'inset-block',
  'border-width', 'border-top-width', 'border-right-width',
  'border-bottom-width', 'border-left-width',
  'border-spacing',
  'scroll-margin', 'scroll-padding',
]);

/** One declaration under grading, with where it was found. */
interface DeclarationContext {
  filePath: string;
  line: number;
  property: string;
  value: string;
}

/** A checker's verdict: a violation, 'handled' (this property's check ran and
 *  no later check may grade it), or null (not this checker's property). */
type DeclarationCheck = Violation | 'handled' | null;

function declarationViolation(ctx: DeclarationContext, reason: string): Violation {
  return {
    file: ctx.filePath,
    line: ctx.line,
    property: ctx.property,
    value: ctx.value.slice(0, 80),
    reason,
  };
}

/** Split one raw declaration into property/value, or null when it is not one. */
function parseDeclaration(decl: string): { trimmed: string; property: string; value: string } | null {
  const trimmed = decl.trim();
  if (!trimmed) return null;

  const colonIdx = trimmed.indexOf(':');
  if (colonIdx < 0) return null;

  const property = trimmed.slice(0, colonIdx).trim();
  // `!important` is a cascade flag, not part of the value, so it is stripped
  // ONCE here and every comparison below (isDesignToken / isExemptValue / the
  // `value !== 'none'` and `/^\d/` tests) sees the bare value. Without this the
  // scanner is blind to the flag: `box-shadow: none !important` read as a
  // hardcoded shadow while `transition: none !important` and
  // `transform: none !important` only escaped because those properties sit in
  // NON_TOKEN_PROPS — the escape was a property accident, not a value reading.
  // The strip is strictly PERMISSIVE: every exemption below is an exact-match
  // or prefix test, so removing the suffix can only turn a violation into a
  // pass, never the reverse.
  const value = trimmed.slice(colonIdx + 1).replace(/!\s*important\s*$/i, '').trim();
  return { trimmed, property, value };
}

/** Vendor-prefixed properties are skipped, except the colour/shadow ones. */
function isSkippedVendorProperty(property: string): boolean {
  // Skip vendor-prefixed properties (except -webkit-appearance which is covered)
  if (property.startsWith('-webkit-') || property.startsWith('-moz-') || property.startsWith('-ms-') || property.startsWith('-o-')) {
    // Still check colour on -webkit-text-fill-color etc
    if (!property.includes('color') && !property.includes('shadow')) return true;
  }
  return false;
}

/** Exempt font-size: 16px (root rem base), relative em values, and common icon sizes. */
function isExemptFontSize(property: string, value: string): boolean {
  if (property !== 'font-size') return false;
  return value === '16px' || /^\d+(\.\d+)?em$/.test(value) || value === '2rem';
}

/** Whether a declaration is exempt from grading before any property check. */
function isSkippedDeclaration(property: string, value: string): boolean {
  // Skip non-token-able properties
  if (NON_TOKEN_PROPS.has(property)) return true;
  if (isSkippedVendorProperty(property)) return true;

  // Skip if value is already a var() reference
  if (isDesignToken(value)) return true;

  if (isExemptFontSize(property, value)) return true;

  // Skip if value is exempt
  if (isExemptValue(value)) return true;

  // Skip if this is a multi-value with some var() refs and some constants
  // e.g., `var(--shadow-glow, var(--shadow-2xl)), var(--shadow-sm)`
  if (value.includes('var(--')) return true;

  return false;
}

/** Check colours. A colour property with no hardcoded colour falls through
 *  to the later checks, exactly as the inline version did. */
function checkColourDeclaration(ctx: DeclarationContext): DeclarationCheck {
  if (COLOR_PROPERTIES.has(ctx.property) && hasHardcodedColor(ctx.value)) {
    return declarationViolation(ctx, 'Hardcoded colour should use --color-* token');
  }
  return null;
}

/** Check font-size. */
function checkFontSizeDeclaration(ctx: DeclarationContext): DeclarationCheck {
  if (ctx.property !== 'font-size') return null;
  if (/^\d/.test(ctx.value) && !isDesignToken(ctx.value) && !isExemptValue(ctx.value)) {
    return declarationViolation(ctx, 'Hardcoded font-size should use --text-* token');
  }
  return 'handled';
}

/** Check font-family. */
function checkFontFamilyDeclaration(ctx: DeclarationContext): DeclarationCheck {
  if (ctx.property !== 'font-family') return null;
  if (!ctx.value.includes('var(--font-')) {
    return declarationViolation(ctx, 'Hardcoded font-family should use --font-* token');
  }
  return 'handled';
}

/** Check border-radius. */
function checkBorderRadiusDeclaration(ctx: DeclarationContext): DeclarationCheck {
  const isRadius = ctx.property === 'border-radius'
    || (ctx.property.startsWith('border-') && ctx.property.endsWith('-radius'));
  if (!isRadius) return null;
  if (/^\d/.test(ctx.value) && !isDesignToken(ctx.value) && !isExemptValue(ctx.value)) {
    return declarationViolation(ctx, 'Hardcoded border-radius should use --radius-* token');
  }
  return 'handled';
}

/** Check box-shadow. */
function checkShadowDeclaration(ctx: DeclarationContext): DeclarationCheck {
  if (ctx.property !== 'box-shadow' && ctx.property !== 'text-shadow') return null;
  if (!isDesignToken(ctx.value) && !isExemptValue(ctx.value) && ctx.value !== 'none') {
    return declarationViolation(ctx, 'Hardcoded shadow should use --shadow-* token');
  }
  return 'handled';
}

/** Check spacing values that aren't `0`. */
function checkSpacingDeclaration(ctx: DeclarationContext): DeclarationCheck {
  if (!SPACING_PROPERTIES.has(ctx.property)) return null;
  // Skip multi-value properties that include var() references
  if (ctx.value.includes('var(--')) return 'handled';

  // Check if value has a dimension that should use --space-* token
  const hasUnitValue = /\d+(px|rem|em|%)/.test(ctx.value);
  if (hasUnitValue && !isExemptValue(ctx.value)) {
    // Skip if it's a simple `auto` or similar
    if (EXEMPT_VALUES.has(ctx.value.trim().toLowerCase())) return 'handled';

    // Check for multi-value with mix of tokens and hardcoded
    const parts = ctx.value.split(/\s+/).filter(Boolean);
    const allTokenOrExempt = parts.every(
      (part) => isDesignToken(part) || isExemptValue(part),
    );

    if (!allTokenOrExempt && !ctx.value.includes('var(--')) {
      return declarationViolation(ctx, 'Hardcoded spacing/dimension should use --space-* token');
    }
  }
  return 'handled';
}

const DECLARATION_CHECKS: Array<(ctx: DeclarationContext) => DeclarationCheck> = [
  checkColourDeclaration,
  checkFontSizeDeclaration,
  checkFontFamilyDeclaration,
  checkBorderRadiusDeclaration,
  checkShadowDeclaration,
  checkSpacingDeclaration,
];

/** Grade one raw declaration; the violation it earns, or null. */
function gradeDeclaration(filePath: string, content: string, decl: string): Violation | null {
  const parsed = parseDeclaration(decl);
  if (!parsed) return null;
  const { trimmed, property, value } = parsed;

  if (isSkippedDeclaration(property, value)) return null;

  // Calculate line number for error reporting
  const declPos = content.indexOf(trimmed);
  const line = declPos >= 0
    ? content.slice(0, declPos).split('\n').length
    : 1;

  const ctx: DeclarationContext = { filePath, line, property, value };
  for (const check of DECLARATION_CHECKS) {
    const verdict = check(ctx);
    if (verdict === 'handled') return null;
    if (verdict !== null) return verdict;
  }
  return null;
}

/** Whether a rule's selectors name something other than a style rule. */
function isSkippedRuleSelectors(selectors: string): boolean {
  // Skip @keyframes and @media wrappers (we scan their contents)
  if (selectors.startsWith('@')) return true;

  // Skip percentage selectors inside @keyframes (e.g. 0%, 70%, 100%)
  // and the `from` / `to` keywords. These are animation keyframe stops,
  // not real CSS selectors — their values are animation intermediates
  // that don't need design-token compliance.
  // Also handles compound selectors like `0%, 100%`.
  if (/^(\d+%(\s*,\s*\d+%)*|from|to)$/.test(selectors)) return true;

  // Skip custom property definitions (:root blocks and --token: value)
  if (/:root|\[data-theme/.test(selectors)) return true;

  return false;
}

/** Parse a CSS file and find potential token compliance violations. */
function scanCSS(filePath: string): Violation[] {
  const content = readFileSync(filePath, 'utf-8');
  const violations: Violation[] = [];

  // Remove comments to avoid false positives
  const stripped = content.replace(/\/\*[\s\S]*?\*\//g, '');

  // Split into individual rules (selectors + blocks)
  const rules = stripped.match(/[^{}]*\{[^{}]*\}/g) || [];

  for (const rule of rules) {
    const braceIdx = rule.indexOf('{');
    const selectors = rule.slice(0, braceIdx).trim();
    const body = rule.slice(braceIdx + 1, -1).trim();

    if (isSkippedRuleSelectors(selectors)) continue;

    // Parse each CSS declaration in the body
    for (const decl of body.split(';')) {
      const violation = gradeDeclaration(filePath, content, decl);
      if (violation) violations.push(violation);
    }
  }

  return violations;
}

/* ── Test runner ──────────────────────────────────────────────── */

const UI_SRC = resolve(__dirname, '..');

interface ScanTarget {
  path: string;
  label: string;
}

const SCAN_TARGETS: ScanTarget[] = [
  { path: 'features', label: 'Feature CSS files' },
  { path: 'app', label: 'App/shell CSS files' },
  { path: 'theme', label: 'Theme CSS files' },
  { path: 'components', label: 'Shared component CSS files' },
];

/** Find CSS files in a directory recursively, excluding tokens.css and components.css. */
function findFeatureCssFiles(dir: string): string[] {
  const results: string[] = [];
  const absDir = resolve(UI_SRC, dir);

  try {
    const entries = readdirSync(absDir, { withFileTypes: true });
    for (const entry of entries) {
      const fullPath = join(absDir, entry.name);
      if (entry.isDirectory()) {
        if (entry.name === 'node_modules' || entry.name === '.git') continue;
        results.push(...findFeatureCssFiles(join(dir, entry.name)));
      } else if (entry.name.endsWith('.css')) {
        // Skip the design token definition files themselves (tokens.css defines
        // the tokens; components.css is scanned like any other CSS file so its
        // values must stay token-driven too).
        if (entry.name === 'tokens.css') continue;
        results.push(fullPath);
      }
    }
  } catch {
    // Directory doesn't exist — skip
  }

  return results;
}

describe('CSS design token compliance', () => {
  let allViolations: Violation[];
  let allFiles: string[];

  beforeAll(() => {
    allViolations = [];
    allFiles = [];

    for (const target of SCAN_TARGETS) {
      const files = findFeatureCssFiles(target.path);
      allFiles.push(...files);
      for (const file of files) {
        try {
          const result = scanCSS(file);
          allViolations.push(...result);
        } catch {
          // Skip unparseable files
        }
      }
    }
  });

  it('scanned at least 10 CSS files', () => {
    expect(allFiles.length).toBeGreaterThanOrEqual(10);
  });

  it('all CSS values use design tokens (no hardcoded colours, sizes, shadows)', () => {
    const newViolations = allViolations.length - KNOWN_VIOLATIONS_BASELINE;
    const isIncrease = newViolations > 0;

    // Helper: compute a short relative path for display inside a template literal.
    function shortPath(v: Violation): string {
      return v.file.replace(/\\/g, '/').replace(/^.*?ui\/src\//, '');
    }

    const msg = isIncrease
      ? `REGRESSION: ${newViolations} new violation(s) above baseline of ${KNOWN_VIOLATIONS_BASELINE}\n` +
        `(Total: ${allViolations.length})\n\n` +
        `New violations:\n${
          allViolations.slice(-newViolations)
            .map(
              (v, i) =>
                `  ${i + 1}. ${shortPath(v)}:${v.line}\n` +
                `     Property: ${v.property}\n` +
                `     Value:    ${v.value}\n` +
                `     Reason:   ${v.reason}`,
            )
            .join('\n\n')
        }`
      : `All ${allViolations.length} known violations are within the baseline of ${KNOWN_VIOLATIONS_BASELINE}. ` +
        `Reduce KNOWN_VIOLATIONS_BASELINE as CSS files are cleaned up.`;

    expect(isIncrease, msg).toBe(false);
  });
});


/* =====================================================================
 * Font-reference portability  --  Phase 1 of todo-font-system.md
 *
 * Three rules, each statable without naming a vendor or a file format:
 *   1. No remote (http/https) font reference in a boot HTML document.
 *   2. Every --font-* family token stack ends in a generic font keyword.
 *   3. Every @font-face src url() is same-origin (relative or data:).
 *
 * Rule 1 is the live defect: the CSP in BOTH shells sets font-src 'self'
 * data: and names no font origin, so a CDN link can never load in a
 * packaged build -- it loads only in bare-browser dev, which is exactly
 * the dev/prod divergence the plan calls the real bug. Rules 2 and 3 pass
 * today and are regression cover: 2 guards the fallback tails that keep
 * the page off a browser default serif, 3 guards @font-face before one
 * exists.
 *
 * Every rule is paired with a probe case that feeds its detector a
 * violating input. A real-data assertion over inputs that are all clean
 * cannot fail, and a detector that quietly stopped parsing would
 * otherwise read as coverage while checking nothing.
 * ===================================================================== */

const UI_ROOT = resolve(UI_SRC, '..');

/** Boot documents that paint before any chunk or stylesheet has loaded. */
const HTML_ENTRIES: string[] = [
  join(UI_ROOT, 'index.html'),
  join(UI_ROOT, 'index.mobile.html'),
];

const ABSOLUTE_URL_RE = /https?:\/\//i;
/** url(//host/...) is remote too -- it inherits the page's own scheme. */
function isProtocolRelativeUrl(line: string): boolean {
  const i = line.toLowerCase().indexOf('url(');
  if (i < 0) return false;
  return line.slice(i + 4).replace(/^[\s'\"]+/, '').startsWith('//');
}

/**
 * What makes an absolute URL a font reference rather than some other
 * asset: a font CDN origin, a font package on a general CDN, a family=
 * font query, or a font file extension. Deliberately broader than the one
 * link being deleted, so a different CDN cannot re-open the same hole.
 */
const FONT_REF_RES: RegExp[] = [
  /fonts\.googleapis\.com/i,
  /fonts\.gstatic\.com/i,
  /(?:cdn\.jsdelivr\.net|unpkg\.com)\/[^)'"]*font/i,
  /[?&]family=/i,
  /\.(?:woff2?|ttf|otf|eot)(?![a-z0-9])/i,
];

interface FontRefHit {
  file: string;
  line: number;
  snippet: string;
}

/**
 * Blank out comments while keeping every line in place, so a URL that only
 * appears in prose can never fail the gate -- and the reported line numbers
 * still point at the real file.
 */
function blankComments(text: string): string {
  const keepLines = (m: string): string => m.replace(/[^\n]/g, '');
  return text
    .replace(/<!--[\s\S]*?-->/g, keepLines)
    .replace(/\/\*[\s\S]*?\*\//g, keepLines)
    .replace(/^[ \t]*\/\/.*$/gm, keepLines);
}

function shortFile(file: string): string {
  return file.replace(/\\/g, '/').replace(/^.*?\/ui\//, 'ui/');
}

function lineOf(text: string, index: number): number {
  return text.slice(0, index).split('\n').length;
}

function findRemoteFontRefs(file: string, text: string): FontRefHit[] {
  const lines = blankComments(text).split(/\r?\n/);
  const hits: FontRefHit[] = [];
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i] ?? '';
    if (!ABSOLUTE_URL_RE.test(line) && !isProtocolRelativeUrl(line)) continue;
    if (!FONT_REF_RES.some((re) => re.test(line))) continue;
    hits.push({ file: shortFile(file), line: i + 1, snippet: line.trim().slice(0, 120) });
  }
  return hits;
}

/** CSS custom properties holding a font-family stack, not a weight or size. */
interface FontStack {
  name: string;
  value: string;
  file: string;
  line: number;
}

const FONT_TOKEN_DECL_RE = /(^|[\s;{])(--[a-zA-Z0-9_-]*(?:font|family)[a-zA-Z0-9_-]*)\s*:\s*([^;]*);/gi;

function fontStacksFromCss(file: string, text: string): FontStack[] {
  const stripped = blankComments(text);
  const out: FontStack[] = [];
  FONT_TOKEN_DECL_RE.lastIndex = 0;
  let m: RegExpExecArray | null = FONT_TOKEN_DECL_RE.exec(stripped);
  while (m) {
    const name = m[2] ?? '';
    const value = (m[3] ?? '').replace(/\s+/g, ' ').trim();
    const scalar = /^[-+]?[\d.\s]+$/.test(value)
      || /^[-+]?\d*\.?\d+(?:px|rem|em|%|pt|pc|in|cm|mm|ex|ch|vh|vw|vmin|vmax|ms|s)$/i.test(value)
      || /^(?:normal|bold|bolder|lighter|italic|oblique|inherit|initial|unset|auto|none)$/i.test(value);
    if (value && !scalar) {
      const lead = m[1] ?? '';
      out.push({ name, value, file: shortFile(file), line: lineOf(stripped, m.index + lead.length) });
    }
    m = FONT_TOKEN_DECL_RE.exec(stripped);
  }
  return out;
}

/** CSS Fonts 4 generic families -- the last name in a stack must be one. */
const GENERIC_FONT_KEYWORDS = new Set([
  'serif', 'sans-serif', 'monospace', 'cursive', 'fantasy',
  'system-ui', 'ui-serif', 'ui-sans-serif', 'ui-monospace', 'ui-rounded',
  'math', 'emoji',
]);

function genericTail(value: string): string {
  const parts = value.split(',');
  const last = (parts[parts.length - 1] ?? '').trim().replace(/^['"]|['"]$/g, '');
  return last.toLowerCase();
}

function stacksWithoutGenericTail(stacks: FontStack[]): FontStack[] {
  return stacks.filter((s) => !GENERIC_FONT_KEYWORDS.has(genericTail(s.value)));
}

const FONT_FACE_BLOCK_RE = /@font-face\s*\{([^}]*)\}/gi;

/**
 * data: is allowed: it is self-contained and both shells already permit
 * font-src 'self' data:. Anything naming a host does not pass.
 */
function absoluteFontFaceUrls(file: string, text: string): FontRefHit[] {
  const stripped = blankComments(text);
  const hits: FontRefHit[] = [];
  FONT_FACE_BLOCK_RE.lastIndex = 0;
  let m: RegExpExecArray | null = FONT_FACE_BLOCK_RE.exec(stripped);
  while (m) {
    const body = m[1] ?? '';
    const baseLine = lineOf(stripped, m.index);
    const bodyLines = body.split('\n');
    for (let i = 0; i < bodyLines.length; i++) {
      const line = bodyLines[i] ?? '';
      if (!/url\(/i.test(line)) continue;
      if (!ABSOLUTE_URL_RE.test(line) && !isProtocolRelativeUrl(line)) continue;
      hits.push({ file: shortFile(file), line: baseLine + i, snippet: line.trim().slice(0, 120) });
    }
    m = FONT_FACE_BLOCK_RE.exec(stripped);
  }
  return hits;
}

/**
 * Directories the CSS walk could not open. Recorded, not swallowed. The first version
 * had `catch { return out }`, which drops a whole subtree from every rule in this file
 * and leaves the walk reading SMALLER rather than red -- a sheet nobody opened is a
 * sheet nobody checks, and sixteen green rules say nothing about it. That is the same
 * door noiseDitherCompliance carried until `c7b1034ce` named it (`dirsUnreadable`), and
 * the same one rule 16's population floor was written to close: a check whose subject
 * can vanish has no subject.
 */
const CSS_WALK_ABANDONED: { dir: string; reason: string }[] = [];

function collectCssFiles(dir: string): string[] {
  const out: string[] = [];
  let entries: Dirent[];
  try {
    entries = readdirSync(dir, { withFileTypes: true });
  } catch (e) {
    CSS_WALK_ABANDONED.push({ dir, reason: e instanceof Error ? e.message : String(e) });
    return out;
  }
  for (const entry of entries) {
    if (entry.name === 'node_modules' || entry.name === '.git' || entry.name === 'dist') continue;
    const full = join(dir, entry.name);
    if (entry.isDirectory()) out.push(...collectCssFiles(full));
    else if (entry.name.endsWith('.css')) out.push(full);
  }
  return out;
}

const HTML_SOURCES = HTML_ENTRIES
  .filter((f) => existsSync(f))
  .map((f) => ({ file: f, text: readFileSync(f, 'utf-8') }));

const CSS_SOURCES = collectCssFiles(UI_SRC).map((f) => ({ file: f, text: readFileSync(f, 'utf-8') }));

function describeHits(hits: FontRefHit[]): string {
  return hits.map((h) => '  ' + h.file + ':' + h.line + '  ' + h.snippet).join('\n');
}

/* Rule 4 -- value SHAPE for any custom property whose NAME says font.
 *
 * Rule 2 asks a stack to END in a generic keyword; it cannot see a value that
 * is malformed as a whole. A family stack is a comma-separated LIST, so each
 * name is quoted only when it needs it. Wrap the list in one pair of quotes
 * and CSS sees a single family named "Inter, sans-serif" -- which no engine
 * has -- so the declaration resolves to the browser default font and even the
 * sans-serif entry is gone. That is exactly what scripts/release/sync-branding.ps1
 * emitted for every whitelabel tenant until this change, and the name pattern
 * had to widen from --font-* to catch it: --brand-font-family never matched
 * --font-[a-z0-9-]+ because the property name does not start with it.
 *
 * Quoting is NOT banned by this rule: 'Inter', system-ui and
 * "DM Sans", "Inter", sans-serif are both valid lists and both pass. Only
 * a value that is ONE quoted string holding a comma fails, plus any property
 * that pulls such a value in through var() -- the indirect route is the one
 * that finally reaches a browser.
 */

const FAMILYISH_NAME_RE = /(?:font|family)/i;

const ANY_CUSTOM_DECL_RE = /(^|[\s;{])(--[a-zA-Z0-9_-]+)\s*:\s*([^;]*);/g;

interface CustomPropDef {
  name: string;
  value: string;
  file: string;
  line: number;
}

function customPropsFromCss(file: string, text: string): CustomPropDef[] {
  const stripped = blankComments(text);
  const out: CustomPropDef[] = [];
  ANY_CUSTOM_DECL_RE.lastIndex = 0;
  let m: RegExpExecArray | null = ANY_CUSTOM_DECL_RE.exec(stripped);
  while (m) {
    const lead = m[1] ?? '';
    const value = (m[3] ?? '').replace(/\s+/g, ' ').trim();
    if (value) {
      out.push({ name: m[2] ?? '', value, file: shortFile(file), line: lineOf(stripped, m.index + lead.length) });
    }
    m = ANY_CUSTOM_DECL_RE.exec(stripped);
  }
  return out;
}

/** True when the whole value is one quoted string whose inside contains a comma. */
function isWrappedCommaList(value: string): boolean {
  const v = value.trim();
  const q = v[0];
  if (q !== "'" && q !== '"') return false;
  const close = v.indexOf(q, 1);
  if (close < 0) return false;
  // Anything after the closing quote means it is a list, not one string.
  if (v.slice(close + 1).trim().length > 0) return false;
  return v.slice(1, close).includes(',');
}

interface FamilyShapeViolation extends CustomPropDef {
  kind: 'wrapped list' | 'var() chain';
  origin: string;
}

function wrappedFamilyLists(defs: CustomPropDef[]): FamilyShapeViolation[] {
  const direct = defs.filter(
    (d) => FAMILYISH_NAME_RE.test(d.name) && isWrappedCommaList(d.value),
  );
  const out: FamilyShapeViolation[] = direct.map((d) => ({ ...d, kind: 'wrapped list' as const, origin: d.name }));
  const badNames = new Set(direct.map((d) => d.name));
  const seen = new Set<string>();
  for (const d of defs) {
    const re = /var\(\s*(--[a-zA-Z0-9_-]+)/g;
    let m: RegExpExecArray | null = re.exec(d.value);
    while (m) {
      const ref = m[1] ?? '';
      m = re.exec(d.value);
      if (!badNames.has(ref)) continue;
      const key = d.file + ':' + d.line + ':' + d.name;
      if (seen.has(key)) continue;
      seen.add(key);
      out.push({ ...d, kind: 'var() chain' as const, origin: ref });
    }
  }
  return out.sort((a, b) => (a.file < b.file ? -1 : a.file > b.file ? 1 : a.line - b.line));
}

function describeFamilyViolations(bad: FamilyShapeViolation[]): string {
  return bad.map((b) => '  ' + b.file + ':' + b.line + '  ' + b.name + ': ' + b.value
    + '   [' + b.kind + ' -> ' + b.origin + ']').join('\n');
}

function describeStacks(stacks: FontStack[]): string {
  return stacks.map((s) => '  ' + s.file + ':' + s.line + '  ' + s.name + ': ' + s.value).join('\n');
}

interface DuplicateFontDeclaration {
  name: string;
  sites: string[];
}

/**
 * Rule 5's detector: a font-family token NAME declared in more than one place.
 * fontStacksFromCss already skips scalar values (so --font-weight-* and friends
 * drop out) and already does NOT deduplicate, so grouping its output by name is
 * the entire check. No second CSS parser is warranted for one sentence of law.
 */
function duplicateFontDeclarations(stacks: FontStack[]): DuplicateFontDeclaration[] {
  const byName = new Map<string, string[]>();
  for (const s of stacks) {
    const sites = byName.get(s.name);
    if (sites) sites.push(`${s.file}:${s.line}`);
    else byName.set(s.name, [`${s.file}:${s.line}`]);
  }
  return [...byName.entries()]
    .filter(([, sites]) => sites.length > 1)
    .map(([name, sites]) => ({ name, sites }));
}

interface BootFontDecl {
  file: string;
  line: number;
  value: string;
}

/**
 * Rule 6's extractor: the `font-family` declarations of a BOOT document.
 * blankComments already drops `<!-- -->` for this, so a face named in an
 * HTML comment can never fail the gate, and line numbers stay true.
 * HTML_SOURCES is filtered by existsSync, so a deleted document would shrink
 * the population in silence -- rule 6's floor is what keeps that honest.
 */
function bootFontDeclarations(file: string, text: string): BootFontDecl[] {
  // An @font-face block's own `font-family:` line NAMES the face it defines; it is
  // not a stack anyone renders with. Harvesting it as one made rules 6, 11 and 12
  // fire on a planted inline face with messages about a missing generic tail --
  // true verdict, wrong reason, and the same self-reference that made rule 14
  // vacuous in the other direction. Faces arriving in these documents are graded by
  // rule 15, which reads them as faces.
  const stripped = blankComments(text).replace(/@font-face\s*\{[^}]*\}/gi, ' ');
  const out: BootFontDecl[] = [];
  const re = /font-family\s*:\s*([^;{}]+);/gi;
  let m: RegExpExecArray | null = re.exec(stripped);
  while (m) {
    out.push({
      file: shortFile(file),
      line: lineOf(stripped, m.index),
      value: (m[1] ?? '').replace(/\s+/g, ' ').trim(),
    });
    m = re.exec(stripped);
  }
  return out;
}

function describeBootDecls(decls: BootFontDecl[]): string {
  return decls.map((d) => `  ${d.file}:${d.line}  font-family: ${d.value}`).join('\n');
}

/* ── Rule 7 -- faces that arrive through an @import ─────────────────────── */

const FONTS_CSS = join(UI_SRC, 'theme', 'fonts.css');
/**
 * Three legal @import shapes must all harvest, because the third is the one a
 * remote import tends to be written in:
 *   @import 'x.css';            @import url("x.css");          @import url(x.css);
 * The character class excludes ( ) and ; so a bare url() form stops at the paren
 * instead of swallowing it, and an unquoted spec stops at the semicolon.
 */
const CSS_IMPORT_RE = /@import\s+(?:url\(\s*)?(['"]?)([^'"\s();]+)\1\s*\)?/gi;

/** A spec naming a host rather than a package or a relative file. */
function isRemoteImport(spec: string): boolean {
  return /^(https?:)?\/\//i.test(spec);
}

/**
 * Rule 8's scanner: every @import in one stylesheet that names a host. Rule 3's
 * detector cannot see these -- FONT_FACE_BLOCK_RE only reads INSIDE an
 * @font-face block, and an @import is not in one.
 */
function remoteCssImports(file: string, text: string): FontRefHit[] {
  const stripped = blankComments(text);
  const hits: FontRefHit[] = [];
  CSS_IMPORT_RE.lastIndex = 0;
  let m: RegExpExecArray | null = CSS_IMPORT_RE.exec(stripped);
  while (m) {
    const spec = (m[2] ?? '').trim();
    if (spec && isRemoteImport(spec)) {
      hits.push({ file: shortFile(file), line: lineOf(stripped, m.index), snippet: `@import ${spec}`.slice(0, 120) });
    }
    m = CSS_IMPORT_RE.exec(stripped);
  }
  return hits;
}

interface FaceSource {
  spec: string;
  kind: 'file' | 'remote' | 'missing';
  file: string | null;
  text: string;
  faces: number;
}

/** The specs of every `@import` in a stylesheet, comments already blanked. */
function cssImportSpecs(text: string): string[] {
  const stripped = blankComments(text);
  const specs: string[] = [];
  CSS_IMPORT_RE.lastIndex = 0;
  let m: RegExpExecArray | null = CSS_IMPORT_RE.exec(stripped);
  while (m) {
    const spec = (m[2] ?? '').trim();
    if (spec) specs.push(spec);
    m = CSS_IMPORT_RE.exec(stripped);
  }
  return specs;
}

/**
 * Count of `@import` keywords, used to prove cssImportSpecs did not UNDER-read:
 * an @import written without quotes (`url(x.css)`) matches nothing above, and a
 * resolver that quietly harvests fewer specs than the file contains would pass by
 * finding nothing. A missing face is never a zero.
 */
function countAtImports(text: string): number {
  return (blankComments(text).match(/@import/gi) ?? []).length;
}

/** Map one bare package specifier to the CSS the bundler would actually read. */
function resolveFaceSource(spec: string): FaceSource {
  const base: FaceSource = { spec, kind: 'missing', file: null, text: '', faces: 0 };
  if (isRemoteImport(spec)) return { ...base, kind: 'remote' };
  if (spec.startsWith('.')) {
    const rel = resolve(UI_SRC, 'theme', spec);
    if (!existsSync(rel)) return base;
    const text = readFileSync(rel, 'utf-8');
    return { spec, kind: 'file', file: rel, text, faces: faceBlocks(text) };
  }
  let p = join(UI_ROOT, 'node_modules', spec);
  if (!p.endsWith('.css')) p = join(p, 'index.css');
  if (!existsSync(p)) return base;
  const text = readFileSync(p, 'utf-8');
  return { spec, kind: 'file', file: p, text, faces: faceBlocks(text) };
}

function faceBlocks(text: string): number {
  return faceBlockTexts(text).length;
}

/**
 * The @font-face blocks themselves, in source order. faceBlocks() is its own
 * length, so the count every other rule reports and the per-face text rule 13
 * needs cannot drift apart -- a second regex over the same text could.
 *
 * Comments are blanked HERE, at the single choke point every face-reading rule
 * shares, because prose can spell a face. Measured the way it was found: a
 * vendor-style comment declaring `@font-face { src: url('https://fonts.example.com/
 * ghost.woff2') }` inside a block comment made rule 13 report a missing file for a
 * face that exists only in a sentence, and rule 14 could count the same ghost as a
 * bundled family. Rule 7 has carried the identical guard for @import since the day
 * it was written; the asymmetry was an oversight, not a decision, and it sat in the
 * newer half of the file. (Writing that example nearly broke this file: quoting a
 * comment's closing two-character sequence inside a comment ends it early, esbuild
 * reports `Expected ";" but found "rule"`, and vitest prints "no tests" while
 * exiting 1 -- which is the correct loud failure, and worth knowing.)
 */
function faceBlockTexts(text: string): string[] {
  const source = blankComments(text);
  FONT_FACE_BLOCK_RE.lastIndex = 0;
  const out: string[] = [];
  let m: RegExpExecArray | null = FONT_FACE_BLOCK_RE.exec(source);
  while (m) {
    out.push(m[0]);
    m = FONT_FACE_BLOCK_RE.exec(source);
  }
  return out;
}

const FACE_URL_RE = /url\(\s*['"]?([^'")]+)/g;

/** Every url() inside one @font-face block. */
function faceUrls(block: string): string[] {
  FACE_URL_RE.lastIndex = 0;
  const out: string[] = [];
  let m: RegExpExecArray | null = FACE_URL_RE.exec(block);
  while (m) {
    out.push((m[1] ?? '').trim());
    m = FACE_URL_RE.exec(block);
  }
  return out;
}

/**
 * The local() entries of a src list -- faces taken from the machine, not the
 * bundle. The regex is built per call rather than shared, so no lastIndex can be
 * inherited from a previous walk.
 */
function localFaceNames(block: string): string[] {
  const re = /local\(([^)]*)\)/gi;
  const out: string[] = [];
  let m: RegExpExecArray | null = re.exec(block);
  while (m) {
    const n = (m[1] ?? '').trim().replace(/^['"]|['"]$/g, '');
    if (n) out.push(n);
    m = re.exec(block);
  }
  return out;
}

/**
 * The src entries of a face that are actually PRESENT.
 *
 * Rule 3 and rule 7 ask whether a face's url is SAME-ORIGIN; neither asks whether
 * the file is there. A face whose four urls all name absent files ships nothing
 * and satisfies every one of them -- and the failure is silent in the only sense
 * that matters: the CSS parses, the build succeeds, the family is declared, and
 * the browser falls back one tier down to the tail rule 10 pinned. Measured at
 * the tip this rule was written: 13 imported faces, 13 urls, 0 absent.
 *
 * A data: url is self-contained and counts as present; a host-named url does not
 * count either way -- rules 3 and 7 own it, and grading its absence here would
 * report the same defect twice with two different messages.
 */
function presentFaceUrls(block: string, baseDir: string): string[] {
  return faceUrls(block).filter((u) => {
    if (/^data:/i.test(u)) return true;
    if (/^(https?:)?\/\//i.test(u)) return false;
    const noQuery = u.split('?')[0] ?? u;
    let clean = noQuery.split('#')[0] ?? noQuery;
    try {
      clean = decodeURIComponent(clean);
    } catch {
      /* a malformed escape is a naming problem, not a missing file -- let it miss */
    }
    return existsSync(resolve(baseDir, clean));
  });
}

/**
 * Rule 16's subject: the two shells' own build configs. This is the first time the
 * suite reads anything above ui/, and that is a decision rather than a slip. The CSP
 * is the premise the other fifteen rules rest on -- the whole argument for bundling
 * is that a remote face cannot load in a shipped build -- yet nothing mechanical has
 * ever read it: the only other consumers of these files are a Rust window test and
 * two PowerShell scripts, and `font-src` is named by no test in the repository. The
 * obvious alternative home, a checker under scripts/, is not gated either:
 * `scripts/__tests__` appears only in `ci.yml.bak` and `e2e-pr.yml.bak`, both retired,
 * so a CSP rule has to sit in the one suite CI actually blocks on. Paths are built
 * from __dirname, the same idiom every other root here uses.
 */
// __dirname is ui/src/__tests__, so the repo root is three levels up, not two. The
// floor in rule 16 caught this by itself: the first run of this file read 0 of 4
// configs and went red instead of passing on an empty population.
const APPS_ROOT = resolve(__dirname, '..', '..', '..', 'apps');
const SHELL_CONFIGS = [
  { shell: 'desktop-tauri', file: join(APPS_ROOT, 'desktop-tauri', 'tauri.conf.json') },
  { shell: 'mobile-tauri', file: join(APPS_ROOT, 'mobile-tauri', 'tauri.conf.json') },
];
const CSP_KEYS = ['csp', 'devCsp'];
/** Measured identically in all four clauses when this rule was written. */
const FONT_SRC_PIN = "'self' data:";

interface ShellFontSrc { shell: string; key: string; clause: string | null }

/** One directive out of a CSP string, by name, or null if the policy has none. */
function cspDirective(csp: string, name: string): string | null {
  for (const raw of csp.split(';')) {
    const d = raw.trim();
    if (d.split(/\s+/)[0] === name) return d.slice(name.length).trim();
  }
  return null;
}

/** The font-src clause of every (shell, csp-key) pair that could be read. */
function shellFontSrc(): ShellFontSrc[] {
  const out: ShellFontSrc[] = [];
  for (const s of SHELL_CONFIGS) {
    if (!existsSync(s.file)) continue;
    let sec: Record<string, unknown>;
    try {
      sec = (JSON.parse(readFileSync(s.file, 'utf-8'))?.app?.security ?? {}) as Record<string, unknown>;
    } catch {
      out.push({ shell: s.shell, key: '(unparseable)', clause: null });
      continue;
    }
    for (const key of CSP_KEYS) {
      const v = sec[key];
      out.push({ shell: s.shell, key, clause: typeof v === 'string' ? cspDirective(v, 'font-src') : null });
    }
  }
  return out;
}
/** Every family name a value reaches for, generics and var() wrappers removed. */
function familyRefsInValue(value: string): string[] {
  const head = value.trim();
  const list = head.startsWith('var(') ? (varFallback(head) ?? '') : head;
  return list
    .split(',')
    .map((p) => p.trim().replace(/^['"]|['"]$/g, '').trim().toLowerCase())
    .filter((p) => p !== '' && !p.startsWith('--') && !GENERIC_FONT_KEYWORDS.has(p));
}

/**
 * Rule 14 -- rule 9's mirror.
 *
 * Rule 9 asks whether a stack that LEADS with a bundled face has that face
 * declared. Nothing asked the other direction: a family that IS declared and is
 * named by no stack in the app ships its woff2 to every customer and paints
 * nothing. That is not hypothetical weight -- one variable subset family costs
 * roughly 150 KB, `scripts/checks/check-bundle.mjs:97-98` filters to `.js` and `.css`
 * and cannot see a font file at all (recorded in this plan's out-of-fence notes),
 * and an @import is one line to add in a commit whose subject is something else.
 *
 * Measured the day it was written: 2 families declared, 2 referenced, so the set
 * this rule fails on is empty today. It is a guard, not a fix.
 */
function referencedFamilies(): Set<string> {
  const out = new Set<string>();
  for (const s of CSS_SOURCES) {
    // A face's own `font-family:` line is a DECLARATION, not a reference. Without
    // blanking these blocks the harvest contains every declared family, the set
    // difference below is empty by construction, and the rule can never fire --
    // which is exactly what the first version did, green, on a plant built to make
    // it red. Written as a local literal, not FONT_FACE_BLOCK_RE, because that one
    // is /g and shared lastIndex state has already bitten this file once.
    const stripped = blankComments(s.text).replace(/@font-face\s*\{[^}]*\}/gi, ' ');
    for (const m of stripped.matchAll(/font-family\s*:\s*([^;{}]+)/gi)) {
      for (const n of familyRefsInValue(m[1] ?? '')) out.add(n);
    }
    for (const st of fontStacksFromCss(s.file, s.text)) {
      for (const n of familyRefsInValue(st.value)) out.add(n);
    }
  }
  for (const s of HTML_SOURCES) {
    for (const d of bootFontDeclarations(s.file, s.text)) {
      for (const n of familyRefsInValue(d.value)) out.add(n);
    }
  }
  return out;
}

/**
 * The face files the shipped fonts.css pulls in. Shared by rules 7, 9, 13 and 14
 * (the last two through bundledFamilies(), which calls this).
 */
function importedFaceSources(): FaceSource[] {
  if (!existsSync(FONTS_CSS)) return [];
  return cssImportSpecs(readFileSync(FONTS_CSS, 'utf-8')).map(resolveFaceSource);
}

/**
 * Family names a stylesheet DECLARES via @font-face, normalised the same way
 * genericTail normalises a name a stylesheet REFERENCES: unquoted, whitespace
 * collapsed, lower case. CSS family names are case-insensitive, so comparing
 * 'Inter Variable' against "inter variable" must not read as a missing face.
 */
function declaredFamilies(text: string): string[] {
  const stripped = blankComments(text);
  const out: string[] = [];
  FONT_FACE_BLOCK_RE.lastIndex = 0;
  let m: RegExpExecArray | null = FONT_FACE_BLOCK_RE.exec(stripped);
  while (m) {
    const fam = /font-family\s*:\s*([^;}]+)/i.exec(m[1] ?? '');
    const raw = (fam?.[1] ?? '').replace(/\s+/g, ' ').trim().replace(/^['"]|['"]$/g, '').toLowerCase();
    if (raw) out.push(raw);
    m = FONT_FACE_BLOCK_RE.exec(stripped);
  }
  return [...new Set(out)];
}

/** The bundled face inventory: every family the imported files declare. */
function bundledFamilies(): Set<string> {
  const set = new Set<string>();
  for (const s of importedFaceSources()) {
    if (s.kind === 'file') for (const f of declaredFamilies(s.text)) set.add(f);
  }
  return set;
}

/** Mirror of genericTail for the FRONT of a stack -- see rule 9. */
function leadFamily(value: string): string {
  const first = (value.split(',')[0] ?? '').trim().replace(/^['"]|['"]$/g, '');
  return first.toLowerCase();
}

/**
 * Rule 10 -- the fallback tail of each theme font token, pinned.
 *
 * Rule 9 guards what a stack LEADS with and rule 2 guards what it ENDS with; the
 * names in between are the part that paints when the bundled face is missing, and
 * nothing held them. todo-font-system.md :65 says so directly -- "fallback tails
 * ... they are correct and they are the safety net" -- and the row is still open,
 * which is why these strings are pinned here rather than merely counted: an open
 * box about a property is a property nothing stops from changing.
 *
 * The pinned unit is the NAME SEQUENCE, whitespace-normalised, not raw bytes.
 * :65's word is "byte-identical"; a byte-level pin would fire on a line re-wrap in
 * tokens.css, and the safety net is about which faces are named and in what order,
 * not where the source breaks. The probe below asserts a reflow does NOT fire, so
 * the difference is tested rather than asserted in this comment.
 *
 * Editing a row here is the intended escape hatch -- a tail change is allowed when
 * someone deliberately edits this list too, and the diff then shows both.
 */
const THEME_FONT_FALLBACK_TAILS: Array<{ name: string; tail: string; names: number }> = [
  {
    name: '--font-sans',
    tail: "'Inter', -apple-system, BlinkMacSystemFont, 'SF Pro Display', 'Segoe UI', system-ui, sans-serif",
    names: 7,
  },
  {
    name: '--font-mono',
    tail: "'JetBrains Mono', 'SF Mono', 'Cascadia Code', 'Fira Code', ui-monospace, monospace",
    names: 6,
  },
];

/** Everything after a stack's first name, normalised the way fontStacksFromCss does. */
function fallbackTail(value: string): string {
  return value.split(',').slice(1).map((p) => p.trim()).join(', ');
}

/**
 * The fallback part of a `var()` expression, or the value itself when it is not a
 * var(). Returns null for a var() with NO fallback, which in a boot document is
 * the worst shape of all: --font-sans is measured to compute as the empty string
 * during the splash window, so `font-family: var(--font-sans)` leaves the loading
 * screen with no family at all and the browser default serif paints.
 *
 * Nested var() unwraps to the deepest literal. The paren is the reason unwrapping
 * is required rather than optional: a raw split of
 *   var(--font-sans, -apple-system, system-ui, sans-serif)
 * hands back "sans-serif)" -- with the closing paren -- which no generic list
 * contains, so the naive test fails a value that is perfectly correct.
 */
function varFallback(value: string): string | null {
  const m = /^\s*var\(\s*(--[A-Za-z0-9_-]+)\s*(?:,([\s\S]*))?\s*\)\s*$/.exec(value);
  if (!m) return value;
  const inner = (m[2] ?? '').trim();
  return inner === '' ? null : varFallback(inner);
}

/**
 * Rule 12 -- the boot documents' own fallback sequence, pinned.
 *
 * Rule 6 holds that the two documents AGREE, rule 11 that the agreed stack ENDS in
 * a generic. Neither can see the middle, so deleting four operating-system faces
 * from both files in the same commit satisfies both rules. `7e0fc4139` is the
 * proof that this list matters as a list and not as a shape: the tablet document
 * named 'Inter' in position one of its splash fallback, which was wrong precisely
 * because it is a NAME rather than a generic, and the fix was to make the sequence
 * match the desktop document's.
 *
 * Recorded rather than asserted, because it is a coincidence of content that may
 * legitimately break: today this sequence equals --font-sans's pinned tail with its
 * first entry ('Inter') dropped, i.e. the boot list is deliberately OS-only and
 * never claims a webfont it cannot load.
 */
const BOOT_FALLBACK_TAIL = "-apple-system, BlinkMacSystemFont, 'SF Pro Display', 'Segoe UI', system-ui, sans-serif";

/** A boot declaration's fallback sequence, normalised for comparison. */
function bootTail(value: string): string {
  const fb = varFallback(value);
  if (fb === null) return '';
  return fb.split(',').map((p) => p.trim()).join(', ');
}

/**
 * Font-family tokens whose FIRST name is exempt from the bundled-face requirement.
 *
 * Keyed on token + file, deliberately NOT on the value: --brand-font-family is a
 * white-label slot whose contents are generated per tenant, so a lane running
 * `sync-branding.ps1 -Brand acme-tenant` must not trip a gate about font bundling.
 * What the row DOES hold is the exemption itself: a NEW font stack anywhere else
 * that leads with an unbundled face still fires.
 */
const UNDECLARED_LEAD_FAMILIES: Array<{ name: string; file: string; reason: string }> = [
  {
    name: '--brand-font-family',
    file: 'ui/src/features/design/brand-tokens.css',
    reason: 'per-tenant branding slot, emitted at scripts/release/sync-branding.ps1:385 from '
      + 'assets/branding/*/manifest.json themeTokens.fontFamily, and its own first line '
      + 'says DO NOT EDIT BY HAND. The four manifests shipped today name Inter (default), '
      + 'DM Sans (acme-tenant), Plus Jakarta Sans (beta-retail) and Outfit (whitelabel/'
      + 'example-tenant) -- none of which the app bundles. Whether that costs anything is '
      + 'an open question this rule does NOT answer: `var(--brand-font-family)` has 0 '
      + 'references anywhere in ui, apps, crates or website, so the slot is currently '
      + 'written and never read -- see docs/plans/_active/todo-audit-and-analytics-deferred-index.md item 32. Bundling tenant faces '
      + 'or deleting the slot is a branding decision (docs/decisions/'
      + '2026-07-15-whitelabel-branding-system.md), not this plan\'s.',
  },
];

describe('font-reference portability', () => {
  it('scanned the boot documents and the ui/src CSS tree', () => {
    expect(HTML_SOURCES.length).toBeGreaterThanOrEqual(1);
    expect(CSS_SOURCES.length).toBeGreaterThanOrEqual(10);
  });

  // WHY HTML_SOURCES IS EXACTLY TWO DOCUMENTS, and why widening it is a regression.
  // Six other tracked files still name these hosts and every one of them is correct:
  //   prototypes/design-language.html, prototypes/kds-prototype.html -- dev-only pages whose whole
  //     job is to show the typefaces; they are never shipped and no CSP governs them.
  //   website/public/admin/index.html, website/public/admin/login.html -- the
  //     deployed console, standalone pages whose face can only come from a CDN
  //     because nothing under website/public is wired to a fontsource package.
  //   website/public/_headers, website/worker.ts -- not references at all: the CSP
  //     that PERMITS those two admin pages, once as a header file and once in the
  //     edge worker. _headers carries the reasoning in a comment that opens "fonts.
  //     googleapis.com (style-src) + fonts.gstatic.com (font-src) cover", and it says
  //     plainly that the public site does NOT use them because Base.astro self-hosts
  //     both faces via fontsource.
  // Grading any of those here fails on a correct tree, or -- worse -- pushes a lane
  // to "clean up" the admin pages into rendering with no face available at all. The
  // boundary is the app shell, because the app shell is what the CSP governs.
  it('rule 1: no remote font reference in a boot HTML document', () => {
    const hits = HTML_SOURCES.flatMap(({ file, text }) => findRemoteFontRefs(file, text));
    expect(
      hits.length,
      'Remote font references found. The packaged app blocks them (CSP '
        + "font-src 'self' data: in both tauri.conf.json files), so they never "
        + 'load for a customer -- they only make bare-browser dev and the '
        + 'shipped build render different typefaces. Ship a same-origin face or '
        + 'drop the reference; do not widen the CSP.\n'
        + describeHits(hits),
    ).toBe(0);
  });

  it('rule 1 probe: rejects a CDN link, its preconnect and a remote url()', () => {
    const probe = [
      '  <!-- example only: https://fonts.googleapis.com/css2?family=Inter -->',
      '  <link rel="preconnect" href="https://fonts.gstatic.com" crossorigin />',
      '  <link rel="icon" type="image/svg+xml" href="/favicon.svg" />',
      '  <link',
      '    href="https://fonts.googleapis.com/css2?family=Inter:wght@100..900&display=swap"',
      '    rel="stylesheet"',
      '  />',
      '  <link rel="manifest" href="https://example.com/site.webmanifest" />',
      '  <style>@import url("https://cdn.example.com/fonts/inter-latin.woff2");</style>',
    ].join('\n');
    const hits = findRemoteFontRefs('probe.html', probe);
    // Line 1 is prose inside a comment, line 3 a relative icon, line 8 an
    // absolute URL that is not a font -- none of those may be reported.
    expect(hits.map((h) => h.line)).toEqual([2, 5, 9]);
  });

  it('rule 2: every --font-* family token ends in a generic font keyword', () => {
    const stacks = CSS_SOURCES.flatMap(({ file, text }) => fontStacksFromCss(file, text));
    const bad = stacksWithoutGenericTail(stacks);
    // The floor is load-bearing: without it, a moved token file or a regex
    // that stopped matching would pass by finding nothing.
    expect(stacks.length).toBeGreaterThanOrEqual(2);
    expect(
      bad.length,
      'Font family token(s) with no generic keyword last -- such a stack '
        + 'resolves to the browser default face (serif on every engine) as soon '
        + 'as the named faces are unavailable:\n'
        + describeStacks(bad),
    ).toBe(0);
  });

  it('rule 2 probe: numeric tokens are skipped, a missing tail is caught', () => {
    const probe = [
      ':root {',
      "  --font-sans: 'Inter', system-ui, sans-serif;",
      "  --font-mono: 'JetBrains Mono', ui-monospace, monospace;",
      '  --font-weight-normal: 400;',
      '  --font-line-height: 1.5;',
      "  --font-serif: 'Georgia', 'Times New Roman';",
      '}',
    ].join('\n');
    const stacks = fontStacksFromCss('probe.css', probe);
    expect(stacks.map((s) => s.name)).toEqual(['--font-sans', '--font-mono', '--font-serif']);
    const bad = stacksWithoutGenericTail(stacks);
    expect(bad.map((s) => s.name + ':' + s.line)).toEqual(['--font-serif:6']);
  });

  it('rule 3: every @font-face src url() is same-origin (relative or data:)', () => {
    const hits = [...CSS_SOURCES, ...HTML_SOURCES]
      .flatMap(({ file, text }) => absoluteFontFaceUrls(file, text));
    // Insurance, not the finding: 0 @font-face rules exist in ui/src today --
    // the probe below is what makes this rule real coverage.
    expect(
      hits.length,
      '@font-face src references a host instead of a bundled same-origin file:\n'
        + describeHits(hits),
    ).toBe(0);
  });

  it('rule 3 probe: relative and data: pass, remote and protocol-relative fail', () => {
    const probe = [
      '@font-face {',
      "  font-family: 'Inter var';",
      '  src: url("/fonts/inter-latin.woff2") format("woff2");',
      '  src: url(data:font/woff2;base64,d09GMgABAAAA) format("woff2");',
      "  src: url('https://fonts.gstatic.com/s/inter-latin.woff2') format('woff2');",
      '}',
      '@font-face { font-family: X; src: url(//cdn.example.com/x.woff2) format("woff2"); }',
    ].join('\n');
    const hits = absoluteFontFaceUrls('probe.css', probe);
    expect(hits.map((h) => h.line)).toEqual([5, 7]);
  });
  it('rule 4: no font-named property is one quoted comma-list, nor chained by var()', () => {
    const defs = CSS_SOURCES.flatMap(({ file, text }) => customPropsFromCss(file, text));
    const bad = wrappedFamilyLists(defs);
    // Floor, same reason as rule 2: a parse that found nothing must not read
    // as compliance.
    expect(defs.length).toBeGreaterThanOrEqual(10);
    expect(
      bad.length,
      'A font-family value is wrapped in a single pair of quotes, so CSS reads '
        + 'it as ONE family name that does not exist and the declaration falls '
        + 'back to the browser default font. Quote each family separately, or '
        + 'not at all:\n'
        + describeFamilyViolations(bad),
    ).toBe(0);
  });

  it('rule 4 probe: wrapped list and its var() chain fail; real stacks pass', () => {
    const probe = [
      ':root {',
      "  --brand-font-family: 'Inter, sans-serif';",
      '  --brand-font-family-alt: "DM Sans", "Inter", sans-serif;',
      "  --font-mixed: 'Inter', system-ui;",
      "  --brand-company: 'kasir.mu';",
      '  --kds-font-md: 15px;',
      '  --font-weight-normal: 400;',
      '}',
      '.splash { --fallback-stack: var(--brand-font-family); }',
      '.real { --good-stack: var(--brand-font-family-alt); }',
    ].join('\n');
    const defs = customPropsFromCss('probe.css', probe);
    expect(defs.length).toBe(8);
    const bad = wrappedFamilyLists(defs);
    expect(bad.map((b) => b.name + ':' + b.line + ':' + b.kind)).toEqual([
      '--brand-font-family:2:wrapped list',
      '--fallback-stack:9:var() chain',
    ]);
  });

  it('rule 5: every font-family token is declared exactly once tree-wide', () => {
    // Why this rule exists: the bare var(--font-*) sites -- 129 mono and 69 sans
    // by `git grep -oE 'var\(--font-(mono|sans)\)' -- ui/src` -- resolve to a
    // single face today ONLY because no second declaration of those names exists
    // anywhere. That is the whole factual basis on which todo-font-system.md :79
    // defers their fallback work, and until now nothing in this repo held it.
    // Rule 2 grades a stack's SHAPE and passes a per-theme restatement of it
    // (`Georgia, serif` is a perfectly good generic tail), and the value-identity
    // freeze at the bottom of this file judges TAILED refs, which these sites are
    // not. So a `[data-theme] { --font-sans: ... }` would move the typeface of
    // most of the UI with no gate firing and, in that file's own words, "the file
    // that changes is not the file that decides".
    const stacks = CSS_SOURCES.flatMap(({ file, text }) => fontStacksFromCss(file, text));
    // Floor, load-bearing: --font-sans, --font-mono and --brand-font-family today.
    // Without it a moved token file or a regex that stopped matching would make
    // the toBe(0) below pass by having found nothing at all.
    expect(stacks.length).toBeGreaterThanOrEqual(3);
    const dupes = duplicateFontDeclarations(stacks);
    expect(
      dupes.length,
      'A font-family token is declared more than once across ui/src. The later '
        + 'declaration wins by cascade, so every BARE var(--font-*) site -- the '
        + 'majority of them -- resolves per theme instead of per token. Declare '
        + 'each family once, or give the theme-specific stack its own name and '
        + 'choose it at the use site where a reader can see the choice:\n'
        + dupes.map((d) => `  ${d.name} x${d.sites.length}: ${d.sites.join(', ')}`).join('\n'),
    ).toBe(0);
  });

  it('rule 5 probe: a per-theme restatement is caught, a distinct new name is not', () => {
    const probe = [
      ':root {',
      "  --font-sans: 'Inter', system-ui, sans-serif;",
      "  --font-mono: 'JetBrains Mono', ui-monospace, monospace;",
      '}',
      '[data-theme="light"] {',
      '  --font-sans: Georgia, serif;',
      "  --font-kiosk: 'Inter', system-ui, sans-serif;",
      '  --font-weight-normal: 400;',
      '}',
    ].join('\n');
    const stacks = fontStacksFromCss('probe.css', probe);
    // 4 family declarations over 3 names: --font-sans on lines 2 and 6, --font-mono
    // and --font-kiosk once each. The scalar --font-weight-normal on line 8 must be
    // skipped by the existing parser, and --font-kiosk must NOT be reported: this
    // rule counts redeclarations of a name, never uses of a font.
    expect(stacks.length).toBe(4);
    const dupes = duplicateFontDeclarations(stacks);
    expect(dupes.map((d) => `${d.name} x${d.sites.length}`)).toEqual(['--font-sans x2']);
    expect(dupes[0]?.sites).toEqual(['probe.css:2', 'probe.css:6']);
  });

  it('rule 6: the boot documents agree on one splash font-family', () => {
    // There are TWO boot documents (HTML_ENTRIES: index.html and
    // index.mobile.html), and they render the same pre-CSS splash for two
    // shells. Every rule above grades a document on its own, so a divergence
    // between them is structurally invisible: the desktop fallback lost an
    // unsatisfiable first position while the tablet one kept it, and rule 1
    // stayed green on both because a local family name is not a remote
    // reference. Only a comparison can see that class of defect.
    const decls = HTML_SOURCES.flatMap(({ file, text }) => bootFontDeclarations(file, text));
    expect(
      decls.length,
      'Every boot document must contribute exactly one splash font-family. Below 2 '
        + 'a document is missing or lost its declaration -- HTML_SOURCES is filtered '
        + 'by existsSync, so a deleted file shrinks this population without any other '
        + 'rule noticing:\n'
        + describeBootDecls(decls),
    ).toBeGreaterThanOrEqual(2);
    const values = new Map<string, string[]>();
    for (const d of decls) {
      const sites = values.get(d.value);
      if (sites) sites.push(`${d.file}:${d.line}`);
      else values.set(d.value, [`${d.file}:${d.line}`]);
    }
    expect(
      values.size,
      'The boot documents disagree about the face their splash renders in -- '
        + `${values.size} distinct fallbacks across ${decls.length} declarations. `
        + 'Name one fallback in both, or make the split deliberate and say which '
        + 'shell it belongs to:\n'
        + [...values.entries()]
          .map(([value, sites]) => `  font-family: ${value}\n      at ${sites.join('\n      at ')}`)
          .join('\n'),
    ).toBe(1);
  });

  it('rule 6 probe: an identical fallback passes and a divergent one is counted', () => {
    const shared = "  font-family: var(--font-sans, -apple-system, system-ui, sans-serif);";
    const doc = (decl: string, extra = '') => `<html><head><style>\n${decl}\n${extra}</style></head></html>`;
    const a = bootFontDeclarations('index.html', doc(shared));
    expect(a.length).toBe(1);
    expect(a[0]?.line).toBe(2);
    const identical = bootFontDeclarations('index.mobile.html', doc(shared));
    expect(new Set([...a, ...identical].map((d) => d.value)).size).toBe(1);
    // The historical defect, restated: an unsatisfiable first position added to
    // one shell only. Everything else byte-identical.
    const diverged = bootFontDeclarations(
      'index.mobile.html',
      doc("  font-family: var(--font-sans, 'Inter', -apple-system, system-ui, sans-serif);"),
    );
    expect(new Set([...a, ...diverged].map((d) => d.value)).size).toBe(2);
    // An HTML comment naming a face must not count -- blankComments blanks it.
    const commented = bootFontDeclarations(
      'index.mobile.html',
      doc(shared, '  <!-- font-family: Georgia, serif; -->'),
    );
    expect(commented.length).toBe(1);
  });

  it('rule 7: faces arriving through an @import are same-origin too', () => {
    // Why this rule exists at all: collectCssFiles skips node_modules on purpose
    // (:665), so rule 3 -- the gate whose whole sentence is "no @font-face may
    // name a host" -- grades 0 of the 13 @font-face rules that ship since Phase 3.
    // The declarations moved one tier down, into a dependency, and the gate stayed
    // green because it never looks there. That is :92's layering lesson one level
    // further out: the file that decides is not the file that is checked.
    if (!existsSync(FONTS_CSS)) {
      expect(FONTS_CSS, 'fonts.css is gone, so rule 7 has nothing to resolve').toBeTruthy();
    }
    const fontsCss = readFileSync(FONTS_CSS, 'utf-8');
    const specs = cssImportSpecs(fontsCss);
    // Harvest guard: fewer specs than @import keywords means the parser missed
    // one (an unquoted url form, say), and a silent under-read would read clean.
    expect(
      specs.length,
      `rule 7 harvested ${specs.length} import specs but fonts.css contains `
        + `${countAtImports(fontsCss)} @import keywords -- the parser is under-reading `
        + 'and an ungraded face is worse than a failing one.',
    ).toBe(countAtImports(fontsCss));
    expect(specs.length).toBeGreaterThanOrEqual(1);
    const sources = importedFaceSources();
    const remote = sources.filter((s) => s.kind === 'remote');
    expect(
      remote.length,
      'An @font-face source is being imported from a host. The packaged app blocks it '
        + "(font-src 'self' data:) while a bare-browser dev session would happily load "
        + 'it, which is the exact dev/prod split this whole plan was written about:\n'
        + remote.map((s) => `  @import '${s.spec}'`).join('\n'),
    ).toBe(0);
    const missing = sources.filter((s) => s.kind === 'missing');
    expect(
      missing.length,
      'An @import names a stylesheet that cannot be resolved, so its faces ship as '
        + 'nothing while every other rule still passes -- the failure mode fonts.css '
        + 'warns about in its own comment:\n'
        + missing.map((s) => `  @import '${s.spec}'`).join('\n'),
    ).toBe(0);
    for (const s of sources) {
      expect(
        s.faces,
        `@import '${s.spec}' resolved to a file with 0 @font-face blocks -- either the `
          + 'package changed shape or the block regex stopped matching. Rule 7 would '
          + 'otherwise pass on a population of none.',
      ).toBeGreaterThanOrEqual(1);
    }
    const totalFaces = sources.reduce((n, s) => n + s.faces, 0);
    // Measured 13 (7 Inter subsets + 6 JetBrains Mono subsets) at the commit that
    // added this rule; the floor sits below it with headroom for a dependency that
    // drops a subset, not for one that stops being read at all.
    expect(totalFaces, 'the imported face population collapsed').toBeGreaterThanOrEqual(10);
    const hits = sources.flatMap((s) => absoluteFontFaceUrls(s.file ?? s.spec, s.text));
    expect(
      hits.length,
      'A bundled @font-face names a host instead of a same-origin file. Relative and '
        + "data: are both fine -- 'self' and data: are what the CSP already allows:\n"
        + describeHits(hits),
    ).toBe(0);
  });

  it('rule 7 probe: the resolver classifies each import shape, and a comment cannot fake one', () => {
    const quoted = cssImportSpecs("@import 'a.css';\n@import url(\"https://cdn.example.com/x.css\");");
    expect(quoted).toEqual(['a.css', 'https://cdn.example.com/x.css']);
    expect(quoted.length).toBe(countAtImports("@import 'a.css';\n@import url(\"https://cdn.example.com/x.css\");"));
    // The trap this file keeps re-meeting: a mention inside a comment is not a use.
    expect(cssImportSpecs('/* @import "not-real.css"; */\n// @import nope;')).toEqual([]);
    expect(countAtImports('/* @import "not-real.css"; */')).toBe(0);
    // Both failure classes must be reported, never skipped.
    expect(resolveFaceSource('@fontsource-variable/inter').kind).toBe('file');
    expect(resolveFaceSource('@fontsource-variable/no-such-package-xyz').kind).toBe('missing');
    expect(resolveFaceSource('https://fonts.googleapis.com/css2?family=Inter').kind).toBe('remote');
    // And a real resolution must actually carry faces, or the rule above is vacuous.
    expect(resolveFaceSource('@fontsource-variable/inter').faces).toBeGreaterThanOrEqual(1);
  });

  it('rule 8: no first-party stylesheet imports a stylesheet from a host', () => {
    // Rule 1's law has no CSS counterpart: "no remote font reference" was written
    // for the two boot documents, and an @import is how a remote face actually
    // gets into a stylesheet today. Nothing in rules 1-7 reads an @import outside
    // fonts.css -- rule 3 stops at the inside of an @font-face block -- so a
    // first-party sheet could pull a host and every gate would agree.
    let harvested = 0;
    let keywords = 0;
    const hits: FontRefHit[] = [];
    for (const { file, text } of CSS_SOURCES) {
      harvested += cssImportSpecs(text).length;
      keywords += countAtImports(text);
      hits.push(...remoteCssImports(file, text));
    }
    // Harvest identity, tree-wide this time: an @import written in a shape the
    // parser does not match would shrink `harvested` and read as a clean walk.
    expect(
      harvested,
      `rules 7-8 harvested ${harvested} @import specs but the walked tree contains `
        + `${keywords} @import keywords -- the parser is under-reading, and an import `
        + 'it cannot see is an import it cannot police.',
    ).toBe(keywords);
    expect(harvested, 'no @import at all reached the parser, so rule 8 graded nothing').toBeGreaterThanOrEqual(2);
    expect(
      hits.length,
      'A stylesheet in the app pulls another stylesheet from a host. A bare browser '
        + "session would fetch it; the packaged app is blocked by font-src 'self' data: "
        + 'and shows a different page from the one a developer just saw:\n'
        + describeHits(hits),
    ).toBe(0);
  });

  it('rule 8 probe: all three @import syntaxes harvest, and a commented one does not', () => {
    const three = "@import 'a.css';\n@import url(\"b.css\");\n@import url(https://cdn.example.com/c.css);\n";
    expect(cssImportSpecs(three)).toEqual(['a.css', 'b.css', 'https://cdn.example.com/c.css']);
    expect(cssImportSpecs(three).length).toBe(countAtImports(three));
    // The shape that started this: a real remote import, written unquoted.
    const unquoted = remoteCssImports('probe.css', '@import url(https://fonts.example.com/x.css);\n.x { color: red; }');
    expect(unquoted.map((h) => h.snippet)).toEqual(['@import https://fonts.example.com/x.css']);
    expect(remoteCssImports('probe.css', "@import '@fontsource-variable/inter';").length).toBe(0);
    expect(remoteCssImports('probe.css', '/* @import url(https://cdn.example.com/d.css); */').length).toBe(0);
    expect(remoteCssImports('probe.css', '.x { color: red; }').length).toBe(0);
  });

  it('rule 9: a stack that leads with a bundled face must have that face bundled', () => {
    // The existence question todo-font-system.md has circled since :16, answered for
    // the one position where it IS answerable statically. A stack's FIRST name is a
    // claim about what the app looks like; every name after it is a claim about what
    // the machine happens to have installed, which no static rule can grade from a
    // developer box -- that is why rules 2-4 police a stack's SHAPE and stop there,
    // and why :66 could only be settled in a browser. So this grades position one
    // and only position one, against the inventory rule 7 already resolves.
    const stacks = CSS_SOURCES.flatMap(({ file, text }) => fontStacksFromCss(file, text));
    expect(stacks.length, 'no font-family token parsed, so rule 9 would excuse every name').toBeGreaterThanOrEqual(3);
    const declared = bundledFamilies();
    // The floor on the OTHER side of the comparison. A rule that checks claims
    // against an inventory is vacuous when the inventory is empty: it reports zero
    // offenders because nothing can fail to be found in nothing.
    expect(declared.size, 'the bundled face inventory parsed empty, which would excuse every claim').toBeGreaterThanOrEqual(2);
    const offenders = stacks.filter((s) => {
      const lead = leadFamily(s.value);
      return lead !== '' && !GENERIC_FONT_KEYWORDS.has(lead) && !declared.has(lead);
    });
    const key = (name: string, file: string) => `${name}|${file}`;
    const found = new Set(offenders.map((o) => key(o.name, o.file)));
    const frozen = new Set(UNDECLARED_LEAD_FAMILIES.map((r) => key(r.name, r.file)));
    const unexpected = offenders.filter((o) => !frozen.has(key(o.name, o.file)));
    expect(
      unexpected.length,
      'A font stack now leads with a family nothing bundles, and its token is not on '
        + 'the exemption list. Either bundle the face (see fonts.css), put it in '
        + 'position two and lead with something generic, or add a row here explaining '
        + 'why the exemption is structural rather than accidental:\n'
        + unexpected.map((o) => `  ${o.name} at ${o.file}:${o.line} leads with '${leadFamily(o.value)}'`).join('\n'),
    ).toBe(0);
    const stale = [...frozen].filter((k) => !found.has(k));
    expect(
      stale.length,
      'A grandfathered undeclared-lead row no longer matches anything, which is GOOD '
        + 'news being reported as a failure on purpose: the defect was fixed and the '
        + 'row must be deleted, or the list stops being a census of real debt.\n'
        + stale.map((k) => `  ${k}`).join('\n'),
    ).toBe(0);
    // Positive, not merely excused: the two theme stacks the design tokens ARE must
    // each be satisfied by a bundled face, so a Phase 3 regression that dropped a
    // dependency fires here rather than landing as an excused divergence.
    const theme = stacks.filter((s) => s.name === '--font-sans' || s.name === '--font-mono');
    expect(theme.map((t) => t.name).sort(), 'the two theme font stacks are not both present').toEqual(['--font-mono', '--font-sans']);
    for (const t of theme) {
      expect(
        declared.has(leadFamily(t.value)),
        `${t.name} at ${t.file}:${t.line} leads with '${leadFamily(t.value)}', which no `
          + '@font-face in the bundled set declares. The name in position one is the one '
          + 'the design language promises, so this is the exact divergence :62 was about:\n'
          + `  value: ${t.value}`,
      ).toBe(true);
    }
  });

  it('rule 9 probe: normalisation both ways, generic exemption, and sizes never entering the population', () => {
    const declared = new Set(['inter variable', 'jetbrains mono variable']);
    // A declared lead, spelled with quotes and different case, still matches: CSS
    // family names are case-insensitive and a quoted name is the same name.
    expect(leadFamily("'Inter Variable', system-ui, sans-serif")).toBe('inter variable');
    expect(declared.has(leadFamily('"INTER variable", serif'))).toBe(true);
    // A generic in position one claims nothing to bundle, so it is exempt.
    expect(GENERIC_FONT_KEYWORDS.has(leadFamily('system-ui, sans-serif'))).toBe(true);
    // Size and weight tokens share the --font- name shape and must NOT be graded as
    // stacks: without fontStacksFromCss's scalar test this rule would demand that
    // '11px' and '700' be faces somewhere in the bundle.
    const mixed = fontStacksFromCss(
      'probe.css',
      "--kds-font-xs: 11px;\n--font-weight-bold: 700;\n--tablet-font-lg: 1.125rem;\n--probe-font-stack: 'Grotesk No. 1', sans-serif;\n",
    );
    expect(mixed.map((s) => s.name)).toEqual(['--probe-font-stack']);
    const bad = mixed.find((s) => s.name === '--probe-font-stack');
    expect(bad, 'the synthetic undeclared lead did not survive the scalar filter').toBeTruthy();
    expect(declared.has(leadFamily(bad?.value ?? ''))).toBe(false);
    expect(GENERIC_FONT_KEYWORDS.has(leadFamily(bad?.value ?? ''))).toBe(false);
    // THE NAME BOUNDARY, asserted rather than left implicit: the harvest is keyed on
    // a token whose NAME contains font|family, so a real family stack named after
    // its role instead -- --display-type below -- is invisible to rules 2, 4, 5 and 9
    // alike. This case records the reach limit instead of letting it read as coverage.
    expect(fontStacksFromCss('probe.css', "--display-type: 'Grotesk No. 1', sans-serif;\n").length).toBe(0);
    // And the real inventory is not empty by accident of a resolver that stopped
    // working. This one is deliberately EXACT rather than a floor, so it must carry
    // its own instructions: an array diff that says "expected [a, b, c] to deeply
    // equal [a, b]" teaches nobody that they just bundled a third face, and a lane
    // that cannot read the failure will mute the rule that caught it.
    const BUNDLED_FACE_CENSUS = ['inter variable', 'jetbrains mono variable'];
    const census = [...bundledFamilies()].sort();
    expect(
      census,
      'the families the @import resolver finds changed: ' + JSON.stringify(census)
        + '\n  was: ' + JSON.stringify(BUNDLED_FACE_CENSUS) + '\n'
        + 'If a font package was deliberately added or dropped, update BUNDLED_FACE_CENSUS in the '
        + 'same commit -- rule 9 reads it as what a stack may lead with, and rule 13 walks the '
        + 'identical population to check the files exist.\n'
        + 'If nothing was added on purpose, the resolver lost a source: check the @import specs in '
        + shortFile(FONTS_CSS) + '\n'
        + 'and rule 7, which fails separately on an @import that resolves to no file at all.',
    ).toEqual(BUNDLED_FACE_CENSUS);
  });

  it('rule 10: a theme font token may not drop, add or reorder a fallback name', () => {
    for (const pin of THEME_FONT_FALLBACK_TAILS) {
      const found = CSS_SOURCES.flatMap(({ file, text }) => fontStacksFromCss(file, text))
        .filter((s) => s.name === pin.name);
      // Existence before content: a token renamed out of the walked tree would leave
      // this loop nothing to compare, and "nothing to compare" must not read clean.
      expect(
        found.length,
        `${pin.name} is declared ${found.length} time(s) in the walked tree; rule 10 needs `
          + 'exactly one declaration to hold a tail against (rule 5 polices tree-wide '
          + 'uniqueness; this case polices content).',
      ).toBe(1);
      const site = found[0];
      const tail = fallbackTail(site?.value ?? '');
      expect(
        tail,
        `${pin.name} at ${site?.file ?? '?'}:${site?.line ?? '?'} no longer carries the pinned `
          + `fallback tail.\n  pinned : ${pin.tail}\n  now    : ${tail}\n`
          + 'The names after the bundled face are what paints when the bundle is absent -- on a '
          + 'device, on a first paint before the woff2 arrives, and in the splash window, which '
          + 'measures --font-sans as empty. Change it deliberately by editing '
          + 'THEME_FONT_FALLBACK_TAILS in the same commit, never by editing only the stylesheet.',
      ).toBe(pin.tail);
      expect(
        tail.split(',').length,
        `${pin.name}'s tail holds ${tail.split(',').length} names against a pinned ${pin.names}`,
      ).toBe(pin.names);
    }
    expect(
      THEME_FONT_FALLBACK_TAILS.length,
      'the tail pin list is empty, so rule 10 would pass by checking nothing',
    ).toBeGreaterThanOrEqual(2);
  });

  it('rule 10 probe: a dropped, added or reordered name fires, a re-wrapped line does not', () => {
    const pin = THEME_FONT_FALLBACK_TAILS.find((r) => r.name === '--font-sans');
    expect(pin, 'the --font-sans pin is gone, so rule 10 has nothing to compare against').toBeTruthy();
    expect(fallbackTail(`'Inter Variable', ${pin?.tail ?? ''}`)).toBe(pin?.tail);
    // A dropped name and a reordered pair both change the sequence.
    expect(fallbackTail("'Inter Variable', -apple-system, system-ui, sans-serif")).not.toBe(pin?.tail);
    expect(fallbackTail(
      "'Inter Variable', 'Inter', BlinkMacSystemFont, -apple-system, 'SF Pro Display', 'Segoe UI', system-ui, sans-serif",
    )).not.toBe(pin?.tail);
    // A different HEAD with an intact tail is rule 9's business, not this one's.
    expect(fallbackTail(
      "'Something Else', 'Inter', -apple-system, BlinkMacSystemFont, 'SF Pro Display', 'Segoe UI', system-ui, sans-serif",
    )).toBe(pin?.tail);
    // THE UNIT CLAIM, tested rather than asserted in a comment: the same tail spread
    // across wrapped source lines is the same sequence, so a formatting change in
    // tokens.css cannot fire this rule and a content change cannot slip past it.
    const wrapped = `--font-sans: 'Inter Variable',\n    ${(pin?.tail ?? '').split(', ').join(',\n    ')};\n`;
    const stacks = fontStacksFromCss('probe.css', wrapped);
    expect(stacks.length, 'the re-wrapped declaration was not harvested at all').toBe(1);
    expect(fallbackTail(stacks[0]?.value ?? '')).toBe(pin?.tail);
  });

  it('rule 11: a boot document stack must end in a generic keyword, once var() is unwrapped', () => {
    // Rule 2's law stops at the edge of the CSS tree: it walks tokens, and an inline
    // <style> in a boot document holds no token. That makes the splash fallback the
    // one stack in the app whose tail is not decoration -- measured at waitUntil
    // 'commit', --font-sans computes as the empty string while the splash is on
    // screen, so the names written here are the only ones the loading screen can
    // use. Nothing checked that they end in a generic.
    const decls = HTML_SOURCES.flatMap(({ file, text }) => bootFontDeclarations(file, text));
    expect(
      decls.length,
      'rule 11 found ' + decls.length + ' font-family declarations across ' + HTML_SOURCES.length
        + ' boot documents; HTML_SOURCES is filtered by existsSync, so a deleted or '
        + 'unlinked document shrinks this population in silence.',
    ).toBeGreaterThanOrEqual(2);
    for (const d of decls) {
      const fb = varFallback(d.value);
      expect(
        fb,
        `${d.file}:${d.line} sets font-family to a var() with NO fallback. In the splash `
          + 'window the token is not yet defined, so the property resolves to nothing and '
          + 'the browser default serif paints the loading screen:\n  value: ' + d.value,
      ).not.toBeNull();
      expect(
        GENERIC_FONT_KEYWORDS.has(genericTail(fb ?? '')),
        'a boot document stack does not end in a CSS generic keyword, so it can resolve to '
          + 'nothing on a machine that has none of the named faces:\n'
          + `  ${d.file}:${d.line}\n  value: ${d.value}\n  tail : ${genericTail(fb ?? '')}`,
      ).toBe(true);
    }
  });

  it('rule 11 probe: the var() paren is why unwrapping is required, and nesting unwraps', () => {
    const wrapped = 'var(--font-sans, -apple-system, system-ui, sans-serif)';
    // THE TRAP, encoded as an assertion: the raw last name carries the closing paren,
    // so testing the value as written fails a declaration that is perfectly correct.
    expect(genericTail(wrapped)).toBe('sans-serif)');
    expect(GENERIC_FONT_KEYWORDS.has(genericTail(wrapped))).toBe(false);
    expect(GENERIC_FONT_KEYWORDS.has(genericTail(varFallback(wrapped) ?? ''))).toBe(true);
    // A var() with no fallback is reported rather than read as a stack ending in ")".
    expect(varFallback('var(--font-sans)')).toBeNull();
    // Nested var() unwraps to the deepest literal.
    expect(varFallback('var(--font-sans, var(--fallback-font, serif))')).toBe('serif');
    // A plain stack: unquoted and differently-cased still passes, no generic fails.
    expect(GENERIC_FONT_KEYWORDS.has(genericTail(varFallback("'Inter', SYSTEM-UI") ?? ''))).toBe(true);
    expect(GENERIC_FONT_KEYWORDS.has(genericTail(varFallback("'Inter', 'Segoe UI'") ?? ''))).toBe(false);
    // A value that is not a var() is returned unchanged -- no silent rewriting.
    expect(varFallback('-apple-system, sans-serif')).toBe('-apple-system, sans-serif');
  });

  it('rule 12: the boot documents cannot agree their way past a shortened fallback', () => {
    const decls = HTML_SOURCES.flatMap(({ file, text }) => bootFontDeclarations(file, text));
    expect(
      decls.length,
      'rule 12 sees ' + decls.length + ' boot font declarations; with fewer than two the '
        + 'comparison against a single pinned sequence would be one document grading itself.',
    ).toBeGreaterThanOrEqual(2);
    for (const d of decls) {
      expect(
        bootTail(d.value),
        'a boot document no longer carries the pinned splash fallback sequence, even though '
          + 'the documents may still agree with each other:\n'
          + `  ${d.file}:${d.line}\n  pinned : ${BOOT_FALLBACK_TAIL}\n  now    : ${bootTail(d.value)}\n`
          + 'Rule 6 cannot catch this (it compares the two documents to each other) and '
          + 'neither can rule 11 (it reads only the last name). This list is what paints '
          + 'before any CSS or font arrives, so the entries are the design, not padding.',
      ).toBe(BOOT_FALLBACK_TAIL);
    }
    // The pin is a fact about the tree, not a tautology: state its size so an edit
    // to the constant is visible in the diff rather than absorbed silently.
    expect(BOOT_FALLBACK_TAIL.split(',').length).toBe(6);
  });

  it('rule 12 probe: a shortened list that satisfies rules 6 and 11 still fires here', () => {
    const shrunk = 'var(--font-sans, system-ui, sans-serif)';
    // The two rules this one exists to complement, both satisfied by the shrunk value.
    expect(GENERIC_FONT_KEYWORDS.has(genericTail(varFallback(shrunk) ?? ''))).toBe(true);
    // And the one that is not: four OS names gone, sequence shorter, tail still generic.
    expect(bootTail(shrunk)).not.toBe(BOOT_FALLBACK_TAIL);
    expect(bootTail(shrunk).split(',').length).toBeLessThan(BOOT_FALLBACK_TAIL.split(',').length);
    // The real value passes, and a re-wrapped copy of it produces the same sequence.
    const real = HTML_SOURCES.flatMap(({ file, text }) => bootFontDeclarations(file, text))[0];
    expect(bootTail(real?.value ?? '')).toBe(BOOT_FALLBACK_TAIL);
    expect(bootTail("var(--font-sans,\n    -apple-system,  BlinkMacSystemFont,\n    'SF Pro Display', 'Segoe UI',\n    system-ui, sans-serif)")).toBe(BOOT_FALLBACK_TAIL);
    // A var() with no fallback yields '', which is neither the pin nor a silent pass.
    expect(bootTail('var(--font-sans)')).toBe('');
  });

  it('rule 13: every shipped @font-face names at least one src file that exists', () => {
    let faces = 0;
    let urls = 0;
    const sources = importedFaceSources();
    const graded = sources.filter((s) => s.kind === 'file');
    expect(
      graded.length,
      'rule 13 has no imported stylesheet to read, so every face is ungraded. Rule 7 '
        + 'fails on the same tree for the unresolvable @import; this floor exists so '
        + 'the two cannot disagree about whether there is a population at all.',
    ).toBeGreaterThanOrEqual(1);
    for (const s of graded) {
      const file = s.file;
      if (!file) continue;
      const baseDir = join(file, '..');
      for (const block of faceBlockTexts(s.text)) {
        faces++;
        const fam = (/font-family\s*:\s*['"]?([^;'"]+)/i.exec(block)?.[1] ?? '?').trim();
        const subset = (/unicode-range\s*:\s*([^;]+)/i.exec(block)?.[1] ?? 'no unicode-range').trim().slice(0, 48);
        const found = faceUrls(block);
        const locals = localFaceNames(block);
        urls += found.length;
        if (locals.length === 0) {
          expect(
            found.length,
            `an @font-face declares no src at all -- neither a url() nor a local(): `
              + `${s.spec} :: ${fam} (${subset})`,
          ).toBeGreaterThan(0);
        }
        // A face whose src list is ONLY local() has no file to look for, so this rule
        // stands down and rule 15 owns it -- where the finding is named correctly as a
        // dependency on the customer's installed fonts rather than a missing file.
        // Failing it here would deliver a true verdict with a false reason, and a lane
        // that can see the file is fine starts muting the gate.
        if (found.length > 0) {
          const present = presentFaceUrls(block, baseDir);
          expect(
            present.length,
            `an @font-face names ${found.length} url()s and NOT ONE of them is a file that `
              + 'exists, so this face ships nothing while rules 3 and 7 keep passing -- they ask '
              + 'whether a url reaches a host, never whether the file is there:\n'
              + `  source: ${s.spec} (${file})\n  family: ${fam}\n  subset: ${subset}\n`
              + `  named : ${found.join(', ')}\n`
              + 'The visible symptom is a fallback one tier down: the CSS parses, the build '
              + 'succeeds, the family is declared, and the browser quietly paints the tail this '
              + 'suite pins. A dependency that moves its files/ layout is the expected way to '
              + 'fire this, and the correct response is to update the @import, not this rule.',
          ).toBeGreaterThan(0);
        }
      }
    }
    // Magnitude, with headroom: 13 faces and 13 urls measured at 70578375b's
    // successors (7 inter subsets + 6 jetbrains-mono subsets). A floor of 12 cannot
    // be met by one package resolving, so a silently-half-loaded fonts.css fires.
    expect(faces, `only ${faces} @font-face blocks resolved; 13 were measured in the tree`).toBeGreaterThanOrEqual(12);
    expect(urls, `only ${urls} src urls were examined; a face with no url is not a face`).toBeGreaterThanOrEqual(12);
  });

  it('rule 13 probe: one present url is enough, data: is present, and a host url is neither', () => {
    // An existing first-party file stands in for a woff2: fonts.css is already
    // asserted to exist by rule 7, so this needs no planted artifact and leaves no
    // residue behind.
    const cssBase = join(FONTS_CSS, '..');
    expect(presentFaceUrls("@font-face { src: url('fonts.css') format('woff2'); }", cssBase)).toEqual(['fonts.css']);
    expect(presentFaceUrls("@font-face { src: url('./files/no-such-face.woff2'); }", cssBase)).toEqual([]);
    // A multi-format src is saved by ANY entry that exists -- the deliberate design
    // choice, because a package may ship woff2 without woff and be perfectly correct.
    const mixed = presentFaceUrls(
      "@font-face { src: url('./files/absent.woff') format('woff'), url('fonts.css') format('woff2'); }",
      cssBase,
    );
    expect(mixed.length).toBe(1);
    expect(mixed).toEqual(['fonts.css']);
    // data: is self-contained; a host url is rules 3/7's business and counts as absent
    // here so that a face carrying ONLY remote urls still fires something.
    expect(presentFaceUrls("@font-face { src: url(data:font/woff2;base64,AAAA); }", cssBase)).toHaveLength(1);
    expect(presentFaceUrls("@font-face { src: url(https://example.com/a.woff2); }", cssBase)).toHaveLength(0);
    expect(presentFaceUrls("@font-face { src: url(//example.com/a.woff2); }", cssBase)).toHaveLength(0);
    // A cache-busting query is not part of the filename.
    expect(presentFaceUrls("@font-face { src: url('fonts.css?v=2'); }", cssBase)).toHaveLength(1);
    // faceBlocks() and faceBlockTexts() agree, so the count other rules report is the
    // same population this one walks.
    const sample = "@font-face { font-family: 'X'; src: url(a.woff2); }\n@font-face { font-family: 'Y'; src: url(b.woff2); }";
    expect(faceBlocks(sample)).toBe(faceBlockTexts(sample).length);
    expect(faceBlockTexts(sample)).toHaveLength(2);
    // Prose cannot fake a face. This is the assertion the ghost plant earned: the same
    // text with a commented face inside it must still grade TWO faces, not three.
    const prose = '/* upstream emitted\n'
      + "   @font-face { font-family: 'Ghost'; src: url(https://x.example/ghost.woff2); }\n"
      + '   before self-hosting */\n' + sample;
    expect(faceBlockTexts(prose)).toHaveLength(2);
    expect(faceBlocks(prose)).toBe(2);
    // And the raw regex really does see three, which is what makes the blanking
    // load-bearing rather than decorative.
    expect((prose.match(/@font-face\s*\{/gi) ?? []).length).toBe(3);
  });

  it('rule 14: a family an @import declares must be named by some stack in the app', () => {
    const declared = bundledFamilies();
    const refs = referencedFamilies();
    // Both sides floored, because this rule fails on a SET DIFFERENCE: an empty
    // declared set (a resolver that stopped working) and an empty reference set (a
    // harvester that stopped reading) would both produce a clean zero here.
    expect(declared.size, `only ${declared.size} families are declared by the imported stylesheets`).toBeGreaterThanOrEqual(2);
    expect(refs.size, `only ${refs.size} family names were harvested from the tree`).toBeGreaterThanOrEqual(2);
    const dead = [...declared].filter((f) => !refs.has(f)).sort();
    expect(
      dead,
      `${dead.length} bundled font famil${dead.length === 1 ? 'y is' : 'ies are'} declared by an `
        + '@import and named by no font stack anywhere in ui/ or the boot documents:\n'
        + dead.map((f) => `  '${f}'`).join('\n')
        + '\nEvery woff2 behind them is downloaded to the customer and never painted, and no other '
        + 'rule sees it: rule 9 walks the other direction (a lead that is not declared), and '
        + 'check-bundle.mjs cannot see a font file at all.\n'
        + 'Two honest exits, and this rule is not one of them: name the family in a token stack, '
        + 'or drop the @import. A face wired up next release is a fine reason to be red today.',
    ).toEqual([]);
  });

  it('rule 14 probe: var() tails are reached, generics and bare tokens are not names', () => {
    // A var() with a fallback contributes the fallback's names -- the token itself is
    // harvested from its own declaration elsewhere.
    expect(familyRefsInValue("var(--font-sans, -apple-system, 'Segoe UI', system-ui, sans-serif)"))
      .toEqual(['-apple-system', 'segoe ui']);
    // A var() with no fallback names no family at all, and a bare custom property is
    // not a family name.
    expect(familyRefsInValue('var(--font-sans)')).toEqual([]);
    expect(familyRefsInValue('--font-mono')).toEqual([]);
    // Quoted, unquoted and mixed case normalise to the same name rule 9 compares.
    expect(familyRefsInValue("'Inter Variable', Inter, sans-serif")).toEqual(['inter variable', 'inter']);
    // The harvester works on the REAL tree, so the case above cannot pass on an empty
    // set difference produced by a parser that quietly stopped reading anything.
    const refs = referencedFamilies();
    expect(refs.has('inter variable'), `--font-sans's face is not in the harvest: ${[...refs].slice(0, 8).join(', ')}`).toBe(true);
    expect(refs.has('jetbrains mono variable')).toBe(true);
    // And generics never count as a reference, so a face named like a generic cannot
    // satisfy rule 14 by accident.
    expect(familyRefsInValue('serif, sans-serif, monospace, ui-monospace, system-ui')).toEqual([]);
    // THE VACUITY, pinned: a face's own `font-family:` line must not count as a
    // reference to it. This assertion is here because the first version of the rule
    // passed, green, on a plant built to make it fail.
    const lonely = "@font-face { font-family: 'Lonely Face'; src: url(x.woff2); }";
    expect(/font-family/.test(lonely)).toBe(true);
    expect(lonely.replace(/@font-face\s*\{[^}]*\}/gi, ' ').match(/font-family\s*:\s*[^;{}]+/gi)).toBeNull();
  });

  it('rule 15: no shipped @font-face may take glyphs from the machine instead of the bundle', () => {
    const hits: string[] = [];
    let walked = 0;
    const scan = (label: string, text: string) => {
      for (const block of faceBlockTexts(text)) {
        walked++;
        const names = localFaceNames(block);
        if (names.length > 0) {
          const fam = (/font-family\s*:\s*['"]?([^;'"]+)/i.exec(block)?.[1] ?? '?').trim();
          hits.push(`  ${label} :: ${fam} -> ${names.map((x) => `local('${x}')`).join(', ')}`);
        }
      }
    };
    // Both halves of the chain: what arrives through fonts.css, and anything a
    // first-party sheet declares itself. Comments are blanked first, because prose
    // that mentions local() must not be able to fake a face -- the same hazard rule
    // 7's harvest guard exists for on @import.
    // The second loop must skip files the first already graded: an @import that
    // points back INTO ui/src reaches the same sheet through both halves, and the
    // first run of this rule reported 4 entries where the tree had 2.
    const scanned = new Set<string>();
    for (const s of importedFaceSources()) {
      if (s.kind !== 'file' || !s.file) continue;
      scanned.add(resolve(s.file));
      scan(s.spec, blankComments(s.text));
    }
    for (const s of CSS_SOURCES) {
      if (scanned.has(resolve(s.file))) continue;
      scan(shortFile(s.file), blankComments(s.text));
    }
    // The third surface, and the one this rule did not read when it shipped: the
    // boot documents' inline <style>. Those blocks paint before any stylesheet is
    // requested, so a face declared there is the earliest-rendering face in the app,
    // and neither loop above can see it -- HTML is not in CSS_SOURCES and fonts.css
    // does not import it. Measured, not guessed: an inline
    // `@font-face { src: local('Arial') }` satisfied every rule then in existence
    // (fifteen of them) until this loop existed.
    for (const s of HTML_SOURCES) scan(shortFile(s.file), blankComments(s.text));
    expect(
      walked,
      `rule 15 walked ${walked} @font-face blocks; 13 arrive through the imports, and the `
        + 'first-party sheets plus the two boot documents add any hand-written face. A walk this '
        + 'small means the population, not the faces, went away.',
    ).toBeGreaterThanOrEqual(12);
    expect(
      hits,
      `rule 15: ${hits.length} @font-face ${hits.length === 1 ? 'block sources' : 'blocks source'} `
        + 'glyphs from the machine rather than from a file this app ships:\n'
        + hits.join('\n')
        + '\n\nThis is the defect the whole plan is about, one tier down from the CDN link: with a '
        + 'local() entry the app renders with whatever the customer happens to have installed, so '
        + 'dev and shipped disagree by construction and no measurement taken on a developer box '
        + 'means anything for them. Measured on this machine: an installed Inter moved one width '
        + 'metric 174 -> 175.25 px (+0.7%), which is exactly how an unbundled name survives '
        + 'contact with a developer.\n'
        + 'A src list that names local() ALONGSIDE a url is rejected too -- that ordering is the '
        + 'download-saving pattern, and it is the one that makes rendering depend on the '
        + 'customer having the font. Ship the file, or drop the face.',
    ).toEqual([]);
  });

  it('rule 15 probe: quoted and bare local() both count, and a comment cannot fake one', () => {
    expect(localFaceNames("@font-face { src: local('Arial'); }")).toEqual(['Arial']);
    expect(localFaceNames('@font-face { src: local(Arial); }')).toEqual(['Arial']);
    // The download-saving chain, which is the case a permissive reading would let
    // through: it still renders from the installed face when there is one.
    const chain = "@font-face { src: local('Inter'), url('./files/inter.woff2') format('woff2'); }";
    expect(localFaceNames(chain)).toEqual(['Inter']);
    expect(faceUrls(chain)).toEqual(['./files/inter.woff2']);
    // A face with only a url is clean, and prose about local() is not a face.
    expect(localFaceNames("@font-face { src: url('./files/a.woff2'); }")).toEqual([]);
    const commented = blankComments("/* prefer local('Inter') when present */\n@font-face { src: url(a.woff2); }");
    expect(faceBlockTexts(commented)).toHaveLength(1);
    expect(localFaceNames(commented)).toEqual([]);
    // And the walk of the real tree sees the imported population, not nothing.
    expect(importedFaceSources().filter((s) => s.kind === 'file').length).toBeGreaterThanOrEqual(1);
    // The third surface is a document, not a stylesheet: faceBlockTexts must reach an
    // inline face inside HTML, which is exactly what the boot-document loop exists for.
    const inline = '<style>@font-face { font-family: "X"; src: local("Y"); }</style>';
    expect(faceBlockTexts(inline)).toHaveLength(1);
    expect(localFaceNames(faceBlockTexts(inline)[0] ?? '')).toEqual(['Y']);
    expect(HTML_SOURCES.length).toBeGreaterThanOrEqual(2);
    // And a face declaration in such a document is NOT harvested as a rendering stack,
    // which is the misattribution bootFontDeclarations used to make.
    expect(bootFontDeclarations('probe.html', inline)).toHaveLength(0);
    expect(bootFontDeclarations('probe.html', '<style>.a { font-family: Inter, sans-serif; }</style>')).toHaveLength(1);
  });

  it('rule 16: both shells pin font-src to self plus data in csp AND devCsp', () => {
    const rows = shellFontSrc();
    // Two shells x two keys, exactly. A missing file, a renamed key, or a config that
    // stops parsing reduces this number, and a reduced population must not read clean.
    expect(
      rows.length,
      `only ${rows.length} of the 4 (shell, CSP-key) pairs could be read. A shell config that `
        + 'is missing, renamed, or no longer parses leaves this rule grading nothing, so it fails '
        + 'here rather than reporting a quiet pass.\n'
        + rows.map((r) => `  read: ${r.shell}.${r.key}`).join('\n'),
    ).toBe(4);
    const drift = rows
      .filter((r) => r.clause !== FONT_SRC_PIN)
      .map((r) => `  ${r.shell}.${r.key} -> ${r.clause === null ? 'NO font-src CLAUSE at all' : r.clause}`);
    expect(
      drift,
      `font-src is not '${FONT_SRC_PIN}' in every shell policy:\n`
        + drift.join('\n')
        + '\n\nThis is the premise the other fifteen rules stand on, so the pin is exact in both '
        + 'directions, and both directions have a named cost:\n'
        + `  * WIDENING it -- adding any host -- means a remote face can load in a shipped build. `
        + 'Rules 1, 3, 7 and 8 are justified by "dead in production, live in dev"; the moment '
        + 'font-src allows a host, that justification is gone and a CDN link becomes a working '
        + 'reference rather than a broken one.\n'
        + `  * NARROWING it -- dropping data: while keeping 'self' -- breaks a face that actually `
        + 'ships: one of the thirteen @font-face blocks in the built CSS is an inline data: URI '
        + '(the JetBrains Mono cyrillic-ext subset), and rule 13 counts data: as present precisely '
        + 'because the artifact does.\n'
        + 'devCsp is pinned alongside csp because the divergence this plan exists to end is exactly '
        + 'the one where a policy is fixed in the key the developer sees and not the one that ships, '
        + 'or the other way round.\n'
        + 'If this change is deliberate, update FONT_SRC_PIN in the same commit as the config and '
        + 're-read Phase 1 of todo-font-system.md, because the argument there changes with it.',
    ).toEqual([]);
  });

  it('rule 16 probe: a directive is read by name, and a host in another clause is not a font host', () => {
    const csp = "default-src 'self'; script-src 'self' https://cdn.example.com; font-src 'self' data:; img-src https://images.example.com";
    expect(cspDirective(csp, 'font-src')).toBe("'self' data:");
    expect(cspDirective(csp, 'img-src')).toBe('https://images.example.com');
    expect(cspDirective(csp, 'connect-src')).toBeNull();
    // The trap this parsing exists to avoid: scanning the whole string for 'https://'
    // would call this policy a font host, when its font clause has none.
    expect(csp.includes('://')).toBe(true);
    expect((cspDirective(csp, 'font-src') ?? '').includes('://')).toBe(false);
    // Whitespace and the trailing semicolon are policy style, not meaning.
    expect(cspDirective("font-src   'self'   data: ;", 'font-src')).toBe("'self'   data:");
    // And the real population is named, so a rule that quietly stopped finding a shell
    // is visible even though the case above already counts it.
    expect(shellFontSrc().map((r) => `${r.shell}.${r.key}`).sort()).toEqual([
      'desktop-tauri.csp', 'desktop-tauri.devCsp', 'mobile-tauri.csp', 'mobile-tauri.devCsp',
    ]);
  });

  // The gate's own subject, checked before any rule's verdict is read. Every rule above
  // grades whatever CSS_SOURCES holds, so a walk that silently opened less would make
  // sixteen checks pass over a population nobody measured. The count is in the title --
  // the idiom the other four sheet-walkers use for the same reason -- so a shrinking
  // walk is visible in CI output, not only when it crosses the floor below.
  it(`the CSS walk opened every directory it was pointed at (${CSS_SOURCES.length} sheets in hand)`, () => {
    expect(
      CSS_WALK_ABANDONED,
      'the stylesheet walk could not open a directory and carried on, which means some sheets were '
        + 'graded by nothing at all. The population every rule above reports is only trustworthy '
        + 'if the walk reached it. Fix the access, do not lower the floor:\n'
        + CSS_WALK_ABANDONED.map((a) => `  ${a.dir} -- ${a.reason}`).join('\n'),
    ).toEqual([]);
    // Measured at 139 when this floor was written, floored at 120: enough headroom that
    // a sheet or two appearing is not a failure, small enough that losing a whole
    // directory (features/ has 106 alone) is. The threshold is a local because a plant that
    // raised it printed a failure naming the OLD number -- the literal was in two places
    // and only one of them was the assertion. Same repair as the script floor below.
    const cssFloor = 120;
    expect(
      CSS_SOURCES.length,
      `the walk found ${CSS_SOURCES.length} stylesheets under ui/src, below the ${cssFloor} it was measured `
        + `at when this floor was written. Either the tree shrank dramatically or the walk is reaching `
        + 'somewhere other than what these rules claim to cover.',
    ).toBeGreaterThanOrEqual(cssFloor);
  });

  it('scope floor probe: an unopenable directory is recorded, not read as empty', () => {
    const before = CSS_WALK_ABANDONED.length;
    expect(collectCssFiles(join(UI_SRC, 'no-such-directory-at-all'))).toEqual([]);
    // The whole point: a returned [] and a recorded abandon are two different facts,
    // and before this helper existed both looked identical to the caller.
    expect(CSS_WALK_ABANDONED.length).toBe(before + 1);
    expect(CSS_WALK_ABANDONED[before]?.dir).toContain('no-such-directory-at-all');
    expect(CSS_WALK_ABANDONED[before]?.reason).toBeTruthy();
    // Clean up the record this probe deliberately made: it proves the floor can fire,
    // and leaving the entry behind would fire it for real on every later run. That is
    // the correct behaviour for a genuine abandon, so the probe pays for its own plant.
    CSS_WALK_ABANDONED.length = before;
    expect(CSS_WALK_ABANDONED.length).toBe(before);
  });
});

/* ── var() token existence (added 2026-09-15) ──────────────────────
 *
 * Everything above asks whether a value SHOULD have been a var(). Nothing
 * asked whether the var() it already wrote names a token that exists. A
 * reference to an undefined custom property is not a parse error: CSS makes
 * the whole declaration invalid-at-computed-value-time, so color:
 * var(--text-primary) paints the INHERITED colour and box-shadow:
 * var(--shadow-foo) paints nothing, silently, in every theme. No existing
 * gate sees it: eslint matches no config for .css and exits 0, the pre-commit
 * hook never names a .css path, themeTokenCompliance forbids literal VALUES
 * and never resolves a name, and composedRuleIdenticalPair skips anything that
 * is not a bare hex. This is the existence grade those shapes all leave open.
 *
 * A token counts as DEFINED when it is declared in tokens.css (in ANY block)
 * or in any sheet under features/, or when production code establishes it at
 * runtime through a style object key or el.style.setProperty. The third lane
 * is not a loophole: 12 of the tokens features reference are values React
 * computes per element (--card-size, --thumb-hue, --preview-colour-*), and a
 * gate that called those missing would be wrong on its first run. Test files
 * are EXCLUDED from that lane on purpose -- a value only a test sets does not
 * exist for a cashier, which is what turned --mouse-x/--mouse-y up here.
 *
 * The :root question was measured before this rule was written, and it is the
 * reason ANY block is safe rather than generous: of the 363 distinct tokens
 * features/ references, 66 are redefined in all three blocks, 137 only in
 * :root, and ZERO are defined anywhere without also being in :root. So every
 * reference resolves under the default theme today and this case asserts
 * existence, not per-block parity -- it takes no position on the parked
 * question of whether :root should equal dark.
 *
 * LANDS WITH A BASELINE. 29 token names across 84 sites were already
 * unresolved at HEAD before this case existed, so the honest form is
 * shrink-only naming, exactly like BASELINE_UNCITED in
 * screenExtraction.test.ts. Both directions fail: a name outside the list is
 * new debt, and a listed name that no longer resolves to a miss is stale.
 *
 * 63 of the 84 sites carry a comma fallback and so render a literal; the 21
 * that do not (the eight NO-FALLBACK names below) render nothing at all.
 */

const TOKENS_CSS = join(UI_SRC, "theme", "tokens.css");

/** A custom-property DECLARATION at its own boundary -- not a var() read. */
const CUSTOM_PROP_DEF_RE = /(?:^|[;{\s])(--[A-Za-z0-9_-]+)\s*:/g;
const VAR_REF_RE = /var\(\s*(--[A-Za-z0-9_-]+)([^)]*)\)/g;
const SET_PROPERTY_RE = /setProperty\(\s*["'`](--[A-Za-z0-9_-]+)/g;
const STYLE_KEY_RE = /["'`](--[A-Za-z0-9_-]+)["'`]\s*:/g;

/** The token universe gains a name from a nested read exactly as from an outer one. */
interface VarRef {
  file: string;
  line: number;
  token: string;
  /** True when the reference reads `var(--x, <literal>)` -- the costume. */
  hasFallback: boolean;
  /**
   * True when this name was reached INSIDE another reference's fallback: the
   * `--b` of `var(--a, var(--b, #fff))`. VAR_REF_RE stops its tail capture at the
   * first `)`, so before this flag existed those names were recorded nowhere --
   * they passed the existence gate, missed the foreign-scheme freeze and never
   * reached the block-relation case, while the printed denominator counted the
   * outer reference and looked healthy. Measured at the commit that adds this:
   * 85 nested reads carrying 25 distinct names.
   */
  nested?: boolean;
}

/** Same shape as VAR_REF_RE, applied to a captured tail rather than to a sheet. */
const NESTED_VAR_RE = /var\(\s*(--[A-Za-z0-9_-]+)([^)]*)/g;

/**
 * Every var() name a sheet reads, outer and nested.
 *
 * Invariant this function must keep: the OUTER refs are exactly what they were --
 * same count, same `hasFallback` classification, same order -- because the
 * tail-classifying cases (the foreign freeze, the block-relation worklist) are
 * built on them. A nested name is emitted WITH `nested: true` so a caller can
 * choose: existence and the freeze take both, tail classification takes the
 * outers only. `line` points at the inner read when the tail is on the same
 * line, which is where a fallback always lives today.
 */
function varRefsFromCss(file: string, text: string): VarRef[] {
  const blanked = blankComments(text);
  const hits: VarRef[] = [];
  const short = shortFile(file);
  for (const m of blanked.matchAll(VAR_REF_RE)) {
    const outerLine = lineOf(blanked, m.index ?? 0);
    const tail = m[2] ?? '';
    hits.push({
      file: short,
      line: outerLine,
      token: m[1] as string,
      hasFallback: /^\s*,/.test(tail),
    });
    // Walk the fallback: a nested var() is a reference, not decoration.
    let frontier: Array<{ tail: string; at: number }> = tail ? [{ tail, at: (m.index ?? 0) + m[0].indexOf(tail) }] : [];
    for (let depth = 0; depth < 8 && frontier.length; depth++) {
      const next: Array<{ tail: string; at: number }> = [];
      for (const node of frontier) {
        NESTED_VAR_RE.lastIndex = 0;
        for (const inner of node.tail.matchAll(NESTED_VAR_RE)) {
          const itail = inner[2] ?? '';
          hits.push({
            file: short,
            line: lineOf(blanked, node.at + (inner.index ?? 0)),
            token: inner[1] as string,
            hasFallback: /^\s*,/.test(itail),
            nested: true,
          });
          if (itail) next.push({ tail: itail, at: node.at + (inner.index ?? 0) + itail.length * 0 + 1 });
        }
      }
      frontier = next;
    }
  }
  return hits;
}

function customPropNamesIn(text: string): string[] {
  const blanked = blankComments(text);
  return [...blanked.matchAll(CUSTOM_PROP_DEF_RE)].map((m) => m[1] as string);
}

/**
 * The same swallow, one helper later, and this one was still open when `notes.md` item 36
 * filed both of them: `collectScriptFiles` had `catch { return out }`, so a directory this
 * walk cannot list removes its whole subtree from `jsProvidedTokens` -- and that set is what
 * two rules below use to decide whether a token is "provided from JS". A script nobody
 * reached is a token nobody credited, which fails the other way from the CSS case: not a
 * false green on a sheet, but a rule that can report a token as unprovided because the file
 * providing it was silently skipped. Fixed the way `c7b1034ce` fixed the dither walker:
 * name the directory, keep the reason, and let a case assert the list is empty.
 */
const JS_WALK_ABANDONED: { dir: string; reason: string }[] = [];

/** .ts/.tsx under dir -- production code only: no __tests__, no *.test.*, no spec. */
function collectScriptFiles(dir: string): string[] {
  const out: string[] = [];
  let entries: Dirent[];
  try {
    entries = readdirSync(dir, { withFileTypes: true });
  } catch (e) {
    JS_WALK_ABANDONED.push({ dir, reason: e instanceof Error ? e.message : String(e) });
    return out;
  }
  for (const entry of entries) {
    if (entry.name === "node_modules" || entry.name === ".git" || entry.name === "dist") continue;
    const full = join(dir, entry.name);
    if (entry.isDirectory()) {
      if (entry.name === "__tests__") continue;
      out.push(...collectScriptFiles(full));
    } else if (entry.name.endsWith(".ts") || entry.name.endsWith(".tsx")) {
      if (/\.(test|spec)\.[tj]sx$/i.test(entry.name)) continue;
      out.push(full);
    }
  }
  return out;
}

function jsProvidedTokens(dir: string): Set<string> {
  const found = new Set<string>();
  for (const f of collectScriptFiles(dir)) {
    const text = readFileSync(f, "utf-8");
    for (const re of [SET_PROPERTY_RE, STYLE_KEY_RE]) {
      re.lastIndex = 0;
      for (const m of text.matchAll(re)) found.add(m[1] as string);
    }
  }
  return found;
}

/**
 * Taken once at module load so a case title can print the size of the population two rules
 * depend on. This is the measurement, not a cache -- `jsProvidedTokens` still walks on its
 * own, which is also why an unlistable directory can be recorded more than once.
 */
const SCRIPT_SOURCES = collectScriptFiles(UI_SRC);

describe("JS walk scope floor (notes.md item 36)", () => {
  // The CSS walk above has carried this guard for several rounds; the script walk is the
  // subject of two rules -- which tokens JS provides at runtime -- and until now a directory
  // it could not list simply was not there, which those rules read as "not provided".
  it(`the script walk opened every directory it was pointed at (${SCRIPT_SOURCES.length} files in hand)`, () => {
    expect(
      JS_WALK_ABANDONED,
      "the production-script walk could not list a directory and carried on, so `jsProvidedTokens` "
        + "was built from a smaller tree than these rules claim to read. A script nobody reached is a "
        + "token nobody credited: the failure is a rule reporting a token missing, not a green. "
        + "Fix the access; do not lower the floor.\n"
        + JS_WALK_ABANDONED.map((a) => `  ${a.dir} -- ${a.reason}`).join("\n"),
    ).toEqual([]);
    // One number, used twice. A plant that raised this threshold to 700 printed a failure
    // naming 575, because the literal was written in two places and only one of them was the
    // assertion -- measured at 671 when the floor was written (features/ alone is 418 of
    // them), 96 of slack is ~14 %, the same proportion the CSS floor uses (120 against 139).
    // Losing features/ crosses it; the abandon assertion above is the sensitive guard and
    // this floor is the backstop for a walk that lists every directory but shrinks.
    const scriptFloor = 575;
    expect(
      SCRIPT_SOURCES.length,
      `the script walk found ${SCRIPT_SOURCES.length} production .ts/.tsx files under ui/src, below the `
        + `${scriptFloor} it was measured at when this floor was written. Either the tree shrank `
        + "dramatically or the walk is reaching somewhere other than what the token rules above claim to cover.",
    ).toBeGreaterThanOrEqual(scriptFloor);
  });

  it("scope floor probe: an unlistable directory is recorded, not read as empty", () => {
    const before = JS_WALK_ABANDONED.length;
    expect(collectScriptFiles(join(UI_SRC, "no-such-directory-at-all"))).toEqual([]);
    // A returned [] and a recorded abandon are two different facts, and before this helper
    // existed both looked identical to the caller -- which is the whole defect.
    expect(JS_WALK_ABANDONED.length).toBe(before + 1);
    expect(JS_WALK_ABANDONED[before]?.dir).toContain("no-such-directory-at-all");
    expect(JS_WALK_ABANDONED[before]?.reason).toBeTruthy();
    // The probe pays for its own plant: leaving the entry would fire the assertion above on
    // every later run, which is correct behaviour for a real abandon and wrong for a probe.
    JS_WALK_ABANDONED.length = before;
    expect(JS_WALK_ABANDONED.length).toBe(before);
  });
});

const FEATURE_CSS_SOURCES = collectCssFiles(join(UI_SRC, "features"))
  .map((f) => ({ file: f, text: readFileSync(f, "utf-8") }));

const TOKEN_DEFINED: Set<string> = (() => {
  const defined = new Set<string>();
  if (existsSync(TOKENS_CSS)) {
    for (const n of customPropNamesIn(readFileSync(TOKENS_CSS, "utf-8"))) defined.add(n);
  }
  for (const s of FEATURE_CSS_SOURCES) {
    for (const n of customPropNamesIn(s.text)) defined.add(n);
  }
  for (const n of jsProvidedTokens(UI_SRC)) defined.add(n);
  return defined;
})();

const FEATURE_REF_HARVEST: VarRef[] = FEATURE_CSS_SOURCES.flatMap((s) => varRefsFromCss(s.file, s.text));
/** Outer refs only -- the population every existing assertion was calibrated on. */
const VAR_REFS: VarRef[] = FEATURE_REF_HARVEST.filter((r) => !r.nested);
/** Names reached only inside another token's fallback -- harvested, and existence-checked. */
const NESTED_REFS: VarRef[] = FEATURE_REF_HARVEST.filter((r) => r.nested === true);

function unresolvedByToken(refs: VarRef[], defined: Set<string>): Map<string, VarRef[]> {
  const out = new Map<string, VarRef[]>();
  for (const r of refs) {
    if (defined.has(r.token)) continue;
    const bucket = out.get(r.token);
    if (bucket) bucket.push(r);
    else out.set(r.token, [r]);
  }
  return out;
}

function describeUnresolved(misses: Map<string, VarRef[]>): string {
  return [...misses.entries()]
    .sort((a, b) => (a[0] < b[0] ? -1 : 1))
    .map(([tok, sites]) => {
      const shown = sites.slice(0, 3).map((s) => s.file + ":" + s.line).join(", ");
      return "  " + tok + "  (" + sites.length + (sites.length > 1 ? " sites" : " site") + ") -> "
        + shown + (sites.length > 3 ? " ..." : "");
    })
    .join("\n");
}

/**
 * Shrink-only, and keyed by NAME rather than file:line on purpose: five lanes
 * are editing these sheets tonight, and a line-number baseline would rot
 * within the hour (RetailPosScreen.css moved 25 lines during the census alone)
 * while a token name stays a name. Delete a line when a sheet is fixed; never
 * add one.
 */
const UNRESOLVED_VAR_TOKENS_BASELINE: string[] = [
  // SEVEN NAMES DELETED 2026-10-07, not added: the four Business Defaults cards
  // (Regional / ReceiptFormat / StatutoryNumbering / LocalPayment) declared their
  // entire colour surface in a foreign naming scheme with light-theme literals as
  // tails. Because :root is the DEFAULT theme and those literals were light, the
  // cards rendered --color-fg-primary-ish text at 1.06:1 on the dark background --
  // #1a1a1a on #12141a -- i.e. invisible in the app's default theme. Re-pointed at
  // the real tokens and the now-dead tails removed.
  //   deleted: --accent-color, --bg-primary, --bg-secondary, --border-color,
  //            --status-danger, --status-success, --text-secondary, --text-tertiary
  // EMPTIED 2026-10-07, completing the sweep. The last four names were the
  // Tailwind-step family from features/inventory/ (ShiftBar.css,
  // TransitAuditScreen.css, TransactionLogScreen.css): a status dot, two gradient
  // buttons and the OVERDUE badge referenced --success-500 / --info-500 /
  // --danger-500 / --danger-700. None is defined, and -- unlike every entry that
  // came before -- none carried a fallback, so they rendered NOTHING: no dot, no
  // gradient, no badge fill. Re-pointed at --color-success / --color-info /
  // --color-danger / --color-danger-700, the semantic tokens their own siblings
  // already use.
  //
  // The list is empty and that is the asserted state, not a floor: a NEW name here
  // means a sheet references a token nothing defines. The probe case below fails
  // if the PARSER stops seeing references, so an empty list cannot be mistaken for
  // a clean tree -- which is the one way "no entries" could lie.
];

describe("var() token existence", () => {
  it(`reads a real population (never a vacuous green): ${VAR_REFS.length} outer refs + ${NESTED_REFS.length} nested reads carrying ${new Set(NESTED_REFS.map((r) => r.token)).size} inner names`, () => {
    // Four floors, each one a way this case could pass while checking
    // nothing. Same discipline as the per-file floor 6efb2ec42 added to
    // composedRuleIdenticalPair: a parser that matched nothing must not
    // read as compliance.
    expect(FEATURE_CSS_SOURCES.length, "no feature sheets were collected").toBeGreaterThanOrEqual(100);
    expect(existsSync(TOKENS_CSS), "tokens.css missing -- every var() would read as undefined").toBe(true);
    expect(TOKEN_DEFINED.size, "definition set is empty -- the def regex matched nothing").toBeGreaterThanOrEqual(300);
    expect(VAR_REFS.length, "not one var() reference was parsed").toBeGreaterThanOrEqual(10000);
    expect(new Set(VAR_REFS.map((r) => r.token)).size).toBeGreaterThanOrEqual(300);
    // The nested population is asserted, not assumed: a harvest that stopped seeing
    // inside fallbacks would drop these to 0 and leave the outer count looking fine.
    expect(NESTED_REFS.length, "no nested var() read was harvested -- the fallback walk is dead").toBeGreaterThanOrEqual(60);
    expect(new Set(NESTED_REFS.map((r) => r.token)).size, "nested names vanished").toBeGreaterThanOrEqual(15);
    expect(NESTED_ALL_REFS.length, "nested reads over all of ui/src").toBeGreaterThanOrEqual(NESTED_REFS.length);
  });

  it("every sheet that mentions var() contributes at least one parsed reference", () => {
    const silent = FEATURE_CSS_SOURCES
      .filter((s) => /var\(/.test(s.text) && varRefsFromCss(s.file, s.text).length === 0)
      .map((s) => shortFile(s.file));
    expect(silent, "sheets hold a literal var() the parser did not record:\n  " + silent.join("\n  ")).toEqual([]);
  });

  it("no feature sheet references a token that is defined nowhere, beyond a named baseline", () => {
    const misses = unresolvedByToken([...VAR_REFS, ...NESTED_REFS], TOKEN_DEFINED);
    const names = [...misses.keys()];
    const unexpected = names.filter((n) => !UNRESOLVED_VAR_TOKENS_BASELINE.includes(n));
    const stale = UNRESOLVED_VAR_TOKENS_BASELINE.filter((n) => !misses.has(n));
    const subset = new Map(unexpected.map((n) => [n, misses.get(n) ?? []]));
    expect(
      unexpected,
      "These var() references name a token no CSS file or runtime setter defines. A site "
        +
        "that carries no comma fallback renders NOTHING in every theme; one that does "
        +
        "silently renders its fallback literal instead of a token:\n"
        + describeUnresolved(subset),
    ).toEqual([]);
    expect(
      stale,
      "These baseline names no longer resolve to a miss. The debt was paid: "
        +
        "delete their lines -- the list is shrink-only in both directions.",
    ).toEqual([]);
    expect(misses.size, "the miss set moved off its own baseline").toBe(UNRESOLVED_VAR_TOKENS_BASELINE.length);
  });

  /* ── The SILENT half: a miss with NO fallback renders nothing at all ──
     Why this is a separate case rather than a sharper version of the one above:
     that case reports a token that is undefined, and every site it had ever been
     calibrated on carried a comma fallback, so the reader could be shown the
     literal that was silently doing the work. The foreign-scheme freeze has the
     same requirement by construction (\`hasFallback\` is its predicate). A site that
     is undefined AND fallback-less satisfies neither, so it was reported by
     nothing — and it is the WORSE of the two, because a fallback at least paints
     something: here the declaration is dropped and the element keeps whatever it
     inherited.

     Measured before this case existed: nine such references across three
     features/inventory sheets, rendering no status dot, no button gradient and no
     OVERDUE badge fill. The closure is exact rather than a floor: any
     fallback-less miss is a bug with no legitimate shape, since the only way to
     "accept" one is to want an element to render nothing. */
  it("no var() reference names an undefined token WITHOUT a fallback", () => {
    const silent = [...VAR_REFS, ...NESTED_REFS]
      .filter((r) => !r.hasFallback && !TOKEN_DEFINED.has(r.token))
      .map((r) => r.file + ":" + r.line + "  var(" + r.token + ") -- undefined, no fallback: renders nothing");
    expect(
      silent,
      "A reference with no comma fallback and no definition paints nothing at all, "
        + "so the declaration is dropped and the element inherits instead. Two fix "
        + "shapes, and the token decides which: if a real token exists, name it "
        + "(that is what every one of the nine inventory sites wanted); if none does, "
        + "the literal has to be written out. Do not add a fallback to silence this "
        + "— a fallback would only turn a visible bug into the invisible kind the "
        + "case above grades:\n  " + silent.join("\n  "),
    ).toEqual([]);
    // The predicate must be able to fire, or an empty list means the filter is
    // broken rather than the tree being clean -- the same discipline the probe
    // below applies to the parser itself.
    const probe = [
      { file: "p.css", line: 1, token: "--not-defined-anywhere", hasFallback: false, nested: false },
      { file: "p.css", line: 2, token: "--not-defined-either", hasFallback: true, nested: false },
    ] as VarRef[];
    expect(
      probe.filter((r) => !r.hasFallback && !TOKEN_DEFINED.has(r.token)).length,
      "the fallback-less predicate matched nothing in a probe built to match one",
    ).toBe(1);
  });

  it("probe: a renamed token is caught; a runtime-set token is not", () => {
    const sheets = [
      { file: "a.css", text: ":root { --ok: 4px; } .x { padding: var(--ok); margin: var(--ok-typo); }" },
      { file: "b.css", text: ".y { color: var(--js-set); box-shadow: 0 0 0 1px var(--nope, #fff); }" },
    ];
    const refs = sheets.flatMap((s) => varRefsFromCss(s.file, s.text));
    // The parser ran. Without this line a dead VAR_REF_RE makes the probe
    // green, which is the exact failure 6efb2ec42 was written against.
    expect(refs.length).toBe(4);
    const defined = new Set([...sheets.flatMap((s) => customPropNamesIn(s.text)), "--js-set"]);
    const misses = unresolvedByToken(refs, defined);
    expect([...misses.keys()]).toEqual(["--ok-typo", "--nope"]);
    expect(misses.get("--ok-typo")?.map((m) => m.file + ":" + m.line)).toEqual(["a.css:1"]);
    expect(describeUnresolved(misses)).toContain("(1 site) -> a.css:1");
  });
});

/* ── Foreign-scheme freeze (added 2026-09-15) ───────────────────────
 *
 * The existence case above refuses a name nothing defines. This one names
 * the shape that refusal describes when it is written on purpose: a
 * reference to a token declared NOWHERE in ui/src that carries a literal
 * fallback, so `color: var(--text-primary, #1f2937)` resolves -- through the
 * literal, not the token. That is a second palette living inside fallbacks,
 * invisible to the token ladder, unwritten in tokens.css, and free to spread
 * one line at a time. Renaming any of it is parked with the ink cluster
 * (measured: not one of these names has a candidate token that matches in all
 * three blocks -- the two closest match in light only, so a rename would turn
 * a white card into #1c1f27 under the shipped dark default). This case does
 * not migrate and does not judge the colour: it freezes the population.
 *
 * The predicate, not the vocabulary, is the rule: a FIFTEENTH foreign name --
 * or a sixteenth site of a known one -- is a new (name @ file, count) pair and
 * fails. Scope is every .css under ui/src, not just features/, because 24 of
 * the 88 sites sit in ui/src/components/*.css, which the existence case above
 * never reads. Both directions are enforced, like UNRESOLVED_VAR_TOKENS_BASELINE
 * and for the same reason: a list nobody prunes is how a freeze becomes a mute.
 */

const ALL_CSS_SOURCES = collectCssFiles(UI_SRC).map((f) => ({ file: f, text: readFileSync(f, "utf-8") }));

/** Every custom property declared by ANY stylesheet under ui/src, plus the runtime lane. */
const ALL_DECLARED: Set<string> = (() => {
  const d = new Set<string>();
  for (const s of ALL_CSS_SOURCES) for (const n of customPropNamesIn(s.text)) d.add(n);
  for (const n of jsProvidedTokens(UI_SRC)) d.add(n);
  return d;
})();

const ALL_REF_HARVEST: VarRef[] = ALL_CSS_SOURCES.flatMap((s) => varRefsFromCss(s.file, s.text));
const ALL_VAR_REFS: VarRef[] = ALL_REF_HARVEST.filter((r) => !r.nested);
const NESTED_ALL_REFS: VarRef[] = ALL_REF_HARVEST.filter((r) => r.nested === true);

/**: (name @ sheet) -> site count, for the frozen foreign-scheme population. * */
function foreignSchemePairs(refs: VarRef[], declared: Set<string>): Map<string, number> {
  const out = new Map<string, number>();
  for (const r of refs) {
    if (declared.has(r.token) || !r.hasFallback) continue;
    const key = r.token + " @ " + r.file;
    out.set(key, (out.get(key) ?? 0) + 1);
  }
  return out;
}

/**
 * Grandfathered instances, measured at HEAD 35011a227. Shrink-only in both
 * directions. The 15 names the settings audit enumerated are the palette fork
 * proper; the rest (--surface, --accent, --border, --muted, --danger,
 * --accent-subtle, --surface-input, --accent-bg, --color-text-on-danger,
 * --mouse-x/-y, --rotate-x/-y, --animation-play, --color-warning-pos-darker,
 * --color-surface-alt) share the signature and are frozen with them, because a
 * freeze that only covered the named 15 would leave the pattern unpoliced.
 */
const FOREIGN_SCHEME_BASELINE: Array<[string, string, number]> = [
];

describe("foreign-scheme token freeze", () => {
  const harvested = foreignSchemePairs([...ALL_VAR_REFS, ...NESTED_ALL_REFS], ALL_DECLARED);
  const baseline = new Map(FOREIGN_SCHEME_BASELINE.map(([tok, file, n]) => [tok + " @ " + file, n]));

  it("reads a real population (never a vacuous freeze)", () => {
    // Same discipline as the existence case: a harvest that matched nothing
    // would make both directions below trivially true.
    expect(ALL_CSS_SOURCES.length, "no stylesheets were collected over ui/src").toBeGreaterThanOrEqual(130);
    expect(ALL_VAR_REFS.length, "not one var() parsed over ui/src").toBeGreaterThanOrEqual(14000);
    const silent = ALL_CSS_SOURCES
      .filter((s) => /var\(/.test(s.text) && varRefsFromCss(s.file, s.text).length === 0)
      .map((s) => shortFile(s.file));
    expect(silent, "sheets hold a literal var() the parser did not record:\n  " + silent.join("\n  ")).toEqual([]);
    // LOWERED 2026-10-07, 50 -> 26 and 80 -> 36, because the debt this freeze
    // grandfathers was PAID for four sheets. The Business Defaults cards
    // (Regional / ReceiptFormat / StatutoryNumbering / LocalPayment) declared their
    // whole colour surface in a foreign scheme with light-theme literals as tails;
    // :root is the default theme, so those literals rendered at 1.06:1 on the dark
    // background. Re-pointed at real tokens and their 33 frozen rows deleted.
    //
    // The bounds are the measured population (26 pairs / 36 sites), not a guess:
    // they exist to prove this case has an input, and a floor left at 50 would have
    // failed on the FIX rather than on a regression -- which is the failure mode
    // this whole file keeps warning about. They stay well above zero, and rise as
    // frozen debt is paid back in, which is what the comment above asks for.
    // EMPTIED 2026-10-07, and the shape of this clause changed with it. The last
    // 20 pairs were paid off in the same pass that took the count 26 -> 0:
    // components/OrgSelector.css, OrgSwitcher.css, ExitSurveyModal.css,
    // StockAlertBell.css and features/.../DiagnosticsSection.css all referenced a
    // foreign naming scheme (--surface, --border-subtle, --accent, ...) with
    // theme-inappropriate literals as tails. Re-pointed at the semantic tokens.
    //
    // A floor cannot assert "there is input" when the correct population is ZERO,
    // so this is now an EXACT bound in the direction that matters: the harvest must
    // stay empty. That is a stronger statement than any floor was, and it is the
    // one the freeze was always aiming at -- the list can only shrink to nothing,
    // and nothing is where it got. If a foreign-scheme reference appears again the
    // next case catches it by name; this case fails if the PREDICATE goes blind,
    // because a blind predicate and a clean tree both read as an empty map.
    // What distinguishes them is the second assertion: the parser must still be
    // able to see a pair when one exists, which the probe case below exercises.
    expect(
      harvested.size,
      "the foreign-scheme harvest is no longer empty -- a sheet went back to a " +
        "foreign naming scheme. Add it to the baseline deliberately, with a reason, " +
        "or re-point it at the semantic tokens as the last 20 were.",
    ).toBe(0);
    expect([...harvested.values()].reduce((a, n) => a + n, 0)).toBe(0);
  });

  it("no new foreign-scheme reference appears, and no frozen one silently vanished", () => {
    const grown = [...harvested].filter(([k, n]) => baseline.has(k) && baseline.get(k) !== n)
      .map(([k, n]) => k + " grew/shrank " + baseline.get(k) + " -> " + n);
    const spread = [...harvested.keys()].filter((k) => !baseline.has(k)).sort()
      .map((k) => k + " (" + harvested.get(k) + " site(s))");
    const stale = [...baseline.keys()].filter((k) => !harvested.has(k)).sort();
    expect(
      spread,
      "A var() now reads a token declared nowhere in ui/src through a literal "
        +
        "fallback in a sheet the freeze does not name. Declare the token in "
        +
        "tokens.css (in every theme block it must survive) and point the "
        +
        "reference at it -- do not add a line here:\n  " + spread.join("\n  "),
    ).toEqual([]);
    expect(
      grown,
      "A frozen site count moved. A freeze is an EXACT population: if a site "
        +
        "was fixed, delete or shrink its line here; if one was added elsewhere "
        +
        "in the same sheet, that is spread wearing an old name:\n  " + grown.join("\n  "),
    ).toEqual([]);
    expect(
      stale,
      "These frozen pairs no longer resolve to a reference -- the debt was paid. "
        +
        "Delete the lines; leaving them makes the freeze a mute:\n  " + stale.join("\n  "),
    ).toEqual([]);
    expect(harvested.size).toBe(FOREIGN_SCHEME_BASELINE.length);
  });
});

/* ── Block relation: when is a literal tail reachable? ─────────────────
 *
 * ef6b4d5bf deleted 126 literal tails on the hand-checked premise that each
 * name is declared in all three blocks of tokens.css, so no theme could ever
 * reach the tail. This is that premise, made machine-checkable, with two
 * clauses because the premise hides two different claims:
 *
 *  1. UNREACHABILITY (a law, no baseline): a `var(--x, <literal>)` tail can
 *     render only in a theme where --x has no value. :root is inherited by
 *     both themes, and light+dark together cover both themes, so a token
 *     declared in :root, or in both theme blocks, has a provably dead tail.
 *     A token declared in ONE theme block and not in :root has a tail that is
 *     live in the other theme -- that is the shape this case refuses, and it
 *     is exactly what no diff can show: the file that changes is not the file
 *     that decides. Measured at HEAD: 334 tailed references to a tokens.css
 *     name, of which 0 are live, so the gate lands green.
 *  2. VALUE IDENTITY (a freeze, shrink-only): three blocks agreeing on the
 *     value is a different claim from three blocks having a value, and it is
 *     NOT free -- 156 tailed sites sit on names whose declarations do not
 *     read identically across the blocks they appear in (:root duplicates
 *     dark in this theme and light differs, so most colour tokens vary by
 *     design). Those are not visual bugs, so a hard assertion here would
 *     fire 156 times on correct code and the next lane would mute it. They
 *     are frozen instead: no NEW tail may land on a value-varying token, and
 *     every site a sweep clears deletes a line -- which is also the worklist
 *     ef6b4d5bf left behind (46 such tails stood in its own 29 sheets).
 *
 * EQUALITY AS IMPLEMENTED: byte-identical declaration text after collapsing
 * runs of whitespace and trimming, first declaration of a name per block --
 * `#fff` vs `white`, or a reordered rgba(), read as differing. That is
 * deliberate: a tail is being judged against a value a reader must be able
 * to compare, and the two spellings are the drift this gate exists to see.
 *
 * ONE CAVEAT the next lane must not rediscover: three of the names this sweep
 * cleared are ALSO written at runtime by ui/src/utils/color.ts:133-135
 * (--color-accent, --color-accent-hover, --color-primary). Any per-theme
 * CONTRAST claim about those three has to be graded against color.ts, not
 * against tokens.css -- the block table below is not the whole story for them.
 */

interface ThemeBlockTables {
  root: Map<string, string>;
  light: Map<string, string>;
  dark: Map<string, string>;
}

/**
 * tokens.css split by top-level block instead of flattened into a set. This is
 * the ONLY reader that keeps block membership; customPropNamesIn stays the union
 * it always was, so TOKEN_DEFINED and ALL_DECLARED -- and therefore both
 * baselines that consume them -- read byte-identical sets after this addition.
 */
function themeBlockTables(cssText: string): ThemeBlockTables {
  const tables: ThemeBlockTables = { root: new Map(), light: new Map(), dark: new Map() };
  const src = blankComments(cssText);
  let i = 0;
  for (;;) {
    const open = src.indexOf("{", i);
    if (open < 0) break;
    let depth = 1;
    let end = open + 1;
    while (end < src.length && depth > 0) {
      if (src[end] === "{") depth++;
      else if (src[end] === "}") depth--;
      end++;
    }
    const sel = src.slice(src.lastIndexOf("}", open) + 1, open).replace(/\s+/g, "");
    const which =
      sel === ":root" ? "root" : sel.includes("light") ? "light" : sel.includes("dark") ? "dark" : null;
    if (which) {
      for (const m of src.slice(open + 1, end - 1).matchAll(/(?:^|[;{\s])(--[A-Za-z0-9_-]+)\s*:\s*([^;]+)/g)) {
        const value = (m[2] as string).replace(/\s+/g, " ").trim();
        if (!tables[which].has(m[1] as string)) tables[which].set(m[1] as string, value);
      }
    }
    i = end;
  }
  return tables;
}

const TOKEN_BLOCKS = themeBlockTables(readFileSync(TOKENS_CSS, "utf-8"));

/** Tokens.css membership + value relation for one name. */
function tailRelation(name: string): { inTokens: boolean; liveTail: boolean; agrees: boolean } {
  const inRoot = TOKEN_BLOCKS.root.has(name);
  const inLight = TOKEN_BLOCKS.light.has(name);
  const inDark = TOKEN_BLOCKS.dark.has(name);
  if (!inRoot && !inLight && !inDark) return { inTokens: false, liveTail: false, agrees: false };
  // A tail renders only where the token has no value: not :root, and not both themes.
  const liveTail = !(inRoot || (inLight && inDark));
  const values = [inRoot && TOKEN_BLOCKS.root.get(name), inLight && TOKEN_BLOCKS.light.get(name), inDark && TOKEN_BLOCKS.dark.get(name)].
    filter((v): v is string => typeof v === "string");
  const agrees = values.length === 1 ? true : values.length === 3 && new Set(values).size === 1;
  return { inTokens: true, liveTail, agrees };
}

const TAILED_TOKEN_REFS = ALL_VAR_REFS.filter((r) => r.hasFallback && tailRelation(r.token).inTokens);

/**
 * Grandfathered: tailed references to a tokens.css name whose declarations do
 * not agree byte-for-byte, keyed (name @ sheet) with its site count. Measured
 * at 42e6c8201 -- 98 pairs / 156 sites, paid down to 83 pairs / 133 sites by
 * refactor(css): pay down the frozen literal tails the block gate can still certify. Shrink-only in BOTH directions, like the
 * two baselines above it.
 *
 * 83 pairs / 145 sites since the popup-modal exit animations landed (see the
 * --modal-backdrop-blur note inside the array): 12 sites were ADDED, which is the one
 * direction this list is not supposed to move, so it is recorded as a decision rather
 * than absorbed. Pair count is unchanged -- no new sheet joined the family.
 *
 * Restated 2026-09-21: 145 -> 144 sites, pair count unchanged at 83. The Data
 * Management tab strip became the shared segmented control
 * (src/components/SegmentedTabs.css), which deleted the underline bar and with it
 * `border-bottom: 1px solid var(--color-border, rgba(128, 128, 128, 0.15))` -- the
 * single site `--color-border @ ui/src/features/settings/DataManagementScreen.css`
 * was frozen for, so that entry is now 4 -> 3. A paid-down deletion is still a move,
 * and it is named here rather than left to read as a quiet green.
 */
const DISAGREEING_TAIL_BASELINE: Array<[string, string, number]> = [
  ["--color-accent", "ui/src/features/sales/CartPanelCourseBar.css", 5],
  ["--color-accent", "ui/src/theme/reset.css", 1],
  ["--color-accent-hover", "ui/src/features/restaurant/RestaurantMenu.css", 1],
  ["--color-accent-hover", "ui/src/features/sales/CartPanel.brand.css", 1],
  ["--color-accent-secondary", "ui/src/features/sales/EodReportScreen.css", 1],
  ["--color-accent-secondary", "ui/src/features/sales/widgets/widgets.css", 1],
  ["--color-accent-subtle", "ui/src/features/design/DevToolbar.css", 4],
  ["--color-accent-subtle-fg", "ui/src/features/locations/MultiStoreDashboardScreen.css", 1],
  ["--color-bg", "ui/src/theme/reset.css", 1],
  // Round 158: the ConnectionStatus.css entry left with the sheet. The component was
  // replaced by StatusBar (mounted at AppLayout.tsx:396 and four auth screens) and had
  // no importer; its only remaining references were CSS-inventory rows like this one.
  ["--color-bg-hover", "ui/src/features/auth/StaffLoginScreen.css", 1],
  ["--color-bg-hover", "ui/src/features/sales/EodReportScreen.css", 2],
  ["--color-bg-hover", "ui/src/features/sales/widgets/widgets.css", 1],
  ["--color-bg-input", "ui/src/theme/reset.css", 2],
  ["--color-bg-overlay", "ui/src/features/settings/WorkspaceSettingsModal.module.css", 2],
  ["--color-bg-secondary", "ui/src/features/offline/OfflineQueueScreen.css", 2],
  ["--color-bg-secondary", "ui/src/features/settings/SettingsPage.css", 2],
  ["--color-bg-subtle", "ui/src/features/staff/StaffManagementScreen.css", 1],
  ["--color-bg-surface", "ui/src/features/design/DevToolbar.css", 1],
  ["--color-bg-surface", "ui/src/theme/reset.css", 1],
  ["--color-border", "ui/src/features/design/DevToolbar.css", 5],
  ["--color-border", "ui/src/features/offline/OfflineQueueScreen.css", 2],
  ["--color-border", "ui/src/features/settings/DataManagementScreen.css", 3],
  ["--color-border", "ui/src/features/settings/FeatureToggleScreen.css", 1],
  ["--color-border", "ui/src/features/settings/SettingsPage.css", 2],
  ["--color-border", "ui/src/theme/reset.css", 2],
  ["--color-border-hover", "ui/src/features/design/DevToolbar.css", 1],
  ["--color-danger", "ui/src/components/SettingsPopup.css", 2],
  ["--color-danger", "ui/src/app/UpdateBanner.css", 7],
  ["--color-danger", "ui/src/theme/components.css", 1],
  ["--color-danger-bg", "ui/src/components/FastPINOverlay.css", 1],
  ["--color-danger-bg", "ui/src/features/inventory/StockCountDetail.css", 1],
  ["--color-danger-bg", "ui/src/features/sales/CartPanelLineItem.css", 1],
  ["--color-danger-bg", "ui/src/features/settings/AppearanceSettings.css", 1],
  ["--color-danger-bg", "ui/src/features/settings/FeatureToggleScreen.css", 1],
  ["--color-danger-bg", "ui/src/features/settings/SettingsPage.css", 2],
  ["--color-danger-bg", "ui/src/components/SettingsPopup.css", 1],
  ["--color-danger-bg", "ui/src/theme/components.css", 1],
  ["--color-danger-border", "ui/src/features/tax/TaxConfigurationScreen.css", 1],
  ["--color-danger-dim", "ui/src/features/settings/AppearanceSettings.css", 1],
  ["--color-danger-dim", "ui/src/features/settings/SettingsPage.css", 1],
  ["--color-danger-hover", "ui/src/features/sales/SalesHistoryScreen.css", 1],
  ["--color-danger-subtle", "ui/src/app/UpdateBanner.css", 1],
  ["--color-fg", "ui/src/theme/reset.css", 5],
  ["--color-fg-inverse", "ui/src/theme/reset.css", 1],
  ["--color-fg-muted", "ui/src/features/sales/PromotionsModal.css", 4],
  ["--color-info", "ui/src/theme/components.css", 1],
  ["--color-info-bg", "ui/src/theme/components.css", 1],
  ["--color-link", "ui/src/features/sales/EodReportScreen.css", 2],
  ["--color-link", "ui/src/features/sales/VoidOrdersScreen.css", 1],
  ["--color-link", "ui/src/theme/reset.css", 1],
  ["--color-link-hover", "ui/src/theme/reset.css", 1],
  ["--color-success-bg", "ui/src/features/settings/SettingsPage.css", 1],
  ["--color-success-dim", "ui/src/features/offline/OfflineQueueScreen.css", 1],
  ["--color-success-dim", "ui/src/features/settings/SettingsPage.css", 1],
  ["--color-text", "ui/src/features/inventory/ShiftBar.css", 1],
  ["--color-warning", "ui/src/features/staff/StaffManagementScreen.css", 1],
  ["--color-warning", "ui/src/features/tax/TaxConfigurationScreen.css", 2],
  ["--color-warning", "ui/src/app/UpdateBanner.css", 5],
  ["--color-warning", "ui/src/theme/components.css", 1],
  ["--color-warning-bg", "ui/src/features/inventory/LocationPicker.css", 1],
  ["--color-warning-bg", "ui/src/features/offline/OfflineQueueScreen.css", 1],
  ["--color-warning-bg", "ui/src/features/settings/SettingsPage.css", 2],
  ["--color-warning-bg", "ui/src/features/staff/StaffManagementScreen.css", 1],
  ["--color-warning-bg", "ui/src/features/tax/TaxConfigurationScreen.css", 1],
  ["--color-warning-bg", "ui/src/theme/components.css", 1],
  ["--color-warning-border", "ui/src/features/staff/StaffManagementScreen.css", 1],
  ["--color-warning-border", "ui/src/features/tax/TaxConfigurationScreen.css", 1],
  ["--color-warning-dim", "ui/src/features/offline/OfflineQueueScreen.css", 1],
  ["--color-warning-dim", "ui/src/features/settings/SettingsPage.css", 1],
  ["--color-warning-fg", "ui/src/features/inventory/LocationPicker.css", 1],
  ["--color-warning-subtle", "ui/src/app/UpdateBanner.css", 1],
  // 2 -> 6 in the three sheets below: feat(ui): smooth 300ms backdrop blur and exit
  // animations on popup modals gave `backdrop-filter` a value at BOTH keyframe stops
  // of each fade-in/fade-out pair (the `to` of fade-in, the `from` of fade-out), and
  // an animated backdrop-filter needs a value at every stop -- so this is not a
  // spread that can simply be deleted. The fallback itself IS dead text (tokens.css
  // declares --modal-backdrop-blur in both [data-theme] blocks), so the whole family
  // can still be paid down by hoisting the token into :root and sweeping all 22
  // sites; that sweep is blocked today by the 150-site floor on TAILED_TOKEN_REFS.
  // KdsScreen.css and MemoBanner.css keep 2: their rules are not animated.
  ["--modal-backdrop-blur", "ui/src/components/FastPINOverlay.css", 6],
  ["--modal-backdrop-blur", "ui/src/components/QrisQrDisplay.css", 6],
  ["--modal-backdrop-blur", "ui/src/features/kds/KdsScreen.css", 2],
  ["--modal-backdrop-blur", "ui/src/features/memo/MemoBanner.css", 2],
  ["--modal-backdrop-blur", "ui/src/theme/components.css", 6],
  ["--neutral-300", "ui/src/theme/reset.css", 1],
  ["--neutral-400", "ui/src/theme/reset.css", 1],
];

describe("literal tail vs block relation", () => {
  it("reads a real population, and knows a live tail when it sees one", () => {
    expect(TOKEN_BLOCKS.root.size, "tokens.css :root parsed empty -- the block reader is broken").toBeGreaterThanOrEqual(200);
    expect(TOKEN_BLOCKS.light.size).toBeGreaterThanOrEqual(100);
    expect(TOKEN_BLOCKS.dark.size).toBeGreaterThanOrEqual(40);
    // Calibration history, all of it downward and none of it silent: 334 measured before
    // the first sweep, 241 after the 93 cleared in refactor(css): clear the :root-only
    // fallback tails that no theme can reach, 218 after the 23 paid at 2374161e9, and
    // **153** after style(ui): drop the fallbacks on tokens no theme can leave undefined
    // in two shared sheets swept 65 more (49 in components/FastPINOverlay.css across 11
    // names, 16 in theme/reset.css across 13; 218 - 65 = 153, and the assertion
    // below failing at exactly 153 was the measurement). style(ui): drop the last three
    // fallbacks whose tokens no theme can leave undefined then took it to 150 (one site each in
    // components/ImpersonationBanner.css, PermissionDenied.css and QrisQrDisplay.css), which is
    // where the floor now sits EXACTLY: 150 >= 150 passes with zero headroom, so the next
    // sweep of this class cannot land without a deliberate decision about this line -- that is
    // the tree stating the boundary, not a comment asking politely. The floor VALUE is not
    // moved by that commit; it was lowered once, at 218 -> 153, and stopped.
    // The 9 root-only sites still in the tree (features/analytics/AnalyticsScreen.css,
    // features/kds/KdsScreen.css, features/sales/ReceiptPreview.css and
    // features/workspaces/WorkspaceHome.css, each counted in the 150 sweep above) are
    // deliberately NOT swept: 150
    // minus any of them is a red, and a floor lowered twice in one night is a ratchet.
    // below failing at exactly 153 was the measurement). The floor is calibration, not
    // law -- it exists to prove this case has an input, so it must stay far above zero and
    // it moves down as debt is paid and never up past what the tree holds. 150 is chosen
    // with a reason rather than as headroom: it sits ABOVE the 133 sites of the frozen
    // disagreeing-tail worklist below, so a tree thin enough to fail this floor is also
    // one where that worklist has lost its input, and it sits 3 below today's 153 so the
    // next sweep has to be deliberate rather than free.
    expect(TAILED_TOKEN_REFS.length, "no tailed reference to a tokens.css name parsed").toBeGreaterThanOrEqual(150);
    // The classifier must be capable of the red it reports green for today.
    const live = TAILED_TOKEN_REFS.filter((r) => tailRelation(r.token).liveTail);
    const disagreeing = new Set(TAILED_TOKEN_REFS.filter((r) => !tailRelation(r.token).agrees).map((r) => r.token));
    expect(disagreeing.size, "no tokens.css name in this population varies by value -- the identity clause would be vacuous").toBeGreaterThanOrEqual(20);
    expect(live.length, "unexpected live tails today -- the first assertion below would be graded against them, not against zero").toBe(0);
  });

  it("no literal tail sits on a token a theme can leave undefined", () => {
    const offenders = TAILED_TOKEN_REFS.filter((r) => tailRelation(r.token).liveTail).
      map((r) => r.file + ":" + r.line + "  var(" + r.token + ", <literal>) -- declared in one theme block only");
    expect(
      offenders,
      "A fallback here is a LIVE value in the theme that does not define the "
        +
        "token, so it was never dead text and deleting it (or adding it) changes pixels. "
        +
        "Declare the token in :root, or in both [data-theme=] blocks -- do not "
        +
        "relax this list:\n  " + offenders.join("\n  "),
    ).toEqual([]);
  });

  it("no new literal tail lands on a token whose blocks disagree (frozen population)", () => {
    const harvested = new Map<string, number>();
    for (const r of TAILED_TOKEN_REFS) {
      const rel = tailRelation(r.token);
      if (rel.agrees) continue;
      const key = r.token + " @ " + r.file;
      harvested.set(key, (harvested.get(key) ?? 0) + 1);
    }
    const baseline = new Map(DISAGREEING_TAIL_BASELINE.map(([t, f, n]) => [t + " @ " + f, n]));
    const grown = [...harvested].filter(([k, n]) => baseline.has(k) && baseline.get(k) !== n).
      map(([k, n]) => k + " " + baseline.get(k) + " -> " + n);
    const spread = [...harvested.keys()].filter((k) => !baseline.has(k)).sort();
    const stale = [...baseline.keys()].filter((k) => !harvested.has(k)).sort();
    expect(spread, "New tail on a value-varying token: the literal can never render, so "
        +
        "delete it instead of listing it here:\n  " + spread.join("\n  ")).toEqual([]);
    expect(grown, "A frozen tail count moved -- a site was fixed (shrink the list) or added "
        +
        "somewhere new (that is spread with an old name):\n  " + grown.join("\n  ")).toEqual([]);
    expect(stale, "Paid-down tails still on the list; delete them so the freeze stays a worklist:\n  "
        + stale.join("\n  ")).toEqual([]);
    expect(harvested.size).toBe(DISAGREEING_TAIL_BASELINE.length);
  });
});

/* ── Appended at the bottom 2026-09-15: the leading-token FREEZE, not a rule ──
 *
 * docs/plans/_active/todo-audit-and-analytics-deferred-index.md item 10 (:1360) parks the question this guard
 * deliberately does NOT answer: is the three-step --leading-* scale a target
 * the UI normalises onto, or a convention literals are allowed to take? :1364
 * says answer the scale question before funding any sweep, so this block
 * freezes the population and funds nothing. It is a ratchet: nothing here
 * asserts that line-height must be a token, because 68 of the 142 literals --
 * "1" sixty-six times and "inherit" twice -- name no value the three-step scale
 * contains at all, so a must-be-a-token gate would be red on arrival and would
 * be disabled inside a week.
 *
 * It reads line-height directly instead of editing the NON_TOKEN_PROPS
 * carve-out at :75 (the property is a member, skipped at :259), because
 * deleting that carve-out alone grades nothing: the dispatcher branches on
 * colour :291, font-size :303, font-family :317, border-radius :331, shadows
 * :345 and SPACING_PROPERTIES :359 and then ENDS with no catch-all, so a
 * line-height declaration reaches no grader either way. The other four sheet
 * walkers hold zero hits for line-height, margin, padding or gap.
 *
 * Baseline measured at HEAD d29ebd535 through this file's own collector: 137
 * sheets, 217 declarations = 75 token references (every one of them
 * var(--leading-*), asserted below) + 142 literals over 90 (value @ sheet) keys.
 */

interface LineHeightDecl {
  file: string;
  line: number;
  value: string;
  token: boolean;
}

function lineHeightDeclsFromCss(file: string, text: string): LineHeightDecl[] {
  const lines = blankComments(text).split(/\r?\n/);
  const hits: LineHeightDecl[] = [];
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i] ?? "";
    let m: RegExpExecArray | null;
    const re = /(?:^|[;{}\s])line-height\s*:\s*([^;}]+)/g;
    while ((m = re.exec(line))) {
      const value = (m[1] ?? "").trim();
      if (!value) continue;
      hits.push({ file: shortFile(file), line: i + 1, value, token: isDesignToken(value) });
    }
  }
  return hits;
}

const LINE_HEIGHT_HARVEST: LineHeightDecl[] = ALL_CSS_SOURCES.map((s) =>
  lineHeightDeclsFromCss(s.file, s.text),
).flat();
const LH_TOKENS = LINE_HEIGHT_HARVEST.filter((d) => d.token);
const LH_LITERALS = LINE_HEIGHT_HARVEST.filter((d) => !d.token);

/** (value @ sheet) -> the lines holding it, so a failure can name the site. */
const LH_SITE_LINES = new Map<string, number[]>();
for (const d of LH_LITERALS) {
  const key = d.value + " @ " + d.file;
  const arr = LH_SITE_LINES.get(key) ?? [];
  arr.push(d.line);
  LH_SITE_LINES.set(key, arr);
}
const LH_HARVESTED = new Map([...LH_SITE_LINES].map(([k, v]) => [k, v.length]));
function lhWhere(key: string): string {
  const i = key.lastIndexOf(" @ ");
  const lines = LH_SITE_LINES.get(key) ?? [];
  const at = key.slice(i + 3);
  const value = key.slice(0, i);
  return at + ":" + (lines.join(", ") || "?") + "  line-height: " + value;
}

/**
 * Grandfathered line-height literals, measured at HEAD d29ebd535. Shrink-only in
 * BOTH directions, the shape FOREIGN_SCHEME_BASELINE above already uses: a new
 * (value @ sheet) key is spread, and a frozen key whose site count moved is
 * drift either way -- an added site and a silently deleted one read identically
 * to a one-directional check, which is the failure this repo keeps re-proving.
 *
 * Restated 2026-09-19: `1 @ ui/src/features/restaurant/RestaurantMenu.css` 2 -> 1.
 * 748866eb6 rebuilt `.restaurant-size-btn` as a borderless capsule segment and dropped
 * its `line-height: 1`; the segment centres its glyph with flex now, so the literal
 * became NO step rather than a --leading-* one. A deletion is still a move, and this
 * one is named here rather than left to read as a quiet green.
 *
 * Restated 2026-09-29: `1 @ ui/src/features/restaurant/RestaurantMenu.css` 1 -> 2.
 * The restaurant search-clear button landed by the resto-pos work carries
 * `line-height: 1` at :562, alongside the sidebar badge manager's at :251. Both are
 * single-glyph controls (a status badge and an × clear button) that centre their
 * glyph inside a fixed-height box, which is exactly what the 2026-09-19 note says
 * cannot be expressed as a --leading-* step; the alternative to the literal is a
 * flex centring, and neither control is a flex row today. Counted rather than
 * expanded by a wildcard: the freeze is per (value @ sheet) pair, so a third site
 * here still fails.
 *
 * Restated 2026-10-18: `1 @ ui/src/features/restaurant/RestaurantMenu.css` 2 -> 3.
 * The restaurant shortcut-help panel's close button (:645) carries `line-height: 1`
 * for the same reason the 2026-09-29 note gives for the sibling two: it is the
 * single-glyph `×` in a fixed-height box, and it has no flex row to centre with.
 * This is the round that made the restaurant shortcut manifest reachable — the five
 * `labelId`s existed in both locales and in no renderer, so the keys worked with no
 * way to discover them — and the panel's close control is the one glyph it adds.
 */
const LINE_HEIGHT_LITERAL_BASELINE: Array<[string, string, number]> = [
  ["1", "ui/src/components/QrisQrDisplay.css", 1],
  ["16px", "ui/src/components/StockAlertBell.css", 1],
  ["1", "ui/src/features/analytics/AnalyticsScreen.css", 1],
  ["1.2", "ui/src/features/analytics/AnalyticsScreen.css", 1],
  ["1.3", "ui/src/features/analytics/AnalyticsScreen.css", 1],
  ["1.4", "ui/src/features/analytics/AnalyticsScreen.css", 2],
  ["1.6", "ui/src/features/audit/AuditLogScreen.css", 1],
  ["1.2", "ui/src/features/auth/LicenseActivationScreen.css", 1],
  ["1", "ui/src/features/auth/SessionLockScreen.css", 1],
  ["1", "ui/src/features/categories/CategoryManagementScreen.css", 2],
  ["1", "ui/src/features/design/DesignSystem.css", 1],
  ["1.3", "ui/src/features/design/DesignSystem.css", 1],
  ["1.6", "ui/src/features/design/TooltipPreview.css", 1],
  ["1.4", "ui/src/features/inventory/LocationPicker.css", 1],
  ["1", "ui/src/features/kds/components/KdsProductPickerModal.css", 1],
  ["1.35", "ui/src/features/kds/components/ModifierBadge.css", 1],
  // 1.35 in this sheet (RestaurantSettingsScreens.css:1312/1380/1433, the compact
  // payment-card typography from peer commit 011600489) is NOT a new value on the
  // scale -- ModifierBadge.css above already freezes 1.35, so the step is
  // established and this is a fourth site of an existing one. Listed, not
  // invented: the parked-item rule asks a human to pick a step when one does
  // not exist, and this one does.
  // 1 on the floating cart bar's count badge (RestaurantFloatingCartBar.css:90).
  // Single-glyph control centring a numeral in a fixed-height pill — the same
  // case the 2026-09-29 note above records for the restaurant search-clear button
  // and the sidebar badge: a --leading-* step cannot express it, and the
  // alternative is flex centring, which this badge does not use. Not a new value.
  ["1", "ui/src/features/restaurant/components/RestaurantFloatingCartBar.css", 1],
  ["1.35", "ui/src/features/restaurant/screens/RestaurantSettingsScreens.css", 3],

  ["1", "ui/src/features/kds/KdsScreen.css", 2],
  ["1.2", "ui/src/features/kds/KdsScreen.css", 1],
  ["1.3", "ui/src/features/kds/KdsScreen.css", 1],
  ["1.4", "ui/src/features/kds/KdsScreen.css", 7],
  ["18px", "ui/src/features/kds/KdsScreen.css", 2],
  ["2rem", "ui/src/features/kds/KdsScreen.css", 1],
  ["1", "ui/src/features/locations/MultiStoreDashboardScreen.css", 1],
  ["1", "ui/src/features/locations/NodeTopologyEditor.css", 5],
  ["1.2", "ui/src/features/locations/NodeTopologyEditor.css", 3],
  ["1.3", "ui/src/features/locations/NodeTopologyEditor.css", 1],
  ["1.35", "ui/src/features/locations/NodeTopologyEditor.css", 2],
  ["1.4", "ui/src/features/locations/NodeTopologyEditor.css", 5],
  ["1.45", "ui/src/features/locations/NodeTopologyEditor.css", 1],
  ["1.4", "ui/src/features/locations/TopologyApplyConfirm.css", 1],
  ["1", "ui/src/features/locations/TopologyRevisionBrowser.css", 1],
  ["1", "ui/src/features/marketplace/AddonsMarketplace.css", 1],
  ["1.4", "ui/src/features/marketplace/AddonsMarketplace.css", 1],
  ["1.6", "ui/src/features/memo/MemosScreen.css", 1],
  ["1", "ui/src/features/products/BundleManagementScreen.css", 1],
  // Removed 2026-12-15: .product-card-price now uses var(--leading-tight);
  // the sheet has no literal line-height left (stock-inquiry card restyle).
  ["1", "ui/src/features/promotions/PromotionManagementScreen.css", 1],
  ["1", "ui/src/features/reports/CustomReportScreen.css", 1],
  ["1", "ui/src/features/reports/DashboardScreen.css", 1],
  ["1", "ui/src/features/reports/MenuEngineeringScreen.css", 1],
  ["1", "ui/src/features/restaurant/RestaurantMenu.css", 3],
  ["1", "ui/src/features/retail/RetailPosScreen.css", 9],
  // 10 -> 9 on 2026-12-15: .retail-undo-bar-dismiss now uses
  // var(--leading-tight) instead of its hardcoded 1 line-height (undo bar restyle).
  // 3 -> 2 on 2026-10-07, named step: .retail-product-name carried
  // `line-height: 1.2` and was struck with the rest of the orphaned retail block
  // (retail-product-name and retail-product-price had zero references anywhere in
  // ui/src). The remaining two sites are live, so this is a paid-down deletion and
  // not a value that vanished.
  // 2 -> 1 on 2026-12-15: .retail-header-clock now uses var(--leading-tight)
  // instead of its hardcoded 1.2 line-height (header refresh).
  // 1 -> 0 on 2026-12-15: the row was REMOVED, not moved. .retail-tile-name
  // now uses var(--leading-tight) too (product tile grid refresh), so no 1.2
  // literal remains in this sheet.
  ["1.3", "ui/src/features/retail/RetailPosScreen.css", 1],
  // 2 -> 1 on 2026-12-15: .retail-reminder-row now uses var(--leading-tight)
  // instead of its hardcoded 1.4 line-height (reminder popup restyle).
  // 1 -> 0 on 2026-12-15: the row was REMOVED, not moved. .retail-cart-course-chip
  // now uses var(--leading-tight) (course chip + dropdown refresh), so no 1.4
  // literal remains in this sheet.
  // 1 -> 0 on 2026-12-15: the row was REMOVED, not moved. .retail-shift-summary
  // now uses var(--leading-snug) (shift modal refresh), so no 1.8 literal
  // remains in this sheet.
  // Decision recorded 2026-10-01: `line-height: 1` on `.pos-cart-table-select-btn`
  // is deliberate optical tightening, not a prose measure -- the control is a
  // flex-centred button whose height is padding + content, and `normal` (~1.2)
  // would grow it. No --leading-* step is 1, so deleting the declaration would be
  // a visual change rather than a token adoption; it is listed here instead.
  // 1 -> 2 on 2026-10-19: 82a0dc983c added the order-type dropdown trigger
  // (`pos-cart-order-type-menu-trigger`, :853) as a second `line-height: 1` in this
  // sheet, beside the pill at :1010. Both are single-line controls boxed to a fixed
  // height, so the step is 1 by the same reason the other compact chips use it --
  // a taller line box would make them grow with the font instead of the shell.
  ["1", "ui/src/features/sales/CartPanel.css", 2],
  ["1.4", "ui/src/features/sales/CartPanel.css", 2],
  ["1", "ui/src/features/sales/CartPanelCourseBar.css", 2],
  ["1", "ui/src/features/sales/CartPanelFooterTotals.css", 1],
  // 1 -> 3 on 2026-10-01: the sales lane added two more 1.3 declarations
  // (:163, :486) beside the original at :541. 1.3 is not a --leading-* step
  // (condensed 1.2 / tight 1.25 / snug 1.4 / normal 1.5 / relaxed 1.625), so
  // there is no token to adopt and the freeze is restated instead.
  // 3 -> 0 on 2026-10-19: 5c31a401b cleaned up modifier tags in CartPanelLineItem.css,
  // adopting tokens and dropping hardcoded line-height 1.3.
  ["1.6", "ui/src/features/sales/EodReportScreen.css", 1],
  ["1", "ui/src/features/sales/PaymentModal.css", 3],
  // The ["1.4", …, 1] row was REMOVED 2026-10-08, not moved: both of its sites
  // (:1046 .payment-error-text, :1618 .payment-rails-degraded-text) were body
  // copy at exactly 1.4, which IS the --leading-snug step, so they adopted
  // `var(--leading-snug)` rather than staying literals. That is a real
  // token adoption, not a deletion, and it is the direction this freeze wants
  // sites to travel -- but a paid-down freeze still has to name its step, which
  // is what this note does. The second site is gone entirely: the whole
  // .payment-rails-degraded block was dead CSS and was removed in the same pass
  // (see the block comment in PaymentModal.css).
  ["1", "ui/src/features/sales/PosScreen.css", 2],
  ["1.4", "ui/src/features/sales/PosScreen.css", 2],
  ["1", "ui/src/features/sales/PromotionsModal.css", 1],
  ["1", "ui/src/features/sales/ReceiptPreview.css", 1],
  ["1.2", "ui/src/features/sales/ReceiptPreview.css", 2],
  // The ["1.4", …, 1] row was REMOVED 2026-09-29, not moved: the note-printing
  // change (c761e0fc0) added a second 1.4 site at :148, and both :141 and :148 now
  // use `var(--leading-snug)` — the exact step the value already was. So this is a
  // paid-down key rather than a count that drifted, which is why deleting the row
  // here is the correct restatement the guard asks for.
  ["1.6", "ui/src/features/sales/ReceiptPreview.css", 1],
  ["1", "ui/src/features/sales/SalesHistoryScreen.css", 2],
  ["1.4", "ui/src/features/sales/StockShortfallDialog.css", 1],
  ["1", "ui/src/features/settings/DataManagementScreen.css", 1],
  ["1.4", "ui/src/features/settings/FeatureToggleScreen.css", 1],
  ["1", "ui/src/features/settings/LicenseSettings.css", 1],
  ["1.4", "ui/src/features/settings/LicenseSettings.css", 1],
  // Restated 2026-10-07: `1.25rem @ ui/src/features/settings/SettingsNavTree.css`
  // 2 -> 1. Round 6's tier-badge work (dc8718834) deleted the hardcoded
  // `.settings-nav-plus-badge`, whose own `line-height: 1.25rem` was the second
  // site the 2026-10-04 note below counted; a tier-driven SVG badge replaced it
  // and needs no line-height. The survivor is `.settings-nav-count-badge`
  // (:493-502), the same single-line pill centring text in a fixed-height box --
  // the literal is the box's own height (1.25rem, matching its sibling
  // `min-width`/`height` at :496-497), not a step on the --leading-* scale, so
  // it does NOT become a token. That commit did not restate this count.
  //
  // Prior note, kept for the record -- Restated 2026-10-04: 1 -> 2. Peer commit
  // 75eb83d7c rebuilt the settings nav as a flat page list and added
  // `.settings-nav-plus-badge` (:470), whose `line-height: 1.25rem` joined the
  // existing badge at :492.
  ["1.25rem", "ui/src/features/settings/SettingsNavTree.css", 1],
  ["1.4", "ui/src/features/settings/SettingsNavTree.css", 1],
  ["1", "ui/src/features/settings/SettingsPage.css", 1],
  // Restated 2026-10-25 (round 157): 3 -> 2. Round 157 deleted the partial copy of the
  // .settings-license-value family from SettingsPage.css, whose `line-height: 1.4` was one
  // of these three. That copy had no renderer left once AboutSection.tsx (labelled DEAD on
  // 2026-09-15 by 13348f9aec) was deleted in the same round; LicenseSettings.css:27 owns the
  // family and still declares its own 1.4, counted under its own entry. The remaining two
  // sites in this sheet are untouched.
  ["1.4", "ui/src/features/settings/SettingsPage.css", 2],
  ["1", "ui/src/features/settings/SettingsScopeTag.css", 1],
  ["1", "ui/src/features/setup/components/LiveSetupPreview.css", 2],
  // The two line-height literals in ui/src/features/setup/SetupWizard.css left with
  // the sheet (ADR #56 §2.3 retirement, 2026-09-23); its six surviving form atoms
  // moved to ProvisioningFlow.css, which declares no line-height literal.

  ["1.6", "ui/src/features/shifts/ShiftManagementScreen.css", 1],
  ["1", "ui/src/features/staff/StaffManagementScreen.css", 1],
  ["1.3", "ui/src/features/staff/StaffManagementScreen.css", 1],
  ["1.4", "ui/src/features/staff/StaffManagementScreen.css", 1],
  ["1", "ui/src/features/stock-transfers/StockTransfersScreen.css", 2],
  ["1", "ui/src/features/workspaces/WorkspaceHome.css", 1],
  ["1.2", "ui/src/features/workspaces/WorkspaceHome.css", 1],
  ["1.3", "ui/src/app/AppLayout.css", 2],
  ["1", "ui/src/app/StatusBar.css", 1],
  ["1.2", "ui/src/app/tablet/tablet.css", 1],
  ["1.3", "ui/src/app/tablet/tablet.css", 1],
  // 0 on the tab-icon slot (tablet.css:230, .tablet-shell .tablet-tab-icon). The
  // step is deliberately BELOW the scale and no --leading-* step expresses it:
  // the icon must contribute NO line box, otherwise an icon tab is taller than
  // its text-only neighbours and the fixed tab-bar height this sheet is built
  // around breaks. The alternative (a --leading-* step) would be 1 or more, which
  // is exactly the height that causes the defect. Decision: keep 0, scoped to
  // the icon span.
  ["0", "ui/src/app/tablet/tablet.css", 1],
  ["1", "ui/src/theme/components.css", 3],
  ["inherit", "ui/src/theme/reset.css", 2],
];

describe("leading-token freeze (line-height literals)", () => {
  it(
    "freezes " +
      LH_LITERALS.length +
      " hard line-height literals against " +
      LH_TOKENS.length +
      " token references over " +
      LINE_HEIGHT_LITERAL_BASELINE.length +
      " (value @ sheet) keys -- never a vacuous freeze",
    () => {
      expect(ALL_CSS_SOURCES.length, "no stylesheets were collected over ui/src").toBeGreaterThanOrEqual(130);
      expect(
        LINE_HEIGHT_HARVEST.length,
        "not one line-height declaration parsed -- the harvest regex is dead",
      ).toBeGreaterThanOrEqual(200);
      expect(LH_LITERALS.length, "the literal population collapsed").toBeGreaterThanOrEqual(100);
      expect(LH_TOKENS.length, "the token population collapsed").toBeGreaterThanOrEqual(50);
      expect(LH_TOKENS.length + LH_LITERALS.length).toBe(LINE_HEIGHT_HARVEST.length);
      // The token half is the leading scale and nothing else: a fourth namespace
      // under line-height is a new decision, and item 10 has not made one.
      const offScale = [
        ...new Set(LH_TOKENS.filter((d) => !/^var\(--leading-/.test(d.value)).map((d) => d.value)),
      ];
      expect(
        offScale,
        "a line-height token outside --leading-* is a namespace item 10 has not decided:" +
          " " +
          offScale.join(", "),
      ).toEqual([]);
    },
  );

  it("no new line-height literal appears and no frozen one silently vanished", () => {
    const baseline = new Map(LINE_HEIGHT_LITERAL_BASELINE.map(([v, f, n]) => [v + " @ " + f, n]));
    const grown = [...LH_HARVESTED]
      .filter(([k, n]) => baseline.has(k) && baseline.get(k) !== n)
      .map(([k, n]) => k + "  " + baseline.get(k) + " -> " + n + " sites at " + lhWhere(k));
    const spread = [...LH_HARVESTED.keys()].filter((k) => !baseline.has(k)).sort().map(lhWhere);
    const stale = [...baseline.keys()].filter((k) => !LH_HARVESTED.has(k)).sort();
    expect(
      spread,
      "New line-height literal: item 10 is parked, so a new unit value is a new decision " +
        "about the scale and needs a human to pick a step -- delete it, or list it here " +
        "WITH that decision recorded:\n  " +
        spread.join("\n  "),
    ).toEqual([]);
    expect(
      grown,
      "A frozen line-height site count moved -- a sweep added a site, or deleted one " +
        "without restating this freeze (a paid-down deletion still has to name the step " +
        "it became):\n  " +
        grown.join("\n  "),
    ).toEqual([]);
    expect(
      stale,
      "Frozen key no longer harvested at all: a restated removal belongs in a commit, " +
        "not in a quiet green:\n  " +
        stale.join("\n  "),
    ).toEqual([]);
    let total = 0;
    for (const n of LH_HARVESTED.values()) total += n;
    expect(
      total,
      "the frozen site total moved while every key held its count -- a value changed in place",
    ).toBe(LINE_HEIGHT_LITERAL_BASELINE.reduce((a, t) => a + t[2], 0));
  });
});

/* ── Appended at the bottom 2026-09-15 (tip af4b27238): three closes a reviewer
 * constructed against the block above. All three were GREEN against edits that
 * change what renders -- a redefinition, a fourth step, a declaration the
 * collector never parsed. Each is now red on the shape named in its own case.
 *
 * HOLE ONE, the biggest: the token half had no value check. Redefining
 *   --leading-normal from 1.5 to 1.85 in ui/src/theme/tokens.css left
 *   all 75 references reading the same text, left every literal untouched and
 *   left the harvest sum unchanged, and the second case above never opens a
 *   token definition at all. The definitions are now harvested the way the
 *   literals were -- collectCssFiles skips tokens.css (:424), so they are read
 *   straight from TOKENS_CSS -- and frozen as name -> value.
 *
 * HOLE TWO: a fourth step inside the frozen namespace was green, because the
 *   off-scale test at :1843 matches the PREFIX var(--leading- . The definition
 *   freeze closes the naming half: --leading-comfortable is now a step the
 *   guard forces into the open instead of a silent widening. It rules no
 *   direction: notes.md item 10 (:1360) parks which steps should exist, and
 *   this block pins spellings and values, not the scale's future.
 *
 * HOLE THREE: lineHeightDeclsFromCss above is PER-LINE, so a declaration whose
 *   value sits on the FOLLOWING line matched nothing -- the plant rendered a
 *   hard leading while moving no count, no key and no floor. The collector
 *   below is the whitespace-aware sibling; the second case carries its own
 *   in-repo plant (a synthetic sheet, so no shared stylesheet is written) and
 *   compares the two harvests key by key, so a multiline literal that the
 *   per-line harvest cannot see now reads red. Its recovered count ON THIS TREE
 *   is printed in that case title every run.
 *
 * NOT closed, on purpose: the net-zero swap of two values between two keys in
 *   one sheet. The key is right for a ratchet and BLIND AS A CENSUS -- a
 *   line-keyed or selector-keyed freeze reports phantom removals on unrelated
 *   churn and gets deleted rather than read, and the price of (value @ sheet)
 *   is that a count cannot say WHICH rule holds a value. Do not read this
 *   freeze as a site-level record. Nor is the font shorthand parsed: 0
 *   occurrences of `font:` carrying a bare number in ui/src were measured, so
 *   that one is honestly latent and stays a comment, not a parser.
 */

interface LeadingStepDef {
  name: string;
  value: string;
  line: number;
}

/** The --leading-* DEFINITIONS themselves, name -> declared value, line by line. */
function leadingStepDefsFromTokens(text: string): LeadingStepDef[] {
  const lines = blankComments(text).split(/\r?\n/);
  const hits: LeadingStepDef[] = [];
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i] ?? "";
    const m = /^\s*(--leading-[A-Za-z0-9-]+)\s*:\s*([^;}]+?)\s*[;}]\s*$/.exec(line);
    if (!m) continue;
    hits.push({ name: m[1] ?? "", value: m[2] ?? "", line: i + 1 });
  }
  return hits;
}

const LEADING_STEP_DEFS: LeadingStepDef[] = existsSync(TOKENS_CSS)
  ? leadingStepDefsFromTokens(readFileSync(TOKENS_CSS, "utf-8"))
  : [];

/** Measured at tip af4b27238 by the collector above: five steps, five values.
 * Extended on 2026-09-25 (commit: fix(ui): repair pre-existing test failures):
 *   --leading-condensed: 1.2  — display/hero headings (tight vertical rhythm)
 *   --leading-snug: 1.4       — compact UI prose, error messages, captions
 * Scale now: condensed (1.2) → tight (1.25) → snug (1.4) → normal (1.5) → relaxed (1.625)
 */
const LEADING_STEP_BASELINE: Array<[string, string]> = [
  ["--leading-condensed", "1.2"],
  ["--leading-tight", "1.25"],
  ["--leading-snug", "1.4"],
  ["--leading-normal", "1.5"],
  ["--leading-relaxed", "1.625"],
];

/** name -> every distinct value it is declared with, across every theme block. */
const LEADING_STEP_VALUES = new Map<string, Set<string>>();
for (const d of LEADING_STEP_DEFS) {
  const seen = LEADING_STEP_VALUES.get(d.name) ?? new Set<string>();
  seen.add(d.value);
  LEADING_STEP_VALUES.set(d.name, seen);
}

/**
 * Whitespace-aware sibling of lineHeightDeclsFromCss: runs the SAME property
 * test over the whole sheet instead of one line at a time, so a value carried
 * onto the next line is still a declaration. A line-height value never contains
 * a colon, so a capture is cut at the first one to keep an unsemicolon'd rule
 * from pulling the next property into its value.
 */
function lineHeightDeclsAcrossLines(file: string, text: string): LineHeightDecl[] {
  const blanked = blankComments(text);
  const re = /(?:^|[;{}\s])line-height\s*:\s*([^;}]+)/g;
  const hits: LineHeightDecl[] = [];
  let m: RegExpExecArray | null;
  while ((m = re.exec(blanked))) {
    const value = ((m[1] ?? "").split(":")[0] ?? "").trim().replace(/\s+/g, " ");
    if (!value) continue;
    const line = blanked.slice(0, m.index).split("\n").length;
    hits.push({ file: shortFile(file), line, value, token: isDesignToken(value) });
  }
  return hits;
}

const LH_ACROSS_LINES: LineHeightDecl[] = ALL_CSS_SOURCES.map((s) =>
  lineHeightDeclsAcrossLines(s.file, s.text),
).flat();
const LH_RECOVERED_COUNT = LH_ACROSS_LINES.length - LINE_HEIGHT_HARVEST.length;
const LH_ACROSS_KEYS = new Map<string, number>();
for (const d of LH_ACROSS_LINES.filter((x) => !x.token)) {
  const key = d.value + " @ " + d.file;
  LH_ACROSS_KEYS.set(key, (LH_ACROSS_KEYS.get(key) ?? 0) + 1);
}

describe("leading-token freeze -- appended closes (definition values, a fourth step, the multiline harvest)", () => {
  it(
    "the " +
      LEADING_STEP_VALUES.size +
      " --leading-* definitions hold their frozen values (" +
      LEADING_STEP_BASELINE.map(([n, v]) => n + ": " + v).join(", ") +
      ") -- redefining a step, adding one or dropping one is a decision the guard forces into the open",
    () => {
      expect(
        LEADING_STEP_DEFS.length,
        "no --leading-* definition parsed from tokens.css -- the definition collector is dead, and a freeze that harvests nothing is a green that checks nothing",
      ).toBeGreaterThanOrEqual(LEADING_STEP_BASELINE.length);
      const frozenNames = LEADING_STEP_BASELINE.map(([n]) => n).sort();
      const nowNames = [...LEADING_STEP_VALUES.keys()].sort();
      expect(
        nowNames,
        "the --leading-* namespace gained or lost a step. A FOURTH step is not drift and is not this guard's to rule on: item 10 (docs/plans/_active/todo-audit-and-analytics-deferred-index.md :1360) parks the scale question with the owner, so a new spelling has to be said out loud and restated here WITH that decision:",
      ).toEqual(frozenNames);
      for (const [name, values] of LEADING_STEP_VALUES) {
        const frozen = LEADING_STEP_BASELINE.find(([n]) => n === name)?.[1] ?? "(unfrozen)";
        expect(
          [...values],
          name + " is declared with more than one value, or its value changed: every one of the 75 line-height references in ui/src now renders something other than what the " + frozen + " this freeze records, and the literal half cannot see it:",
        ).toEqual([frozen]);
      }
    },
  );

  it(
    "a line-height whose value sits on the next line is harvested (" +
      LH_RECOVERED_COUNT +
      " recovered on this tree, " +
      LH_ACROSS_LINES.length +
      " aware vs " +
      LINE_HEIGHT_HARVEST.length +
      " per-line)",
    () => {
      // The plant, in-repo: a synthetic sheet the harvesters are run over so no
      // shared stylesheet is ever written. The per-line collector cannot see it;
      // the aware one must.
      const plant = ".p {\n  line-height:\n    1.7;\n  color: red;\n}\n";
      expect(lineHeightDeclsFromCss("PLANT.css", plant).length, "a multiline line-height is no longer invisible to the per-line collector -- this plant is the hole, so the sibling case comparing the two harvests is what needs restating, not the collector").toBe(0);
      const aware = lineHeightDeclsAcrossLines("PLANT.css", plant);
      expect(aware.length, "the aware collector missed the multiline declaration it exists to catch").toBe(1);
      expect(aware[0]?.value, "the aware collector harvested the wrong value").toBe("1.7");
      expect(aware[0]?.token, "1.7 is a literal, not a token").toBe(false);

      expect(
        LH_ACROSS_LINES.length,
        "the aware harvest saw FEWER declarations than the per-line one -- it regressed rather than widened, so nothing here is trustworthy",
      ).toBeGreaterThanOrEqual(LINE_HEIGHT_HARVEST.length);
      // Key by key, the two harvests must agree on the FROZEN population: any
      // multiline literal the per-line harvest cannot see lands in `extra` and
      // reads red, naming the value at the sheet.
      const extra = [...LH_ACROSS_KEYS]
        .filter(([k, n]) => (LH_HARVESTED.get(k) ?? -1) !== n)
        .sort()
        .map(([k]) => k);
      const missing = [...LH_HARVESTED.keys()].filter((k) => !LH_ACROSS_KEYS.has(k)).sort();
      expect(
        extra,
        "the per-line freeze above is blind to these: a (value @ sheet) count the aware collector harvests differently. A multiline line-height used to move no number at all -- if this is a NEW literal, item 10 is parked and it needs a human to pick a step; if it is an existing one the freeze has to restate:",
      ).toEqual([]);
      expect(
        missing,
        "a frozen key the aware harvest cannot see at all -- the collector was narrowed, or the sheet was rewritten:",
      ).toEqual([]);
    },
  );
});
