/**
 * The lexer half of the script-controls rule: source masking and literal
 * extraction, with no opinion about what a control is.
 *
 * Split out of script-controls.ts (which keeps the control evidence,
 * factory/opaque-write arms, declarations enforcement and verdict) so the
 * offset-preserving source reading can be reviewed on its own. Everything
 * here preserves character offsets and newlines, because the verdict layer
 * reports real file line numbers from the positions this layer returns.
 * `ControlLiteral` lives here because `RawLiteral` extends it;
 * script-controls.ts re-exports it, so consumers keep importing the public
 * API from the old path. No declarations or DOM semantics belong in this
 * module — it only answers "where is the code, and what literals does it
 * contain?".
 */

/** A control's markup written as a string literal, with the line it starts on. */
export interface ControlLiteral {
  text: string;
  line: number;
}

/** `file.ts` → `file.ts`; the file's own path decides how it is read. */
const isMarkupFile = (path: string): boolean => /\.(astro|tsx|html?)$/.test(path);

/**
 * Blank out everything that is not code, keeping every character's offset and
 * every newline — so a reported line number is the file's real one. Comments
 * are blanked too: a source comment that NAMES `<button>` is documentation, and
 * reading it as markup was this extractor's first bug.
 */
export function codeOnly(source: string, path: string): string {
  const masked = maskComments(source);
  if (!isMarkupFile(path)) return masked;
  // In a markup-bearing file, only the script regions can build DOM. For
  // `.astro` that is the frontmatter plus client `<script>` bodies; for `.html`
  // it is the `<script>` bodies; for `.tsx` the whole file is code (its markup
  // is JSX, which the twin's template arm already judges).
  if (/\.tsx$/.test(path)) return masked;
  const regions: [number, number][] = [];
  if (/\.astro$/.test(path)) {
    const frontmatter = /^---\r?\n([\s\S]*?)\r?\n---/.exec(masked);
    if (frontmatter) regions.push([frontmatter.index, frontmatter.index + frontmatter[0].length]);
  }
  // A script tag only opens a region at the start of a line: a `<script>`
  // mentioned mid-sentence in prose is not markup, and reading one as an
  // opening tag pulled a whole page template into the region it was judged in.
  for (const match of masked.matchAll(/^[ \t]*<script\b[^>]*>([\s\S]*?)<\/script>/gim)) {
    regions.push([match.index + match[0].indexOf('>') + 1, match.index + match[0].length - '</script>'.length]);
  }
  return regions.length ? blankOutside(masked, regions) : masked.replace(/[^\n]/g, ' ');
}

/**
 * Replace comments with spaces, preserving offsets and newlines.
 *
 * Block comments first, quote-agnostically: a `/* … *\/` cannot be entered by
 * accident. Line comments second, and quote-aware — where quote-awareness means
 * a `'` or `"` string ENDS AT ITS NEWLINE (as JS requires), which is what keeps
 * a regex literal such as `/'(x)'|`(y)`/` from opening a "string" that swallows
 * the rest of the file, comments included.
 */
export function maskComments(source: string): string {
  const out = source.split('');
  const blank = (from: number, to: number): void => {
    for (let j = from; j < to; j += 1) if (out[j] !== '\n') out[j] = ' ';
  };
  for (let i = 0; i < source.length - 1; i += 1) {
    if (source[i] === '/' && source[i + 1] === '*') {
      const close = source.indexOf('*/', i + 2);
      const stop = close === -1 ? source.length : close + 2;
      blank(i, stop);
      i = stop - 1;
    }
  }
  let cursor = 0;
  while (cursor < source.length) {
    const char = source[cursor];
    if (char === '/' && source[cursor + 1] === '/') {
      const end = source.indexOf('\n', cursor);
      const stop = end === -1 ? source.length : end;
      blank(cursor, stop);
      cursor = stop;
      continue;
    }
    if (char === "'" || char === '"') {
      const end = source.indexOf(char, cursor + 1);
      const lineEnd = source.indexOf('\n', cursor);
      cursor = end === -1 || (lineEnd !== -1 && end > lineEnd) ? (lineEnd === -1 ? source.length : lineEnd) : end + 1;
      continue;
    }
    cursor += 1;
  }
  return out.join('');
}

/** Blank everything outside the given offsets, keeping newlines. */
export function blankOutside(source: string, regions: [number, number][]): string {
  const keep = new Array(source.length).fill(false);
  for (const [start, end] of regions) for (let i = start; i < end; i += 1) keep[i] = true;
  return source
    .split('')
    .map((char, index) => (keep[index] || char === '\n' ? char : ' '))
    .join('');
}

export interface RawString {
  text: string;
  start: number;
  end: number;
}

/** The index of the backtick that closes the template literal opened at `start`. */
export function templateEnd(source: string, start: number): number {
  let depth = 0;
  for (let i = start + 1; i < source.length; i += 1) {
    const char = source[i];
    if (char === '\\') {
      i += 1;
      continue;
    }
    if (char === '$' && source[i + 1] === '{') {
      depth += 1;
      i += 1;
      continue;
    }
    if (char === '}' && depth > 0) {
      depth -= 1;
      continue;
    }
    // Only a backtick at the template's own level closes it — a nested
    // template inside `${…}` would otherwise end the outer literal early, and
    // in `kds-prototype.html` the card markup lives in exactly that shape.
    if (char === '`' && depth === 0) return i;
  }
  return source.length;
}

/** Every string and template literal, template expressions walked as one piece. */
export function stringsIn(source: string): RawString[] {
  const found: RawString[] = [];
  let i = 0;
  while (i < source.length) {
    const char = source[i];
    if (char === "'" || char === '"') {
      let j = i + 1;
      while (j < source.length && source[j] !== char && source[j] !== '\n') {
        if (source[j] === '\\') j += 1;
        j += 1;
      }
      if (j < source.length && source[j] === char) {
        found.push({ text: source.slice(i + 1, j), start: i, end: j + 1 });
        i = j + 1;
        continue;
      }
      i += 1;
      continue;
    }
    if (char === '`') {
      const end = templateEnd(source, i);
      found.push({ text: source.slice(i + 1, end), start: i, end: end + 1 });
      i = end + 1;
      continue;
    }
    i += 1;
  }
  return found;
}

export const unescapeLiteral = (text: string): string =>
  text.replace(/\\n/g, '\n').replace(/\\t/g, '\t').replace(/\\(['"`\\])/g, '$1');

export const lineAt = (source: string, index: number): number => source.slice(0, index).split('\n').length;

export interface RawLiteral extends ControlLiteral {
  start: number;
}

/**
 * The gap between two concatenated literals. It must START with a `+`, which is
 * the anchor that keeps unrelated statements from being folded into one
 * fragment, and it may carry exactly one operand — `+ t('retry') +` — which is
 * the name of half the controls these scripts build. A `;` or `{}` means a new
 * statement, so the gap stops being a concatenation; the 200-character bound is
 * what keeps a runaway match from swallowing a function body.
 *
 * A gap that fails is not fatal to the run: the caller looks at the NEXT
 * literal, because a failed gap is what an operand's own argument looks like
 * (`+ t('retry') +` holds a quoted string, and that string is a literal too).
 */
const OPERAND_ONLY = /^\s*\+\s*(?:[^;{}]{0,200}\s*\+\s*)?$/;

/** Every literal, with the literals concatenated to it folded into one fragment. */
export function concatenationsIn(source: string): RawLiteral[] {
  const literals = stringsIn(source);
  const runs: RawLiteral[] = [];
  let index = 0;
  while (index < literals.length) {
    const first = literals[index];
    let text = unescapeLiteral(first.text);
    let cursor = first.end;
    let last = index;
    for (let k = index + 1; k < literals.length; k += 1) {
      const gap = source.slice(cursor, literals[k].start);
      if (gap.length > 220) break;
      if (!OPERAND_ONLY.test(gap)) continue;
      text += '{expr}' + unescapeLiteral(literals[k].text);
      cursor = literals[k].end;
      last = k;
    }
    runs.push({ text, line: lineAt(source, first.start), start: first.start });
    index = last + 1;
  }
  return runs;
}

/** Replace every literal's CONTENT with spaces, keeping quotes and offsets. */
export function blankLiteralContents(code: string): string {
  const chars = code.split('');
  for (const literal of stringsIn(code)) {
    for (let i = literal.start + 1; i < literal.end - 1; i += 1) {
      if (chars[i] !== '\n') chars[i] = ' ';
    }
  }
  return chars.join('');
}

/** The index of the `)` matching the `(` at `open`, or -1. */
export function matchParen(code: string, open: number): number {
  let depth = 0;
  for (let i = open; i < code.length; i += 1) {
    if (code[i] === '(') depth += 1;
    else if (code[i] === ')') {
      depth -= 1;
      if (!depth) return i;
    }
  }
  return -1;
}

/** The index of the `}` matching the `{` at `open`, or -1. */
export function matchBrace(code: string, open: number): number {
  let depth = 0;
  for (let i = open; i < code.length; i += 1) {
    if (code[i] === '{') depth += 1;
    else if (code[i] === '}') {
      depth -= 1;
      if (!depth) return i;
    }
  }
  return -1;
}

/** Top-level arguments of a call, given the offsets of its parentheses. */
export function argumentsOf(code: string, from: number, to: number): string[] {
  const args: string[] = [];
  let depth = 0;
  let start = from;
  for (let i = from; i < to; i += 1) {
    const char = code[i];
    if (char === '(' || char === '[' || char === '{') depth += 1;
    else if (char === ')' || char === ']' || char === '}') depth -= 1;
    else if (char === ',' && !depth) {
      args.push(code.slice(start, i).trim());
      start = i + 1;
    }
  }
  const last = code.slice(start, to).trim();
  if (last) args.push(last);
  return args;
}

