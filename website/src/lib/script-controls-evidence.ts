/**
 * The evidence half of the script-controls rule: what one source file builds.
 *
 * Split out of script-controls.ts (which keeps the coverage boundary,
 * declarations enforcement, survey and verdict) so the extraction arms —
 * markup literals, `createElement` construction, local element factories and
 * opaque DOM writes — can be reviewed on their own. This layer reads source
 * through the lexer (`script-controls-lexer.ts`) and answers "what controls
 * does this file build, and are they named where they are built?"; it has no
 * opinion about declarations or findings, which is the verdict layer's job.
 * `SourceFile` lives here because every arm takes one; script-controls.ts
 * re-exports the public types and functions, so consumers keep importing the
 * API from the old path.
 */

// The name rule itself comes from the accessibility module: one owner for "what
// counts as a name", applied to dist, to templates and to script literals alike.
import { unnamedControls } from './accessibility.ts';

import {
  argumentsOf,
  blankLiteralContents,
  codeOnly,
  concatenationsIn,
  lineAt,
  matchBrace,
  matchParen,
  stringsIn,
  unescapeLiteral,
  type ControlLiteral,
} from './script-controls-lexer.ts';

import type { OpaqueWrite } from './script-controls-declarations.ts';

/** A literal element tag as a call argument: `'button'`, `"h2"`. */
const TAG_ARGUMENT = /^(['"])([a-zA-Z][a-zA-Z0-9]*)\1$/;

export const CONTROL_TAGS = ['button', 'a', 'input', 'select', 'textarea', 'summary'];
const CONTROL_OPEN = new RegExp(`<(${CONTROL_TAGS.join('|')})\\b`, 'i');

/** A control element whose closer is in the same fragment (or a void tag). */
const CONTROL_COMPLETE = /<(button|a|select|textarea|summary)\b[^>]*>[\s\S]*?<\/\1>/i;
const VOID_COMPLETE = /<(input)\b[^>]*>/i;

/** The DOM APIs a control-bearing string is written through. */
const DOM_WRITE = /(?:innerHTML|outerHTML|innerText|textContent)\s*[+]?=\s*$|insertAdjacentHTML\(\s*[^,]+,\s*$/;

/** A control built element by element, with the code that follows the constructor. */
export interface ConstructedControl {
  tag: string;
  line: number;
  /** From the constructor to the end of its statement run — where a name must be set. */
  block: string;
  /** Named where the element is used, or in the statement run when it is not bound. */
  named: boolean;
}

/** A control built by a local factory call, judged at the call site. */
export interface FactoryControl {
  tag: string;
  line: number;
  named: boolean;
}

/** What one source file builds. */
export interface ControlEvidence {
  literals: ControlLiteral[];
  constructed: ConstructedControl[];
  /** Offsets of `createElement()` calls whose tag is not a literal. */
  untaggedCreates: number[];
  /** Control markup whose element is never completed inside its own literal. */
  partial: ControlLiteral[];
  /** Controls built through a local `el(tag, …)` factory. */
  factoryControls: FactoryControl[];
  /** Lines where such a factory is called with a tag this arm cannot read. */
  unresolvedCalls: number[];
  /** Markup written into the DOM from a value this rule cannot read. */
  opaqueWrites: OpaqueWrite[];
}

/** A file to classify: its repo-relative path and its source. */
export interface SourceFile {
  path: string;
  source: string;
}

/** The markup of one control element, if the file writes one as a string. */
function controlLiteralsIn(code: string, path: string): { judged: ControlLiteral[]; partial: ControlLiteral[] } {
  const judged: ControlLiteral[] = [];
  const partial: ControlLiteral[] = [];
  for (const run of concatenationsIn(code)) {
    if (!CONTROL_OPEN.test(run.text)) continue;
    // In a `.ts`/`.tsx` file a control-bearing string is markup only when it is
    // written through a DOM property: a JSX attribute is a quoted string too,
    // and its value is not markup. In a plain script, markup strings are the
    // norm and there is no JSX to confuse them with.
    if (/\.(tsx|ts)$/.test(path) && !DOM_WRITE.test(code.slice(Math.max(0, run.start - 80), run.start))) continue;
    if (!CONTROL_COMPLETE.test(run.text) && !VOID_COMPLETE.test(run.text)) {
      partial.push({ text: run.text, line: run.line });
      continue;
    }
    judged.push({ text: run.text, line: run.line });
  }
  return { judged, partial };
}

/** `document.createElement('button')` with a literal tag, plus the block after it. */
function constructedControlsIn(code: string): { constructed: ConstructedControl[]; untaggedCreates: number[] } {
  const constructed: ConstructedControl[] = [];
  const untaggedCreates: number[] = [];
  const flat = blankLiteralContents(code);
  const CREATE = /document\.createElement\(\s*([^)]*?)\s*\)/g;
  CREATE.lastIndex = 0;
  let match: RegExpExecArray | null;
  while ((match = CREATE.exec(code))) {
    const literal = TAG_ARGUMENT.exec(match[1].trim());
    if (!literal) {
      untaggedCreates.push(match.index);
      continue;
    }
    const tag = literal[2].toLowerCase();
    if (!CONTROL_TAGS.includes(tag)) continue;
    const binding = bindingBefore(flat, match.index);
    // The block a name is set in: to the end of the statement run.
    const rest = code.slice(match.index + match[0].length);
    const stop = rest.search(/\n\s*\n/);
    constructed.push({
      tag,
      line: lineAt(code, match.index),
      block: rest.slice(0, stop === -1 ? 480 : stop),
      named: namesControl(code, match.index + match[0].length, binding),
    });
  }
  return { constructed, untaggedCreates };
}

/**
 * A local element factory: a function in the codebase that hands its own first
 * parameter to `document.createElement`, which is how `el(tag, cls, text)`
 * works in `admin-utils.js` and how every admin control is built.
 */
export interface LocalFactory {
  name: string;
  /** Parameter index whose argument becomes the element's text — a name. */
  nameParam?: number;
  line: number;
  /** Where the factory lives, and the span of its body. */
  file: string;
  start: number;
  end: number;
}

/**
 * Every factory in one file. `nameParam` is read off the body — the parameter
 * the factory assigns to `textContent` or `innerHTML` is the one a call site
 * names its control with.
 */
function factoriesIn(file: SourceFile): LocalFactory[] {
  const code = codeOnly(file.source, file.path);
  const flat = blankLiteralContents(code);
  const found: LocalFactory[] = [];
  const DECL = /(?:function\s+([A-Za-z_$][\w$]*)\s*\(|(?:const|let|var)\s+([A-Za-z_$][\w$]*)\s*=\s*(?:function\s*)?\()/g;
  DECL.lastIndex = 0;
  let match: RegExpExecArray | null;
  while ((match = DECL.exec(flat))) {
    const name = match[1] ?? match[2];
    const open = flat.indexOf('(', match.index + match[0].length - 1);
    const close = matchParen(flat, open);
    if (close === -1) continue;
    const params = argumentsOf(flat, open + 1, close).filter((p) => /^[A-Za-z_$][\w$]*$/.test(p));
    if (!params.length) continue;
    const brace = flat.indexOf('{', close);
    const end = brace === -1 ? -1 : matchBrace(flat, brace);
    if (end === -1) continue;
    const flatBody = flat.slice(brace, end);
    if (!new RegExp(`createElement\\(\\s*${params[0]}\\s*\\)`).test(flatBody)) continue;
    // Optional paren: a JSDoc cast (/** @type {string} */ (text)) blanks to (text).
    const assigns = new RegExp(`\\.(?:textContent|innerHTML)\\s*\\+?=\\s*\\(?\\s*(${params.join('|')})\\b`).exec(flatBody);
    found.push({
      name,
      nameParam: assigns ? params.indexOf(assigns[1]) : undefined,
      line: lineAt(code, match.index),
      file: file.path,
      start: brace,
      end,
    });
  }
  return found;
}

/** The factories across a set of files — one is defined in a shared helper. */
export function factoryRegistry(files: SourceFile[]): LocalFactory[] {
  return files.flatMap((file) => factoriesIn(file));
}

/** The attribute names that name an element, as source spells them. */
const NAME_ATTRIBUTES = 'aria-label|aria-labelledby|title';

/** The variable a call's result is bound to, when the call is `const x = f(`. */
function bindingBefore(flat: string, at: number): string | undefined {
  const before = flat.slice(Math.max(0, at - 160), at);
  return /(?:const|let|var)\s+([A-Za-z_$][\w$]*)\s*=\s*$/.exec(before)?.[1];
}

/**
 * Whether the code names the control built at `at`.
 *
 * The subject is the VARIABLE the element is bound to — `const el = …;` then
 * `el.setAttribute('aria-label', …)` — because "some `.textContent =` assignment
 * within the next 500 characters" is not the same claim: in `admin.js` the
 * grant dialog's selects and number fields sit four to a statement run, and a
 * block-scoped rule read the error line's `textContent` as their own name and
 * passed all of them. Where a call's result is not bound to a variable the
 * statement run is all there is, so that is what a name may be found in.
 */
function namesControl(source: string, at: number, binding?: string): boolean {
  const scope = binding ? source.slice(at) : source.slice(at, at + 480);
  const subject = binding ? `${binding.replace(/\$/g, '\\$')}\\s*\\.\\s*` : '';
  // Read on the raw scope, NOT on `blankLiteralContents`: the attribute name
  // this looks for is itself a string literal (`setAttribute('aria-label', …)`),
  // and blanking literal contents — which the innerHTML arm needs — erased it
  // and reported every named-by-setAttribute control as unnamed.
  if (new RegExp(`${subject}setAttribute\\(\\s*['"](?:${NAME_ATTRIBUTES})['"]`).test(scope)) return true;
  if (new RegExp(`${subject}(?:ariaLabel|ariaLabelledBy|title)\\s*=`).test(scope)) return true;
  if (new RegExp(`${subject}(?:textContent|innerText)\\s*[+]?=\\s*[^;\\s]`).test(scope)) return true;
  if (new RegExp(`${subject}htmlFor\\s*=`).test(scope)) return true;
  // `innerHTML` names the element only when the literal it is given carries
  // text: `innerHTML = '<svg …>'` is an icon, and an icon-only button is the
  // classic unnamed control.
  const literals = stringsIn(scope);
  for (const write of scope.matchAll(new RegExp(`${subject}innerHTML\\s*[+]?=`, 'g'))) {
    const next = literals.find((literal) => literal.start > write.index);
    if (next && visibleText(unescapeLiteral(next.text))) return true;
  }
  return false;
}

/** Whether a literal's markup carries text a reader hears (a name for a control). */
const visibleText = (literal: string): boolean =>
  unnamedControls(`<button>${literal}</button>`).length === 0;

/**
 * The controls a local factory builds, judged at each call site that passes a
 * literal control tag. This is the arm that reaches the admin dashboard: not
 * one of its controls is a `createElement` call or a markup string.
 */
function factoryControlsIn(
  code: string,
  factories: LocalFactory[],
): { judged: FactoryControl[]; unresolved: number[] } {
  const flat = blankLiteralContents(code);
  const judged: FactoryControl[] = [];
  const unresolved: number[] = [];
  for (const factory of factories) {
    const CALL = new RegExp(`(?<![\\w$.])${factory.name}\\s*\\(`, 'g');
    CALL.lastIndex = 0;
    let match: RegExpExecArray | null;
    while ((match = CALL.exec(flat))) {
      // The factory's own definition is not one of its call sites.
      if (/function\s+$/.test(flat.slice(Math.max(0, match.index - 12), match.index))) continue;
      const open = flat.indexOf('(', match.index + match[0].length - 1);
      const close = matchParen(flat, open);
      if (close === -1) continue;
      const args = argumentsOf(code, open + 1, close);
      const tag = TAG_ARGUMENT.exec(args[0] ?? '');
      if (!tag) {
        // Not decidable — the tag is a variable and this arm cannot follow it.
        // Recorded rather than skipped, so the limit is a gap it reports and an
        // author has to declare, instead of a silence nobody can see.
        unresolved.push(lineAt(code, match.index));
        continue;
      }
      if (!CONTROL_TAGS.includes(tag[2].toLowerCase())) continue;
      const nameArg = factory.nameParam === undefined ? undefined : args[factory.nameParam];
      const named =
        (nameArg !== undefined && !/^['"]{2}$/.test(nameArg) && nameArg !== 'undefined' && nameArg !== 'null') ||
        namesControl(code, close + 1, bindingBefore(flat, match.index));
      judged.push({ tag: tag[2].toLowerCase(), line: lineAt(code, match.index), named });
    }
  }
  return { judged, unresolved };
}

/**
 * The DOM APIs that take MARKUP rather than text. `textContent`/`innerText` are
 * deliberately absent: they cannot carry an element, so a value given to them is
 * not an unreadable control.
 */
const MARKUP_WRITE = /(?:innerHTML|outerHTML)\s*\+?=|insertAdjacentHTML\s*\(/g;

/**
 * Markup written into the DOM from a right-hand side this rule cannot read.
 *
 * The test is deliberately blunt, and blunt is the point: either the right-hand
 * side BEGINS with a string or template literal — which the literal arm above
 * has already read, controls and all — or it is a value, and nothing at this
 * write says what it contains. A partially literal right-hand side is opaque
 * too (`COPY_ICON + '<span>Copy</span>'`): the half this rule can read is judged,
 * the half it cannot is what the declaration answers for.
 *
 * The shape is the right-hand side's leading token, because that is the unit a
 * declaration can honestly claim: `svgChart(…)` and `donut.svg` in `admin.js`
 * are SVG strings, while a NEW expression in that same file is one nobody has
 * looked at, and inherits nothing from the file's declaration.
 */
function opaqueWritesIn(code: string): OpaqueWrite[] {
  const found: OpaqueWrite[] = [];
  MARKUP_WRITE.lastIndex = 0;
  let match: RegExpExecArray | null;
  while ((match = MARKUP_WRITE.exec(code))) {
    let cursor: number;
    if (match[0].endsWith('(')) {
      // `insertAdjacentHTML('beforeend', markup)` — the markup is the SECOND
      // argument, so the position has to be stepped over to reach it.
      const open = match.index + match[0].length - 1;
      const close = matchParen(code, open);
      const comma = code.indexOf(',', open);
      if (close === -1 || comma === -1 || comma > close) continue;
      cursor = comma + 1;
    } else {
      cursor = match.index + match[0].length;
    }
    while (code[cursor] === '(') cursor += 1;
    // To the end of the statement: a message that ran on into the NEXT write
    // says less about this one, and the line number already locates it.
    const rhs = code
      .slice(cursor, cursor + 64)
      .split(';')[0]
      .replace(/\s+/g, ' ')
      .trim();
    // A literal right-hand side is READ, not declared — and an empty one is not
    // markup at all.
    if (!rhs || /^['"`]/.test(rhs)) continue;
    const shape = /^[A-Za-z_$][\w$]*/.exec(rhs)?.[0];
    if (!shape) continue;
    found.push({ line: lineAt(code, match.index), shape, rhs: rhs.slice(0, 44) });
  }
  return found;
}

/**
 * What one file builds, from the code it contains. `factories` is the registry
 * for the whole codebase by default, because the factory a file calls is
 * usually defined in another one (`admin-utils.js`).
 */
export function controlEvidenceIn(file: SourceFile, factories?: LocalFactory[]): ControlEvidence {
  const code = codeOnly(file.source, file.path);
  const { judged, partial } = controlLiteralsIn(code, file.path);
  const { constructed, untaggedCreates } = constructedControlsIn(code);
  const { judged: factoryControls, unresolved: unresolvedCalls } = factoryControlsIn(
    code,
    factories ?? factoriesIn(file),
  );
  return {
    literals: judged,
    constructed,
    untaggedCreates,
    partial,
    factoryControls,
    unresolvedCalls,
    opaqueWrites: opaqueWritesIn(code),
  };
}
