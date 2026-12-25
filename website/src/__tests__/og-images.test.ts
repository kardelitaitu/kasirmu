import { describe, expect, it } from 'vitest';
// Plain .mjs script import, same as the sitemap-options test.
import { cardSvg, escapeXml, titleOf, wrapTitle } from '../../scripts/og-images.mjs';

/**
 * Unit pins for the OG card generator's pure helpers. The cards are
 * generated in postbuild from frontmatter titles, so the failure
 * modes worth pinning are textual: unescaped XML breaking the SVG
 * (librsvg rejects the whole card), a long Indonesian title wrapping
 * past the card, and frontmatter parsing mangling quoted titles.
 */
describe('og-images escapeXml', () => {
  it('escapes ampersand, angle brackets and quotes', () => {
    expect(escapeXml('Kasir & "POS" <terbaik>')).toBe(
      'Kasir &amp; &quot;POS&quot; &lt;terbaik&gt;',
    );
  });

  it('escapes the ampersand first, never double-escaping entities', () => {
    expect(escapeXml('a &lt; b')).toBe('a &amp;lt; b');
  });

  it('leaves plain titles untouched', () => {
    expect(escapeXml('Aplikasi Kasir Offline')).toBe('Aplikasi Kasir Offline');
  });
});

describe('og-images wrapTitle', () => {
  it('keeps a short title on one line', () => {
    expect(wrapTitle('Aplikasi Kasir Offline')).toEqual(['Aplikasi Kasir Offline']);
  });

  it('wraps a long Indonesian title within the line budget', () => {
    const title =
      'Cara Mengelola Stok dan Inventaris Toko Kelontong agar Tidak Kehabisan Barang';
    const lines = wrapTitle(title);
    expect(lines.length).toBeGreaterThan(1);
    expect(lines.length).toBeLessThanOrEqual(4);
    for (const line of lines) expect(line.length).toBeLessThanOrEqual(30);
    // No words dropped or reordered by the wrap.
    expect(lines.join(' ')).toBe(title);
  });

  it('caps runaway titles at four lines', () => {
    const lines = wrapTitle(Array.from({ length: 40 }, () => 'kasir').join(' '));
    expect(lines).toHaveLength(4);
  });
});

describe('og-images titleOf', () => {
  it('reads a bare frontmatter title', () => {
    expect(titleOf('---\ntitle: Offline POS App\ndescription: x\n---\nbody')).toBe(
      'Offline POS App',
    );
  });

  it('strips surrounding double quotes and keeps inner ampersands', () => {
    expect(titleOf('---\ntitle: "Kasir & POS: Panduan Lengkap"\n---\nbody')).toBe(
      'Kasir & POS: Panduan Lengkap',
    );
  });

  it('strips surrounding single quotes', () => {
    expect(titleOf("---\ntitle: 'Harga & Biaya Kasir'\n---\nbody")).toBe(
      'Harga & Biaya Kasir',
    );
  });

  it('ignores title-like lines in the body', () => {
    expect(titleOf('---\ndescription: x\n---\ntitle: Not Frontmatter')).toBe('');
  });

  it('returns empty when there is no frontmatter', () => {
    expect(titleOf('# Just a heading')).toBe('');
  });
});

describe('og-images cardSvg', () => {
  it('escapes the title and label into the SVG', () => {
    const svg = cardSvg({ title: 'Kasir & <POS>', label: 'Panduan' });
    expect(svg).toContain('Kasir &amp; &lt;POS&gt;');
    expect(svg).toContain('>Panduan<');
    expect(svg).not.toContain('<POS>');
  });

  it('shrinks the font for titles wrapping past two lines', () => {
    const long = cardSvg({
      title: 'Cara Mengelola Stok dan Inventaris Toko Kelontong agar Tidak Kehabisan',
      label: 'Panduan',
    });
    expect(long).toContain('font-size="48"');
    const short = cardSvg({ title: 'Kasir Offline', label: 'Guide' });
    expect(short).toContain('font-size="58"');
  });
});
