/**
 * The controls a SCRIPT builds — the half of the accessibility rule that no
 * build output can show.
 *
 * `check-seo` check 13 and the twin in `__tests__/accessibility.test.ts` both
 * judge markup that EXISTS: dist for composed pages, the source for the HTML
 * that ships verbatim. Neither sees a control a script creates at runtime, and
 * that class is not small: `/admin/index.html` is a shell whose `#content`
 * `admin.js` fills in (39 `innerHTML` sites, one of them a live button), the
 * dashboard's search field, dialog inputs and range selector are built by the
 * `el(tag, cls, text)` factory, and `prototypes/app.js` builds two buttons with
 * `document.createElement`. Nothing in dist carries any of them.
 *
 * So this module judges what SOURCE can decide, and declares the rest rather
 * than passing it silently:
 *
 *   • `literals` — control markup written as a string, concatenations joined and
 *     non-literal operands kept as `{expr}`, so `'<button>' + t('retry') +
 *     '</button>'` is one element with content, named by its text. Only CODE is
 *     read: comments are stripped, and in a markup-bearing file (`.astro`,
 *     `.tsx`, `.html`) only the script regions are read, so a JSX attribute —
 *     `class="flex"`, which is a quoted string to a naive scanner — cannot be
 *     mistaken for markup.
 *   • `constructed` — `document.createElement('button')`, named where the
 *     element is used (`up.setAttribute('aria-label', …)`), or in the statement
 *     run when the call's result is not bound to a variable. An icon-only
 *     `innerHTML` is not a name: `innerHTML = '<svg …>'` is the shape that made
 *     the prototype's scroll-to-top button unnamed.
 *   • `factoryControls` — the call sites of a local element factory,
 *     `function el(tag, cls, text) { document.createElement(tag) … }`, when the
 *     tag is a literal: `el('button', 'btn', t('search'))` is named by that
 *     third argument, `el('input', 'input')` needs a name set beside it. This
 *     one arm reaches 46 of the dashboard's controls, none of which is a
 *     `createElement` call or a markup string.
 *   • `opaqueWrites` — markup written into the DOM from a VALUE rather than a
 *     literal (`box.innerHTML = donut.svg`, `tmp.innerHTML = html`). There is no
 *     string at that site to read, so before this arm existed the write produced
 *     no evidence at all: no literal, no control, nothing to report — which is
 *     how 22 sites across four files passed unseen while `UNJUDGEABLE` sat
 *     empty. It is evidence now, answerable only by a declaration in
 *     `OPAQUE_MARKUP` that names the SHAPES the file reads markup from. A
 *     partially literal right-hand side counts (`COPY_ICON + '<span>Copy</span>'`):
 *     the half this rule can read is judged, the half it cannot is declared.
 *     Each declared shape carries a `source`, because a declaration that names
 *     an expression is not the same as one that measured it: a `builder` is run
 *     and measured by the twin's probe, a `literal` is read in place by the arm
 *     above, and a `caller` shape is measured by nothing at all and must say
 *     where its markup comes from instead.
 *   • `NOT_OPERABLE` — controls that are real but deliberately unnamed, such as
 *     the off-screen textarea `AccountLicense` creates, focuses and removes to
 *     drive the execCommand clipboard fallback.
 *   • `UNJUDGEABLE` — files whose controls cannot be enumerated from source at
 *     all. It is EMPTY, and the honest reason is narrow: the dashboard's generic
 *     factory was the one entry and following its call sites closed that hole.
 *     It does NOT mean every file is decidable — an opaque write is decided by
 *     a declaration, not by extraction, and a control built by a script this
 *     walk never reads is neither. Emptiness here is a statement about the files
 *     walker sees, not about what the site builds.
 *
 * EVERY DECLARATION IS ENFORCED IN BOTH DIRECTIONS. A file that builds a control
 * must be judged or declared with a reason; a declaration whose file no longer
 * needs it is stale and fails; a tag this module cannot read is REPORTED rather
 * than skipped; an undeclared opaque write is reported with its line and
 * right-hand side; a shape a declared file writes but the declaration omits
 * fails, and a declared shape no write reads any more fails too. That last pair
 * is the difference between a declaration and a place to hide: the exemption is
 * for the expressions someone looked at, not for the file. A declared shape
 * must carry a source, and a `caller` shape must say where its markup comes
 * from, so no shape can look verified when nothing checked it.
 *
 * TWO CALLERS, ONE RULE, ONE SET OF FILES, ONE VERDICT. `scripts/check-seo.mjs`
 * runs `scriptControlVerdict()` as its check 14 — the gate's arm, and the only
 * post-build guard these controls have — while
 * `__tests__/script-controls.test.ts` is the twin, run by `npm test` before the
 * build. Both read the boundary from `SOURCE_ROOTS`/`SKIPPED_SEGMENTS` through
 * `collectScriptSources()`, so neither can judge a file the other does not, and
 * the gate takes its findings and its printed boundary from ONE pass, so a
 * finding cannot appear twice or in one place only. That matters: this module
 * previously exposed two verdict functions whose outputs overlapped, and the
 * gate called both, printing every script-control defect twice (`FAIL 2` for one
 * defect).
 *
 * What remains uncovered after that is stated in the gate's own output and in
 * the twin: the DOM `admin.js` builds behind its own login and API calls, which
 * needs a browser, a session and mocked endpoints — a harness too expensive to
 * be the gate — and any script outside `SOURCE_ROOTS`. A tag assembled from
 * variables, and markup from a value, are no longer in that list: they are
 * findings a declaration has to answer for.
 */

// The name rule itself comes from the accessibility module: one owner for "what
// counts as a name", applied to dist, to templates and to script literals alike.
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { unnamedControls } from './accessibility.ts';

import { codeOnly, lineAt } from './script-controls-lexer.ts';

import {
  NOT_OPERABLE,
  OPAQUE_MARKUP,
  UNJUDGEABLE,
  type Declaration,
  type MarkupDeclaration,
} from './script-controls-declarations.ts';

import {
  CONTROL_TAGS,
  controlEvidenceIn,
  factoryRegistry,
  type ControlEvidence,
  type LocalFactory,
  type SourceFile,
} from './script-controls-evidence.ts';

export {
  NOT_OPERABLE,
  OPAQUE_MARKUP,
  UNJUDGEABLE,
  type Declaration,
  type DeclaredShape,
  type MarkupDeclaration,
  type OpaqueWrite,
  type ShapeSource,
} from './script-controls-declarations.ts';

export type { ControlLiteral } from './script-controls-lexer.ts';

export {
  controlEvidenceIn,
  factoryRegistry,
  type ConstructedControl,
  type ControlEvidence,
  type FactoryControl,
  type LocalFactory,
  type SourceFile,
} from './script-controls-evidence.ts';

/**
 * The coverage boundary, in one place because two callers enforce it: the gate
 * (`scripts/check-seo.mjs`, check 14) and the twin
 * (`__tests__/script-controls.test.ts`). A root added here is judged by both; a
 * root missing here is judged by neither, so the limit is a declaration rather
 * than a silence. A path listed in `SKIPPED_SEGMENTS` is the same kind of
 * decision, and the summary the gate prints reports both.
 */
export const SOURCE_ROOTS = ['website/src', 'website/public', 'prototypes'];

/**
 * Path segments excluded from the walk. Matched against the key with a leading
 * slash, so a segment can be anchored at the start of a root-relative path
 * (`/website/public/dev/…`) as well as found in the middle (`/__tests__/…`).
 * Matching the raw key instead is what let the generated `public/dev` copy of
 * every prototype be walked a second time under a path a clean checkout does not
 * have — the same markup judged twice, and the file set depending on whether a
 * build had run.
 */
export const SKIPPED_SEGMENTS = [
  // The rule's own tests, and the twin's synthetic fixtures.
  '/__tests__/',
  // Generated: `prebuild` copies `prototypes/` here, so judging it would judge
  // the same markup twice under a path a clean checkout does not have.
  '/website/public/dev/',
  // Vendored: mdBook/rustdoc/TypeDoc output staged by scripts/import-portal.mjs.
  // Checks 12 and 13 exempt this same tree by page class (`vendored portal`),
  // and the reason is identical here — nobody edits generated vendor HTML to
  // satisfy this repository's accessibility rule, so a finding in it is a false
  // positive that blocks whoever ran the import script.
  '/website/public/docs-portal/',
];

/** The source extensions a control can be built from. */
const SOURCE_FILE = /\.(?:ts|tsx|js|jsx|astro|html?)$/;


const NAME_GAP =
  'never names it in the block that follows — no aria-label, title, textContent, text-bearing innerHTML or label it names';

/**
 * Where a control a script builds has no name, read off evidence already in
 * hand. Messages carry the line, so a failure points at the missing assignment
 * rather than at the file.
 */
function unnamedIn(evidence: ControlEvidence): string[] {
  const issues: string[] = [];
  for (const fragment of evidence.literals) {
    for (const message of unnamedControls(fragment.text).filter((issue) =>
      new RegExp(`<(${CONTROL_TAGS.join('|')})\\b`).test(issue),
    )) {
      issues.push(`line ${fragment.line}: ${message}`);
    }
  }
  for (const control of evidence.constructed) {
    if (control.named) continue;
    issues.push(`line ${control.line}: builds a <${control.tag}> with createElement and ${NAME_GAP}`);
  }
  for (const control of evidence.factoryControls) {
    if (control.named) continue;
    issues.push(`line ${control.line}: builds a <${control.tag}> through an element factory and ${NAME_GAP}`);
  }
  return issues;
}

/**
 * The same verdict for one file, parsed on its own — the per-file view the twin
 * asserts file by file. The aggregate path builds its evidence once for the
 * whole tree; this one exists so a failure can name a single file cheaply.
 */
export function scriptControlIssues(file: SourceFile, factories?: LocalFactory[]): string[] {
  return unnamedIn(controlEvidenceIn(file, factories));
}

const declared = (path: string, list: Declaration[]): Declaration | undefined =>
  list.find((entry) => entry.file === path);

/**
 * Every source file the boundary covers, read from disk.
 *
 * Paths are repo-relative with forward slashes, so a finding names the file a
 * reader can open and the two callers agree on a key. One walk, one skip list,
 * one extension list — a third caller cannot invent its own scope.
 */
export function collectScriptSources(repoRoot: string): SourceFile[] {
  const out: SourceFile[] = [];
  const walk = (absolute: string, relative: string): void => {
    for (const name of readdirSync(absolute).sort()) {
      const path = join(absolute, name);
      const key = `${relative}/${name}`;
      const probe = `/${key}/`;
      if (statSync(path).isDirectory()) {
        if (!SKIPPED_SEGMENTS.some((segment) => probe.includes(segment))) walk(path, key);
      } else if (SOURCE_FILE.test(name) && !SKIPPED_SEGMENTS.some((segment) => probe.includes(segment))) {
        out.push({ path: key, source: readFileSync(path, 'utf8') });
      }
    }
  };
  for (const root of SOURCE_ROOTS) walk(join(repoRoot, ...root.split('/')), root);
  return out;
}

/**
 * The paths a name declaration answers for. A declared file is held to its
 * declaration (is it still needed?) rather than judged by the name arm, so the
 * two callers must agree on which files those are — `AccountLicense` would
 * otherwise be reported as an unnamed control by the gate and silently skipped
 * by the twin.
 *
 * `OPAQUE_MARKUP` is deliberately NOT in this set: answering for a file's
 * unreadable markup strings is not a licence to stop naming the controls it
 * builds in code. `admin.js` is declared for its chart SVGs and still judged for
 * its 42 factory call sites.
 */
export const declaredFiles = (): Set<string> =>
  new Set([...UNJUDGEABLE, ...NOT_OPERABLE].map((entry) => entry.file));

/** The declaration that answers for a file's unreadable markup, if any. */
const declaredMarkup = (path: string): MarkupDeclaration | undefined =>
  OPAQUE_MARKUP.find((entry) => entry.file === path);

/** What a finding is about, so a caller can report the halves differently. */
export type FindingKind = 'name' | 'boundary' | 'opaque';

/** One verdict about one source file. */
export interface Finding {
  file: string;
  message: string;
  kind: FindingKind;
}

/**
 * What the printed boundary reports — the limit, as data rather than prose.
 *
 * Every number is the thing its name says. That is worth stating because the
 * pair this replaced was not: `opaqueFiles` counted DECLARATIONS, so a fifth
 * file writing markup nobody could read still printed "4 … 108 judged" — the
 * file was neither judged nor declared and the boundary said nothing about it.
 * `opaque.files` counts the files that write such markup, and the declaration is
 * a property of those files rather than a stand-in for counting them.
 */
export interface BoundarySummary {
  /** Files the walk produced. */
  walked: number;
  /** Of those, the ones the name arm judged — the rest are declared. */
  judged: number;
  /** Files a declaration answers for (`UNJUDGEABLE` + `NOT_OPERABLE`). */
  declared: number;
  /** The markup this rule could not read, counting files rather than promises. */
  opaque: {
    /** Files that write markup from a value at least once. */
    files: number;
    /** Of those, the ones a declaration covers. */
    declared: number;
    /** Of those, the ones reported because nothing covers them. */
    undeclared: number;
    /** Sites at which such markup is written. */
    sites: number;
  };
  /** Declared shapes by how their markup can be checked. */
  shapes: { builder: number; literal: number; caller: number };
  roots: string[];
  skipped: string[];
}

/** One pass over the tree: what each file yields, and the two verdicts from it. */
interface Survey {
  names: Finding[];
  gaps: Finding[];
  summary: BoundarySummary;
}

/**
 * The single pass every verdict comes from.
 *
 * It exists because the two halves used to be computed by two exports that each
 * re-derived the other's work: the gap list folded per-file name issues into
 * its own output while the name list produced them again, so the gate ran two
 * loops over identical data and printed every script-control defect TWICE (one
 * defect, `FAIL 2`). Here each file's evidence is built once and each verdict is
 * raised once, and the boundary the gate prints is derived from the same pass.
 */
function survey(files: SourceFile[]): Survey {
  const factories = factoryRegistry(files);
  const exempt = declaredFiles();
  const declaredShapes = OPAQUE_MARKUP.flatMap((entry) => entry.shapes);
  const ownBody = (file: string, at: number): boolean =>
    factories.some((factory) => factory.file === file && at >= factory.start && at <= factory.end);
  const names: Finding[] = [];
  const gaps: Finding[] = [];
  let declaredCount = 0;
  let opaqueFiles = 0;
  let opaqueDeclared = 0;
  let opaqueUndeclared = 0;
  let opaqueSites = 0;
  for (const file of files) {
    const evidence = controlEvidenceIn(file, factories);
    const unjudgeable = declared(file.path, UNJUDGEABLE);
    const notOperable = declared(file.path, NOT_OPERABLE);
    const markup = declaredMarkup(file.path);
    const gap = (kind: FindingKind, message: string): void => {
      gaps.push({ file: file.path, kind, message });
    };
    if (unjudgeable || notOperable) declaredCount += 1;
    // The count is of FILES THAT WRITE unreadable markup, not of declarations:
    // a fifth file doing so with no declaration is the case the old count could
    // not express, because it had no row to add to.
    if (evidence.opaqueWrites.length) {
      opaqueFiles += 1;
      if (markup) opaqueDeclared += 1;
      else opaqueUndeclared += 1;
      opaqueSites += evidence.opaqueWrites.length;
    }
    const builds =
      evidence.literals.length +
      evidence.constructed.length +
      evidence.partial.length +
      evidence.factoryControls.length +
      evidence.unresolvedCalls.length +
      evidence.untaggedCreates.length +
      evidence.opaqueWrites.length;
    if (!builds) {
      if (unjudgeable || notOperable || markup) {
        gap('boundary', 'is declared in script-controls.ts but no longer builds a control — remove the declaration');
      }
      continue;
    }
    if (unjudgeable) {
      if (!evidence.untaggedCreates.length && !evidence.unresolvedCalls.length && !evidence.opaqueWrites.length) {
        gap('boundary', 'is declared UNJUDGEABLE but everything it builds is decidable now — remove the declaration');
      }
      continue;
    }
    const unnamed = unnamedIn(evidence);
    if (notOperable) {
      if (!unnamed.length && !evidence.opaqueWrites.length) {
        gap('boundary', 'is declared NOT_OPERABLE but its controls are all named now — remove the declaration');
      }
    } else {
      for (const message of unnamed) names.push({ file: file.path, kind: 'name', message });
    }
    if (evidence.partial.length) {
      gap(
        'boundary',
        `writes control markup its own literal does not complete (line ${evidence.partial[0].line}) — judge it or declare the file in script-controls.ts`,
      );
    }
    // A factory's own `createElement(tag)` takes the tag as a parameter by
    // design — its call sites are what this rule judges — so it is not a gap.
    const untagged = evidence.untaggedCreates.filter((at) => !ownBody(file.path, at));
    if (untagged.length) {
      const code = codeOnly(file.source, file.path);
      gap(
        'boundary',
        `calls document.createElement with a tag that is not a literal (line ${lineAt(code, untagged[0])}) — declare the file in script-controls.ts`,
      );
    }
    if (evidence.unresolvedCalls.length) {
      gap(
        'boundary',
        `builds a control through an element factory whose tag is not a literal (line ${evidence.unresolvedCalls[0]}) — judge the call or declare the file in script-controls.ts`,
      );
    }
    // The markup this rule can never read. Undeclared, the first site is named —
    // which is the difference between a limit that is declared and one that is
    // silent, and the reason a live `box.innerHTML = someCard` is a finding
    // rather than a shrug.
    if (evidence.opaqueWrites.length) {
      if (!markup) {
        const first = evidence.opaqueWrites[0];
        gap(
          'opaque',
          `writes markup at line ${first.line} whose right-hand side is not a literal (\`${first.rhs}\`) — say what it builds and declare the file in OPAQUE_MARKUP`,
        );
      } else {
        const covered = new Set(markup.shapes.map((shape) => shape.name));
        const uncovered = evidence.opaqueWrites.find((write) => !covered.has(write.shape));
        if (uncovered) {
          gap(
            'opaque',
            `writes markup at line ${uncovered.line} from \`${uncovered.shape}\`, which the OPAQUE_MARKUP declaration for this file does not cover — judge the site or add the shape`,
          );
        }
      }
    }
    if (markup) {
      const written = new Set(evidence.opaqueWrites.map((write) => write.shape));
      const unused = markup.shapes.filter((shape) => !written.has(shape.name));
      if (unused.length) {
        gap(
          'opaque',
          `declares the shape${unused.length > 1 ? 's' : ''} ${unused.map((shape) => `\`${shape.name}\``).join(', ')} in OPAQUE_MARKUP but writes no markup from ${unused.length > 1 ? 'them' : 'it'} — remove ${unused.length > 1 ? 'them' : 'it'}`,
        );
      }
      // A `caller` shape is the one kind nothing here checks, so it has to name
      // where its markup comes from. Without that it reads exactly like a
      // `builder`, whose output the twin probes.
      const unexplained = markup.shapes.filter((shape) => shape.source === 'caller' && !shape.note);
      if (unexplained.length) {
        gap(
          'opaque',
          `declares \`${unexplained[0].name}\` as supplied by a caller without saying where from — a shape nothing checks has to say so`,
        );
      }
    }
  }
  return {
    names,
    gaps,
    summary: {
      walked: files.length,
      judged: files.filter((file) => !exempt.has(file.path)).length,
      declared: declaredCount,
      opaque: {
        files: opaqueFiles,
        declared: opaqueDeclared,
        undeclared: opaqueUndeclared,
        sites: opaqueSites,
      },
      shapes: {
        builder: declaredShapes.filter((shape) => shape.source === 'builder').length,
        literal: declaredShapes.filter((shape) => shape.source === 'literal').length,
        caller: declaredShapes.filter((shape) => shape.source === 'caller').length,
      },
      roots: SOURCE_ROOTS,
      skipped: SKIPPED_SEGMENTS,
    },
  };
}

/** Every unnamed control the boundary judges, attributed to the file it is in. */
export function nameIssues(files: SourceFile[]): Finding[] {
  return survey(files).names;
}

/**
 * Every file this rule cannot judge, and every declaration it no longer needs.
 * Both directions, so an exemption list cannot quietly become a place to hide.
 */
export function declarationGaps(files: SourceFile[]): Finding[] {
  return survey(files).gaps;
}

/**
 * The one verdict path. Every finding, exactly once, plus the boundary the gate
 * prints — raised in a single pass so the two can never disagree about a file.
 */
export function scriptControlVerdict(files: SourceFile[]): { findings: Finding[]; summary: BoundarySummary } {
  const done = survey(files);
  return { findings: [...done.names, ...done.gaps], summary: done.summary };
}
