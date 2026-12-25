// ── generate-records-index.mjs ─────────────────────────────────────────────
// Regenerates docs/records/README.md — the unified engineering-records
// registry — from the record files themselves, so the index never drifts
// as ADRs/audits are added.
//
// Each record contributes:
//   title   — first `#` heading (or YAML front-matter `title:` if present)
//   status  — `**Status:**`/`> **Status:**`/`Status:` line (or front-matter)
//   area    — derived from the filename slug keywords (see AREA_KEYWORDS),
//             overridable via YAML front-matter `area:`
//
// Usage:  node scripts/dev/generate-records-index.mjs          # write the index
//         node scripts/dev/generate-records-index.mjs --check   # drift guard, writes nothing
// Output: docs/records/README.md (header + conventions are regenerated too,
//         EXCEPT a leading `<!-- ... -->` audit stamp, which is carried over
//         verbatim — see leadingStamp() for why and what it does not cover)
//
// --check renders twice in-process, fails if the two renders differ (the
// determinism self-proof that makes its exit code meaningful), then compares the
// result against the committed file newline-normalized: exit 0 and one ok: line
// when fresh, exit 1 and a line-by-line diff summary on drift, never writing.
// Unknown arguments exit 2. Output is order-stable because every scan is either
// over an explicit list or sorted by filename — the records scan sorts readdir
// output on purpose, since a checker that moved rows with the filesystem order
// would fail at random. --check runs in scripts/check.sh ("records index
// freshness") and in dev-ci.yml#ci-docs-drift since 2026-09-23 (gates.json
// "records-index"), wired in the same change that repaired the snapshots/
// drift it was first run against.

import { readdirSync, readFileSync, statSync, writeFileSync, existsSync } from 'node:fs';
import { join, relative, basename, dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

// KASIRMU_RECORDS_ROOT points the whole generator at a throwaway docs tree; it exists
// so scripts/tests/test-records-index-escaping.sh can drive the live code instead of a
// copy of it. Unset, this is the repository root and nothing about a normal run changes.
const ROOT = process.env.KASIRMU_RECORDS_ROOT
  ? resolve(process.env.KASIRMU_RECORDS_ROOT)
  : join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const RECORDS = join(ROOT, 'docs', 'records');
const OUT = join(RECORDS, 'README.md');

// ── area keyword map (checked against the lowercase filename slug) ────────
// First match wins; order matters (most specific first).
const AREA_KEYWORDS = [
  ['research', ['research', 'forecasting', 'voice']],
  ['subscription', ['subscription', 'tier', 'trial', 'license', 'midtrans', 'paddle', 'billing']],
  ['payments', ['payment', 'stripe', 'qris', 'cash', 'settlement', 'gateway']],
  ['sync', ['sync', 'crdt', 'conflict', 'offline']],
  ['topology', ['topology', 'node-based', 'node-', 'warehouse-allocation', 'stock-routing', 'connection-gating', 'typed-connection', 'multi-terminal', 'peer-model']],
  ['inventory', ['inventory', 'warehouse', 'location', 'multi-location', 'stock']],
  ['kds', ['kds', 'kitchen']],
  ['loyalty', ['loyalty']],
  ['staff', ['staff', 'rbac', 'role', 'user-profile']],
  ['products', ['product', 'category', 'rack', 'attributes', 'popularity', 'context-menu']],
  ['money', ['money', 'currency', 'exchange', 'rounding', 'tax-rounding']],
  ['tax', ['tax', 'ppn', 'pb1']],
  ['reporting', ['reporting', 'report', 'analytics']],
  ['accessibility', ['accessibility', 'a11y', 'keyboard-shortcuts']],
  ['theming', ['theme', 'theming', 'shadow', 'css', 'whitelabel', 'branding']],
  ['ui', ['loading-states', 'empty-states', 'modal', 'ui-state', 'frontend', 'react', 'ux', 'tablet', 'table-management', 'dev-mock']],
  ['crm', ['crm', 'customer']],
  ['module-system', ['module-system', 'event-bus', 'module-registration', 'domain-module']],
  ['architecture', ['architecture', 'frontend-restructure', 'data-scope', 'panic-policy', 'tenancy', 'workspace-type', 'rust-backend']],
  ['security', ['audit-log', 'security', 'auth']],
  ['performance', ['performance']],
  ['plugin', ['plugin']],
  ['quality', ['code-quality', 'dev-experience', 'coverage']],
  ['release', ['release', 'ci', 'docker', 'updater', 'migration', 'deploy', 'vps']],
  ['database', ['database', 'migration', 'db-', 'sql']],
  ['observability', ['logging', 'error-handling', 'observability', 'diagnostics']],
  ['website', ['website', 'dashboard', 'admin-dashboard', 'user-dashboard', 'subdomain']],
  ['general', []],
];

function areaFromSlug(slug) {
  for (const [area, keys] of AREA_KEYWORDS) {
    if (keys.some((k) => slug.includes(k))) return area;
  }
  return 'general';
}

// ── tiny YAML-ish front-matter parser (title/status/area keys) ─────────────
function frontMatter(file) {
  const text = file.split(/[\r\n]+/);
  // Skip a leading HTML comment block before looking for `---`.
  //
  // The docs-auditor campaign stamps every record it audits with a
  // `<!-- Audit stamp: ... -->` comment on line 1. The ADRs it stamped then
  // carried their YAML BELOW that comment, and this reader required `---` on the
  // literal first line, so `num` became unreachable for exactly those files:
  // ADR #37, #38 and #47 fell out of the numbered table and were reclassified as
  // unnumbered records, which is how the freshness gate came to disagree with the
  // committed index by three rows while every input file was correct. A stamp is
  // provenance, not a front-matter delimiter, so it is stepped over rather than
  // treated as content. Only comments are skipped — any other leading text still
  // means "no front matter", which is the behaviour the rest of the tree relies on.
  let start = 0;
  if (text[0] !== '---') {
    let i = 0;
    let sawComment = false;
    while (i < text.length && /^\s*<!--/.test(text[i])) {
      sawComment = true;
      while (i < text.length && !/-->/.test(text[i])) i++;
      i++;
    }
    if (!sawComment || text[i] !== '---') return null;
    start = i;
  }
  let i = start + 1;
  const out = {};
  while (i < text.length && text[i] !== '---') {
    const m = text[i].match(/^([A-Za-z_-]+):\s*(.*)$/);
    if (m) out[m[1].toLowerCase()] = m[2].trim().replace(/^(['"])(.*)\1$/, '$2');
    i++;
  }
  return out;
}

function extractTitle(file, text) {
  // frontMatter() parses document TEXT, not a path — passing `file` here made
  // the front-matter title unreachable for every record (fallback to body heading).
  const fm = frontMatter(text);
  if (fm?.title) return fm.title;
  const m = text.match(/^#\s+(.+)$/m);
  return m ? m[1].replace(/\\r/g, '').trim() : basename(file).replace(/\.md$/, '');
}

function extractStatus(text) {
  const fm = frontMatter(text);
  if (fm?.status) return fm.status.replace(/\\r/g, '').trim();
  // Prefer the `> **Status:**` (audits) then `**Status:**` (ADRs), then bare `Status:`
  for (const re of [
    /^>\s*\*\*Status:\*\*\s*(.+)$/m,
    /^\*\*Status:\*\*\s*(.+)$/m,
    /^Status:\s*(.+)$/m,
  ]) {
    const m = text.match(re);
    if (m) return m[1].replace(/\\r/g, '').trim();
  }
  return '—';
}

function readRecord(filePath) {
  const text = readFileSync(filePath, 'utf8').replace(/\r/g, ''); // normalize CRLF
  const fm = frontMatter(text);
  const slug = basename(filePath).replace(/\.md$/, '').toLowerCase();
  return {
    file: filePath,
    slug: basename(filePath),
    // num comes from front matter (Option A phase 5) — the registry number
    // lives in the ADR, not a separate map. Absent → not a numbered ADR.
    num: fm?.num !== undefined ? parseInt(fm.num, 10) : undefined,
    title: extractTitle(filePath, text),
    status: extractStatus(text),
    area: fm?.area ?? areaFromSlug(slug),
  };
}

const md = (p) => p.replace(/\\/g, '/');

function relFromRecords(filePath) {
  return md(relative(RECORDS, filePath));
}

// ── content safety for interpolated cells (precedent: relFromRecords) ───────
// Every title, status and area cell is text a record's author wrote, dropped into
// a markdown link label and a table cell. Left raw, a single "]" in a scraped
// heading closes the label early and the rest of the line renders as a link to a
// filename that does not exist — the mechanism behind a JOURNAL row appearing to
// point at JOURNAL-TAMPERED.md, a file that has never existed in the tree. The
// href itself is path-derived (relFromRecords) and never author-supplied, so this
// is a display channel, not a write channel.
//
// Deliberately narrow, and measured: the corpus today has 94 generated links, of
// which 55 status cells contain "(" ")", so parentheses are NOT escaped — they
// cannot restructure a label that ends at "]", and escaping them would rewrite
// most of the index for no safety. Brackets, backslashes and pipes are the ones
// that can; a backtick can hide a bracket from a naive parser, so code spans go;
// a "]" inside a label is the whole exploit, so brackets are escaped rather than
// dropped, keeping the author's words readable.
const TITLE_MAX = 120; // a heading may be a sentence; an index row may not

function mdCell(text, cap) {
  let s = String(text);
  s = s.replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1'); // [t](u) -> t: a heading is not a label
  s = s.replace(/!?\[([^\]]*)\]/g, '$1'); // reference-style [t] -> t
  s = s.replace(/`/g, ''); // code spans can mask a label closer
  s = s.replace(/^#+[ \t]*/, ''); // a scraped heading marker is not text
  s = s.replace(/\\/g, '\\\\').replace(/[[\]]/g, '\\$&');
  s = s.replace(/\|/g, '\\|'); // a pipe would split the table cell
  s = s.trim();
  // The cap is a display rule for index LABELS, not a safety rule — an escaped
  // label cannot close early at any length — so it is applied to titles only.
  // Statuses are left whole: 5 of them exceed this, and truncating an audit
  // verdict to make the index prettier is not what the hazard asks for.
  const max = cap ?? 0;
  if (max > 0 && s.length > max) s = s.slice(0, max - 1).trimEnd() + '\u2026';
  return s;
}

// The single place this file builds a link out of document content. Every one of
// the seven interpolations below goes through it, because seven copies of
// "[title](href)" is the drift shape: fix one, six stay open.
const EMITTED_LINKS = [];
function linkCell(label, href) {
  const target = String(href);
  EMITTED_LINKS.push(target);
  return '[' + mdCell(label, TITLE_MAX) + '](' + target + ')';
}

// ── render ───────────────────────────────────────────────────────────────
// scan + emit are a pure function now: render() walks the documentation tree
// and returns the index TEXT plus the per-section counts. It never writes —
// the only write in this file is in main(), which is what lets --check render,
// compare, and exit without touching the working tree.
//
// STAMP PRESERVATION (added 2026-09-29). A leading HTML comment AND a trailing
// `> last audited …` footer are carried over verbatim from the committed file
// instead of being dropped. Why this is not a hole in "header + conventions are
// regenerated too" (:14): that contract is about the index this script AUTHORS —
// its title, its generated-by banner, its sections and rows. An audit stamp and
// its footer are not part of that; they are provenance about when a human last
// checked the page, and this script has no way to know them. Dropping them made
// the freshness gate and the audit campaign mutually exclusive: `2b345fea4`
// stamped the file, which turned `--check` red, and the gate's own remedy ("run:
// node scripts/dev/generate-records-index.mjs") then deleted the stamp — a loop that
// is silent because neither message mentions the other. The two ungated generated
// files (`docs/README.md` via scripts/dev/gen-summary.py, and the SEO review) both
// carry stamps today precisely because nothing compares them to a generator;
// preserving here gives this gated file the same reach.
// Only a LEADING `<!-- ... -->` block and a TRAILING `> last audited …` line are
// carried; anything else in the file is still fully regenerated, so a hand-edit
// in the body still fails the gate exactly as before.
const FOOTER_RE = /\n+> last audited [^\n]*\s*$/;

function leadingStamp(text) {
  const m = text.match(/^\s*(<!--[\s\S]*?-->)[ \t]*\r?\n/);
  return m ? m[1].replace(/\r\n/g, '\n') : null;
}

function trailingFooter(text) {
  const m = text.match(FOOTER_RE);
  return m ? m[0].replace(/\r\n/g, '\n').replace(/^\n+/, '') : null;
}

function render() {
  EMITTED_LINKS.length = 0; // one registry per render; --check renders twice
  // ── build sections ─────────────────────────────────────────────────────────
  const decisionsDir = join(ROOT, 'docs', 'decisions');
  const auditDir = join(ROOT, 'audit');
  const observabilityDir = join(ROOT, 'docs', 'observability');

  const numbered = [];
  const research = [];
  const phases = [];
  const audits = [];
  const docsAudits = [];
  const observability = [];

  if (existsSync(decisionsDir)) {
    // Scan the base directory AND the archived/ subdirectory (superseded /
    // re-scoped ADRs live there). Archived ADRs keep their number and title
    // but get an "Archived — " status prefix so the index shows their state.
    const scans = [['', false], ['archived', true]];
    for (const [sub, isArchived] of scans) {
      const dir = join(decisionsDir, sub);
      if (!existsSync(dir)) continue;
      for (const f of readdirSync(dir).filter((f) => f.endsWith('.md'))) {
        if (f === 'README.md' || f.endsWith('.status.md')) continue;
        const rec = readRecord(join(dir, f));
        if (rec.num !== undefined && Number.isFinite(rec.num)) {
          const statusFile = join(dir, f.replace(/\.md$/, '.status.md'));
          // Kept as data, not as pre-rendered markdown: the sibling link is composed at
          // the row site so the sanitiser runs exactly once per cell.
          numbered.push({
            ...rec,
            num: rec.num,
            status: isArchived ? `Archived — ${rec.status}` : rec.status,
            statusHref: existsSync(statusFile) ? relFromRecords(statusFile) : undefined,
          });
        } else if (f.includes('research')) {
          research.push(rec);
        } else {
          phases.push(rec);
        }
      }
    }
  }
  numbered.sort((a, b) => a.num - b.num);

  // ── audit section ──────────────────────────────────────────────────────────
  // After the sector reports were consolidated into docs/records/findings/audit-open-findings.md,
  // the registry points at that summary instead of the per-sector files. If the
  // `audit/` folder still exists (e.g. mid-migration), list its files; otherwise
  // emit the pointer to the consolidated summary.
  //
  // DECISION 2026-09-13, left in deliberately rather than repointed or deleted:
  // root `audit/` is gone — `0689d5652` (docs: unify audit + decision records, add
  // area tags + generator) deleted it and created docs/records/findings/audit-open-findings.md
  // in the same commit, which is also the commit that wrote this script. So the
  // existsSync() below has never been true in this file's history: the branch is
  // inert and the `else` is the live path. It is NOT a stale pointer to fix, and
  // deleting it is a different decision than a typo repair — the entry encodes what
  // the index claims exists, so it stays until whoever owns the audit records says
  // otherwise. The new `records` scan above is what actually covers that directory.
  if (existsSync(auditDir)) {
    for (const f of readdirSync(auditDir).filter((f) => f.endsWith('.md'))) {
      if (f === 'AUDIT_JULY_2026.md') continue;
      const rec = readRecord(join(auditDir, f));
      const num = parseInt(rec.slug, 10);
      audits.push({ ...rec, num: Number.isNaN(num) ? null : num });
    }
    audits.sort((a, b) => (a.num ?? 99) - (b.num ?? 99));
  }

  // ── one-off audit reports (docs/audits/) ───────────────────────────────────
  // Decision 2026-09-23 (documentation-audit follow-up): this directory was the
  // one class of records the "single entry point" never scanned. The audit/
  // collector above reads a root folder deleted in 0689d5652 (its own DECISION
  // note explains why that branch stays), so "0 audits" was permanent while
  // eleven real reports — frontend, seo, setup, skills, and the documentation
  // audit of the docs system itself — stayed invisible to the page that claims
  // to index ADRs, audits and system analyses. Same rules as the records scan:
  // recurse with readdir sorted at each depth so --check stays byte-stable, no
  // front matter required, status read from the record or the shared em-dash
  // (never invented). Area prefers the subdirectory — it carries the real topic
  // — and falls back to the filename keywords for files sitting at the root of
  // docs/audits/.
  const docsAuditsDir = join(ROOT, 'docs', 'audits');
  const collectAudits = (dir) => {
    const found = [];
    for (const f of readdirSync(dir).sort()) {
      const file = join(dir, f);
      if (statSync(file).isDirectory()) {
        found.push(...collectAudits(file));
      } else if (f.endsWith('.md')) {
        found.push(file);
      }
    }
    return found;
  };
  if (existsSync(docsAuditsDir)) {
    for (const file of collectAudits(docsAuditsDir)) {
      const rec = readRecord(file);
      const parts = file.split(/[/\\]/);
      const parent = parts[parts.length - 2];
      if (parent && parent.toLowerCase() !== 'audits') rec.area = parent;
      docsAudits.push(rec);
    }
  }

  if (existsSync(observabilityDir)) {
    for (const f of readdirSync(observabilityDir).filter((f) => f.endsWith('.md'))) {
      observability.push(readRecord(join(observabilityDir, f)));
    }
  }

  // ── records filed beside the index ─────────────────────────────────────────
  // docs/records/ was never an input until now: the generator writes its output
  // INTO this directory but only ever enumerated docs/decisions/, audit/ (if
  // present), docs/observability/ and the explicit `scattered` list above. Every
  // record parked here — measurement records, the journal, the standing audits —
  // has been missing from the one page that claims to be the entry point for it.
  // README.md is excluded the way the decisions scan excludes its own README, and the
  // filenames are sorted: a committed file must not depend on directory order, because
  // --check now compares it byte for byte. Load-bearing, not cosmetic. Front matter
  // overrides title/status/area.
  // Status is NOT scraped from the body here, unlike the other scans: these
  // files are journals and ledgers that contain many `Status:` lines belonging to
  // individual findings (JOURNAL.md's first one is an unrelated zone-filtering
  // note). Lifting the first of them into the index would put a claim in the
  // registry that the record does not make about itself. So: front-matter `status:`
  // if a record declares one, otherwise the same em-dash the other sections use
  // when there is no status.
  // RECURSIVE since 2026-09-23 (documentation audit P0-1): the dated records
  // were moved into docs/records/snapshots/ while this scan only read the
  // directory's top level, so the committed index kept seven rows whose hrefs
  // no longer resolved — and a refresh would have silently dropped the whole
  // set from the page that calls itself the entry point. readdir is sorted at
  // every depth so --check stays byte-stable regardless of filesystem order.
  const collectRecords = (dir) => {
    const found = [];
    for (const f of readdirSync(dir).sort()) {
      const file = join(dir, f);
      if (statSync(file).isDirectory()) {
        found.push(...collectRecords(file));
      } else if (f.endsWith('.md') && f !== 'README.md') {
        found.push(file);
      }
    }
    return found;
  };
  const records = existsSync(RECORDS)
    ? collectRecords(RECORDS).map((file) => {
        const rec = readRecord(file);
        const fm = frontMatter(readFileSync(file, 'utf8').replace(/\r/g, ''));
        rec.status = fm?.status ? fm.status.replace(/\r/g, '').trim() : '—';
        return rec;
      })
    : [];

  // ── scattered docs list — RETIRED 2026-10-02, empty and self-explanatory ────
  // This list once held 14 standalone audit reports by explicit path, because
  // they had no folder pattern to be found by. Two moves dissolved that problem:
  //
  //   1. B1 moved docs/archived/ wholesale into docs/records/ (see the tombstone
  //      at docs/archived/README.md). docs/archived/ is now a one-file stub.
  //   2. B2 folded docs/audits/ into docs/records/audits/, keeping its
  //      frontend/ seo/ setup/ skills/ subfolders.
  //
  // Every one of those 14 files therefore lives under docs/records/ now, and the
  // records scan walks that tree RECURSIVELY — so they are already indexed, and
  // were verified to be before this list was emptied. Repointing the entries at
  // their new paths would have indexed all 14 TWICE, once under Engineering
  // Records and once here. The honest end state is an empty list.
  //
  // Note the old code did not break when the paths went stale: the
  // .filter(existsSync) below dropped all 14 silently, so the section had been
  // reporting "0 scattered" for a while with no gate able to say why.
  const scattered = [];

  // ── emit ───────────────────────────────────────────────────────────────────
  const L = [];
  const row = (cells) => `| ${cells.join(' | ')} |`;

  L.push('# Engineering Records');
  L.push('');
  L.push('> **Generated by [`scripts/dev/generate-records-index.mjs`](../../scripts/dev/generate-records-index.mjs)** — do not edit by hand. Run `node scripts/dev/generate-records-index.mjs` after adding or changing a record.');
  L.push('');
  L.push('Unified registry for architectural decisions (ADRs), audits, verifications, measurement records and system analyses. `area` is derived from the record filename (overridable via YAML front-matter `area:`). Files live at their current paths; this index is the single entry point. Still-open audit findings live in [**Audit Open Findings**](./findings/audit-open-findings.md).');
  L.push('');

  // ── Numbered ADRs ──
  L.push('## Architectural Decision Records (`docs/decisions/`)');
  L.push('');
  L.push('### Numbered ADRs');
  L.push('');
  L.push(row(['#', 'Area', 'Title', 'Status']));
  L.push(row(['---', '---', '---', '---']));
  for (const r of numbered) {
    L.push(
      row([
        String(r.num),
        mdCell(r.area),
        linkCell(r.title, relFromRecords(r.file)),
        mdCell(r.status) + (r.statusHref ? ` (see ${linkCell('status', r.statusHref)})` : ''),
      ]),
    );
  }
  L.push('');

  // ── Research notes ──
  if (research.length) {
    L.push('### Research Notes');
    L.push('');
    for (const r of research) {
      L.push(`- **${mdCell(r.area)}** — ${linkCell(r.title, relFromRecords(r.file))}`);
    }
    L.push('');
  }

  // ── Phased implementation docs ──
  if (phases.length) {
    L.push('### Phased Implementation Docs');
    L.push('');
    const byArea = {};
    for (const r of phases) {
      (byArea[r.area] ??= []).push(r);
    }
    for (const [area, list] of Object.entries(byArea)) {
      L.push(`**${area}:**`);
      for (const r of list) {
        L.push(`- ${linkCell(r.title, relFromRecords(r.file))}`);
      }
      L.push('');
    }
  }

  // ── Records in this directory ──
  L.push('## Engineering Records (`docs/records/`)');
  L.push('');
  L.push(
    'Measurement records, journals and standing analyses filed beside this index. They are indexed by the',
  );
  L.push(
    'same scan that lists the other documentation directories; `README.md` itself is not a record.',
  );
  L.push('');
  L.push(row(['Area', 'Title', 'Status']));
  L.push(row(['---', '---', '---']));
  for (const r of records) {
    L.push(row([mdCell(r.area), linkCell(r.title, relFromRecords(r.file)), mdCell(r.status)]));
  }
  L.push('');

  // ── Audits ──
  if (audits.length) {
    L.push('## Audit Reports (consolidated)');
    L.push('');
    L.push(row(['#', 'Area', 'Title', 'Status']));
    L.push(row(['---', '---', '---', '---']));
    for (const r of audits) {
      L.push(row([r.num ?? '—', mdCell(r.area), linkCell(r.title, relFromRecords(r.file)), mdCell(r.status)]));
    }
    L.push('');
  } else {
    L.push('## Audit Reports');
    L.push('');
    L.push(`The per-sector audit reports were consolidated into [**Audit Open Findings**](./findings/audit-open-findings.md) (${existsSync(join(RECORDS, 'findings/audit-open-findings.md')) ? 'current' : 'generated — run the script again'}); fully-remediated sectors are closed by the commits recorded there.`);
    L.push('');
  }

  // ── One-off audit reports (docs/audits/) ───────────────────────────────────
  if (docsAudits.length) {
    L.push('## Audit Reports (`docs/audits/`)');
    L.push('');
    L.push(row(['Area', 'Title', 'Status']));
    L.push(row(['---', '---', '---']));
    for (const r of docsAudits) {
      L.push(row([mdCell(r.area), linkCell(r.title, relFromRecords(r.file)), mdCell(r.status)]));
    }
    L.push('');
  }

  // ── Scattered audit reports ──
  // Guarded like the docs/audits/ section above: an empty section is worse than an
  // absent one, because a reader cannot tell "nothing qualified" from "this class
  // does not exist any more". The list was emptied on 2026-10-02 when every file
  // it named moved under docs/records/ (and the generator started scanning that
  // tree recursively), so the header outlived its content by one commit.
  if (scattered.length) {
    L.push('## Scattered Audit Reports (`docs/`)');
    L.push('');
    for (const r of scattered) {
      L.push(`- **${r.area}** — [${r.title}](${relFromRecords(r.file)})`);
    }
    L.push('');
  }

  // -- Observability --
  // Guarded for the same reason as the section above. docs/observability/ was
  // retired on 2026-10-02 (its two reports moved to
  // docs/records/audits/observability/), and the unguarded header left a table
  // with a header row and no data beneath it.
  if (observability.length) {
    L.push('## System Analysis / Observability (docs/observability/)');
    L.push('');
    L.push(row(['Area', 'Title', 'Status']));
    L.push(row(['---', '---', '---']));
    for (const r of observability) {
      L.push(row([mdCell(r.area), linkCell(r.title, relFromRecords(r.file)), mdCell(r.status)]));
    }
    L.push('');
  }

  // ── Conventions ──
  L.push('## Conventions');
  L.push('');
  L.push('- **ADR naming:** `YYYY-MM-DD-adrNN-<slug>.md` in `docs/decisions/`');
  L.push('- **Audit records:** per-sector reports were consolidated into [`audit-open-findings.md`](./findings/audit-open-findings.md); open findings are tracked there');
  L.push('- **`area:` tag:** derived from the filename slug (see `AREA_KEYWORDS` in the generator); set `area:` in YAML front-matter to override');
  L.push('- **Status vocabulary:** ADRs use *proposed / accepted / implemented / superseded / re-scoped*; audits use *remediated / partially remediated / audited / open*');
  L.push('- **Adding a new record:** drop the file in the right folder, then run `node scripts/dev/generate-records-index.mjs`');
  L.push('- **Records under `docs/records/`:** every `.md` beneath it at any depth (snapshots/ included) except `README.md` is listed automatically — no front matter required, and no edit to this script needed');

  const text = L.join('\n') + '\n';
  const counts = [
    [numbered.length, 'ADRs'],
    [research.length, 'research'],
    [phases.length, 'phased'],
    [audits.length + docsAudits.length, 'audits'],
    [scattered.length, 'scattered'],
    [observability.length, 'observability'],
    [records.length, 'records'],
  ];
  // Carry the committed file's leading audit stamp and trailing audit footer,
  // if it has them. Read from disk on every render, so both of --check's renders
  // agree and the comparison stays a pure function of (tree, committed stamp).
  // A missing or stamp-less file yields nothing, so this is inert on a fresh clone.
  const committed = existsSync(OUT) ? readFileSync(OUT, 'utf8') : '';
  const stamp = leadingStamp(committed);
  const footer = trailingFooter(committed);
  const prefix = stamp ? stamp + '\n' : '';
  // `text` already ends in '\n'; the footer follows one blank line and is the
  // LAST line, with no trailing newline — matching what the audit campaign
  // writes and what this file carried when the gate was wired.
  const suffix = footer ? '\n' + footer : '';
  return { text: prefix + text + suffix, counts };
}

// ── main ───────────────────────────────────────────────────────────────────
// The contract mirrors scripts/db/generate-pg-migration.py --check, the closest
// neighbour among the verifiers in this directory: render, then prove the render
// is byte-stable by rendering a second time, compare against the committed
// file with newlines normalized, exit 1 on drift having written nothing, exit 0 with
// one ok: line when fresh. Unknown arguments are a usage error (2), not a
// silent fallback.
function main(argv) {
  const unknown = argv.filter((a) => a !== '--check');
  if (unknown.length) {
    console.error('usage: node scripts/dev/generate-records-index.mjs [--check]');
    console.error('  unknown argument(s): ' + unknown.join(' '));
    return 2;
  }

  const { text, counts } = render();
  const summary = counts.map(([n, k]) => n + ' ' + k).join(', ');

  if (argv.includes('--check')) {
    // Determinism self-proof, asserted in check mode only: the double render is
    // what makes an exit code trustworthy, so it runs where the exit code is read
    // as an assertion. Plain generation renders once and writes, exactly as it did
    // before, so a record file caught mid-write by another session can never fail
    // a writer that was only asked to refresh the index.
    const again = render();
    if (again.text !== text) {
      console.error('error: generator output is not deterministic across renders; refusing to assert anything');
      return 1;
    }
    const gen = text.replace(/\r\n/g, '\n');
    // Sanity leg, not determinism: --check could always prove the generator agrees
    // with itself and never once ask whether the result means anything. Every href
    // this run emitted came from a path on disk, so a link to a file that does not
    // exist is either a bug here or content that restructured a label — the
    // JOURNAL-TAMPERED.md shape. Author text can no longer create a target; assert it.
    const missingLinks = [...new Set(EMITTED_LINKS)].filter(
      (h) => !h.startsWith('http') && !existsSync(join(RECORDS, h)),
    );
    if (missingLinks.length) {
      console.error('error: generator emitted ' + missingLinks.length + ' link(s) to a path that does not exist:');
      for (const h of missingLinks.slice(0, 10)) console.error('  - ' + h);
      return 1;
    }
    const committed = (existsSync(OUT) ? readFileSync(OUT, 'utf8') : '').replace(/\r\n/g, '\n');
    if (committed === gen) {
      console.log('ok: docs/records/README.md matches the generator (' + summary + ')');
      return 0;
    }
    // ── Diff by content, not by position (RI-2) ──────────────────────────
    // This used to compare g[i] to c[i] index by index and seed the count with
    // |g.length - c.length|. One inserted row near the top of a sorted group
    // shifts every line after it, so a nine-line real change was reported as
    // hundreds of "differing lines" and the first ten shown pairs were noise.
    // A drift report nobody can read is a report nobody acts on, and the exit
    // code alone does not tell a reader WHICH row moved.
    //
    // Longest common prefix + longest common suffix is enough here: the index
    // is generated in stable sorted groups, so real drift is a small block
    // somewhere in the middle, not an interleaving. The middle is then exactly
    // the removed lines followed by the added lines — no pairing heuristics
    // and no position arithmetic that can silently miscount.
    const g = gen.split('\n');
    const c = committed.split('\n');
    let head = 0;
    while (head < g.length && head < c.length && g[head] === c[head]) head++;
    let tail = 0;
    while (
      tail < g.length - head &&
      tail < c.length - head &&
      g[g.length - 1 - tail] === c[c.length - 1 - tail]
    ) tail++;
    const removed = c.slice(head, c.length - tail);
    const added = g.slice(head, g.length - tail);
    const differing = removed.length + added.length;
    console.error(
      'error: docs/records/README.md has drifted from the generator (' +
        differing +
        ' differing lines; ' +
        g.length +
        ' generated vs ' +
        c.length +
        ' committed; first difference at line ' +
        (head + 1) +
        '). Generated is authoritative.\n' +
        'Never hand-edit the index — run: node scripts/dev/generate-records-index.mjs',
    );
    const LIMIT = 10;
    for (const line of removed.slice(0, LIMIT)) console.error('  - ' + line);
    if (removed.length > LIMIT) console.error('  - … ' + (removed.length - LIMIT) + ' more removed line(s)');
    for (const line of added.slice(0, LIMIT)) console.error('  + ' + line);
    if (added.length > LIMIT) console.error('  + … ' + (added.length - LIMIT) + ' more added line(s)');
    return 1;
  }

  writeFileSync(OUT, text, 'utf8');
  console.log('Wrote ' + OUT + ' (' + summary + ')');
  return 0;
}

process.exit(main(process.argv.slice(2)));
