#!/usr/bin/env node
/**
 * Per-article OG cards (1200x630 PNG) for guide + docs articles, generated
 * into dist/og/{guides,docs}/{locale}-{slug}.png during postbuild.
 *
 * Why: every page shared /og-image.png, so a guide shared on WhatsApp —
 * the actual market channel — showed a generic brand card instead of its
 * title. Templates point og:image at these paths (guide/docs [...slug]
 * routes); this script is the other half of that contract, so the path
 * scheme must change in both places or not at all.
 *
 * Tooling: sharp is already in the tree as Astro's image dependency (no
 * new dependency); it rasterizes the SVG below via librsvg. Text uses the
 * system sans — Inter ships as woff2, which librsvg/fontconfig cannot
 * load — so wrapping is estimated conservatively (wide average glyph)
 * to stay inside the card on both macOS (Helvetica) and Linux CI
 * (DejaVu Sans, the wider of the two). Output is deterministic for a
 * given title/locale/section on a given machine.
 */
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import sharp from 'sharp';
import { invokedAsMain } from '../../scripts/lib/entry-point.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const DIST = join(ROOT, 'dist');

const SECTIONS = [
  { kind: 'guides', label: { en: 'Guide', id: 'Panduan' } },
  { kind: 'docs', label: { en: 'Documentation', id: 'Dokumentasi' } },
];

export const escapeXml = (s) =>
  s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

/** Frontmatter title: quoted or bare, first `title:` inside the --- block. */
export function titleOf(markdown) {
  const block = markdown.match(/^---\n([\s\S]*?)\n---/)?.[1] ?? '';
  const raw = block.match(/^title:\s*(.+)$/m)?.[1]?.trim() ?? '';
  return raw.replace(/^"(.*)"$/, '$1').replace(/^'(.*)'$/, '$1');
}

/**
 * Greedy wrap by estimated glyph width. 58px bold sans averages ~0.55em
 * per character in DejaVu; 1040px of text width / 32px ≈ 32 chars, and
 * 30 keeps a margin. Long titles shrink a step instead of overflowing.
 */
export function wrapTitle(title) {
  const words = title.split(/\s+/);
  const lines = [];
  let line = '';
  for (const word of words) {
    if (line && (line + ' ' + word).length > 30) {
      lines.push(line);
      line = word;
    } else {
      line = line ? line + ' ' + word : word;
    }
  }
  if (line) lines.push(line);
  return lines.slice(0, 4);
}

export function cardSvg({ title, label }) {
  const lines = wrapTitle(title);
  const fontSize = lines.length > 2 ? 48 : 58;
  const lineHeight = fontSize * 1.18;
  const startY = 315 - ((lines.length - 1) * lineHeight) / 2;
  const tspans = lines
    .map((l, i) => `<tspan x="80" y="${Math.round(startY + i * lineHeight)}">${escapeXml(l)}</tspan>`)
    .join('');
  return `<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="630" viewBox="0 0 1200 630">
  <rect width="1200" height="630" fill="#0B3D91"/>
  <rect width="1200" height="630" fill="#1170EC" opacity="0.55"/>
  <rect x="80" y="72" width="72" height="10" rx="5" fill="#FECB2E"/>
  <text x="80" y="140" font-family="sans-serif" font-size="34" font-weight="700" fill="#FFFFFF">kasir.mu</text>
  <text font-family="sans-serif" font-size="${fontSize}" font-weight="700" fill="#FFFFFF">${tspans}</text>
  <text x="80" y="552" font-family="sans-serif" font-size="30" font-weight="600" fill="#FECB2E">${escapeXml(label)}</text>
</svg>`;
}

async function main() {
  if (!existsSync(DIST)) {
    console.error('og-images: no dist/ yet — run npm run build first');
    process.exitCode = 1;
    return;
  }
  let count = 0;
  for (const { kind, label } of SECTIONS) {
    for (const locale of ['en', 'id']) {
      const dir = join(ROOT, 'src/content', kind, locale);
      const outDir = join(DIST, 'og', kind);
      mkdirSync(outDir, { recursive: true });
      for (const file of readdirSync(dir).filter((f) => f.endsWith('.md')).sort()) {
        const slug = file.replace(/\.md$/, '');
        const title = titleOf(readFileSync(join(dir, file), 'utf8'));
        if (!title) throw new Error(`og-images: no title in ${kind}/${locale}/${file}`);
        const png = await sharp(Buffer.from(cardSvg({ title, label: label[locale] })))
          .png()
          .toBuffer();
        writeFileSync(join(outDir, `${locale}-${slug}.png`), png);
        count++;
      }
    }
  }
  console.log(`og-images: ${count} article cards -> dist/og/`);
}

if (invokedAsMain(process.argv[1], import.meta.url)) {
  main().catch((err) => {
    console.error(err);
    process.exitCode = 1;
  });
}
