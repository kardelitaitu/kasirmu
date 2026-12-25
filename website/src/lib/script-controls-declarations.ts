/**
 * The declarations half of the script-controls rule: files whose controls
 * cannot be enumerated from source, controls that are deliberately unnamed,
 * and markup written from a value, with the shapes each file reads it from.
 *
 * Split out of script-controls.ts (which keeps the extraction and verdict
 * logic) so the declaration data can be reviewed on its own. Every
 * declaration is enforced in both directions by `declarationGaps` there.
 */

/** Where a file's controls cannot be enumerated from source at all. */
export interface Declaration {
  file: string;
  reason: string;
}

export const UNJUDGEABLE: Declaration[] = [];

export const NOT_OPERABLE: Declaration[] = [
  {
    file: 'website/src/components/account/AccountLicense.tsx',
    reason:
      'a transient textarea for the execCommand clipboard fallback — created off-screen, focused, selected and removed in the same block, so no reader operates it as a control',
  },
];

/**
 * A markup write whose right-hand side this rule cannot read.
 *
 * `box.innerHTML = donut.svg` hands the DOM markup from a value, and there is
 * nothing at the write to judge: the string does not exist in the source. Before
 * this arm existed, such a site produced no evidence at all — zero literals,
 * zero names needed — so it was neither found nor reported, which is how 22
 * writes across four files went unseen (admin.js:255, prototypes/app.js:373 and
 * their neighbours).
 */
export interface OpaqueWrite {
  line: number;
  /**
   * The leading token of the right-hand side — `svgChart`, `donut`, `COPY_ICON`.
   * It is the unit a declaration answers for: a NEW right-hand side in a
   * declared file is a shape the declaration does not cover, so it fails and
   * someone has to look at it rather than inheriting the file's exemption.
   */
  shape: string;
  /** The right-hand side as written, collapsed for the message. */
  rhs: string;
}

/**
 * How a declared shape's markup can be checked — the difference between markup
 * this rule verifies and markup someone vouched for.
 *
 *   • `builder` — produced by a call. `script-controls.test.ts` holds a probe
 *     that runs the real builder under jsdom and measures its output with the
 *     same name rule, so a shape that starts emitting an unnamed control fails
 *     there, naming the shape and the file it is declared in.
 *   • `literal` — the markup is a literal in this same file, so the literal arm
 *     read it where it is written and reports a control found inside it.
 *   • `caller` — supplied at the write by whoever calls the function, so this
 *     rule cannot obtain it from the shape at all: nothing here checks it, and
 *     `note` is required to say where the content comes from instead.
 */
export type ShapeSource = 'builder' | 'literal' | 'caller';

/** One expression a file reads markup from, and how its markup can be checked. */
export interface DeclaredShape {
  /** The leading token of the right-hand side, as `opaqueWrites` reports it. */
  name: string;
  source: ShapeSource;
  /** Where a `caller` shape's markup comes from — required for that kind. */
  note?: string;
}

/**
 * Files whose markup arrives from a value, and the shapes they read it from.
 *
 * A declaration here says "these expressions build markup with no control in
 * it", and `declarationGaps` holds it to that in both directions — every opaque
 * write must be covered by a declared shape, and every declared shape must
 * still appear at a write, so neither half can drift into decoration. What the
 * shapes' `source` adds is which KIND of claim that is: a `builder` is measured
 * at runtime by the twin's probe, a `literal` is read in place, and a `caller`
 * is measured by nothing and has to say so.
 */
export interface MarkupDeclaration {
  file: string;
  shapes: DeclaredShape[];
  reason: string;
}

export const OPAQUE_MARKUP: MarkupDeclaration[] = [
  {
    file: 'website/public/admin/admin.js',
    shapes: [
      { name: 'svgChart', source: 'builder' },
      { name: 'svgBarChart', source: 'builder' },
      { name: 'svgStackedBars', source: 'builder' },
      { name: 'sparkline', source: 'builder' },
      { name: 'donut', source: 'builder' },
      { name: 'donut2', source: 'builder' },
    ],
    reason:
      'the dashboard charts, their lists and their legends — every one is an SVG or a legend string returned by the helpers in admin-utils.js, and the only controls in that markup are named where their own call site builds them',
  },
  {
    file: 'website/public/admin/admin-utils.js',
    shapes: [
      {
        name: 'icon',
        source: 'caller',
        note: 'the SVG a caller passes to `kpiC` for the span beside its own labelled element — the markup comes from the call site, not from this function',
      },
    ],
    reason: 'an icon into the span beside a button whose text is set on the button itself — an SVG string, no control in it',
  },
  {
    file: 'prototypes/app.js',
    shapes: [
      { name: 'ICON_BUSY', source: 'literal' },
      { name: 'ICON_DONE', source: 'literal' },
      { name: 'COPY_ICON', source: 'literal' },
      { name: 'CHECK_ICON', source: 'literal' },
      {
        name: 'html',
        source: 'caller',
        note: 'the parameter of `stripHtml`, which parses it into a detached div and returns its text — the markup is never inserted',
      },
    ],
    reason:
      'the icons the copy and save buttons swap between states, and `stripHtml` — a reader that parses markup into a detached div and returns its textContent, never inserting it',
  },
  {
    file: 'prototypes/kds-prototype.html',
    shapes: [
      { name: 'CARET_SVG', source: 'literal' },
      { name: 'cardHTML', source: 'literal' },
      { name: 'buckets', source: 'literal' },
      { name: 'COLOR_GROUPS', source: 'literal' },
    ],
    reason:
      'an SVG caret, the card builder whose own template literal is judged at its call site, and two `map` callbacks over constants whose template literals are judged where they are written',
  },
];

