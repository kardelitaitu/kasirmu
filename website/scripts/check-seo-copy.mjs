// Dictionary-driven rendered-copy checks for the SEO gate (checks 8, 9, 9b),
// split out of check-seo.mjs: the footer sitemap speaks the page's locale,
// docs articles link onward to the commercial pages with dictionary labels,
// and guides honour their target/commercialParent contract. Pure move from
// the gate script — same findings, same order, same messages; the caller
// supplies the page records and the finding sink.
import { readFileSync } from 'node:fs';
import { FOOTER_COLUMNS } from '../src/lib/footer-nav.ts';
import { SITE } from '../src/lib/site.ts';
import { collapse, decode } from './check-seo-parse.mjs';

/** Both locale dictionaries, read once; check 11 in the gate reuses them. */
export const DICTS = {
  en: JSON.parse(readFileSync(new URL('../src/i18n/en.json', import.meta.url), 'utf8')),
  id: JSON.parse(readFileSync(new URL('../src/i18n/id.json', import.meta.url), 'utf8')),
};

/** Dotted-path lookup against a dictionary; `undefined` when absent. */
export function resolveKey(dict, key) {
  return key.split('.').reduce((acc, part) => acc?.[part], dict);
}

const escapeRe = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const textOf = (markup) => collapse(decode(markup.replace(/<[^>]+>/g, ' ')));

// 8. Locale copy: the rendered footer sitemap must speak the page's locale.
//    Expected string sets come from the page's own dictionary, resolved through
//    the same key list the component renders (FOOTER_COLUMNS), so a label added
//    to one locale only is a finding rather than a silent fallback.
function footerExpected() {
  return Object.fromEntries(
    Object.keys(DICTS).map((locale) => {
      const dict = DICTS[locale];
      return [
        locale,
        {
          aria: resolveKey(dict, 'footer.sitemap'),
          headings: FOOTER_COLUMNS.map((column) => resolveKey(dict, column.heading)),
          labels: FOOTER_COLUMNS.flatMap((column) => column.links.map((link) => resolveKey(dict, link.label))),
        },
      ];
    }),
  );
}

function checkFooterField(page, field, rendered, expected, add) {
  const expectedSet = expected[field];
  const noun = field === 'headings' ? 'column heading' : 'link';
  const missingNoun = field === 'headings' ? 'column heading' : 'label';
  for (const text of rendered[field]) {
    if (!expectedSet.includes(text)) {
      add('locale copy', page.url, `footer renders the ${noun} "${text}", which is not a ${page.rec.locale} label — wrong locale, or copy that drifted out of the dictionary`);
    }
  }
  for (const text of expectedSet) {
    if (!rendered[field].includes(text)) {
      add('locale copy', page.url, `footer is missing the ${page.rec.locale} ${missingNoun} "${text}"`);
    }
  }
}

function checkFooterLocaleCopy(pages, add, isLocalePage) {
  const FOOTER_EXPECTED = footerExpected();
  for (const page of pages.filter((p) => p.rec && isLocalePage(p.rec))) {
    const expected = FOOTER_EXPECTED[page.rec.locale];
    const nav = page.footer.match(new RegExp(`<nav[^>]*aria-label="${escapeRe(expected.aria)}"[^>]*>([\\s\\S]*?)</nav>`));
    if (!nav) {
      add('locale copy', page.url, `has no footer sitemap nav whose accessible name is "${expected.aria}" (the ${page.rec.locale} dictionary's footer.sitemap)`);
      continue;
    }
    const rendered = {
      // Headings are the nav's spans (links are anchors); match the element,
      // not its utility classes — a restyle (e.g. adding text-sm) must not
      // blind this check into reporting every heading missing.
      headings: [...nav[1].matchAll(/<span\b[^>]*>([\s\S]*?)<\/span>/g)].map((m) => textOf(m[1])),
      labels: [...nav[1].matchAll(/<a[^>]*>([\s\S]*?)<\/a>/g)].map((m) => textOf(m[1])),
    };
    for (const field of ['headings', 'labels']) {
      checkFooterField(page, field, rendered, expected, add);
    }
  }
}

// 9. Docs articles ⇄ the commercial pages: the reader's next step.
//    Both hrefs must be the page's OWN locale (`/en/docs/x/` → `/en/download/`)
//    and both labels must be that locale's dictionary strings, so a layout that
//    renders one language for every locale — the defect the footer had — is a
//    finding here too.
const DOCS_NEXT_STEP = [
  ['download', 'docs.nextStep.download'],
  ['pricing', 'docs.nextStep.pricing'],
];

function checkDocsNextStep(pages, add) {
  for (const page of pages.filter((p) => p.rec?.kind === 'docs article')) {
    const locale = page.rec.locale;
    const links = [...page.articleHtml.matchAll(/<a\b[^>]*href="([^"]*)"[^>]*>([\s\S]*?)<\/a>/g)].map((m) => ({
      href: m[1],
      text: textOf(m[2]),
    }));
    for (const [slug, key] of DOCS_NEXT_STEP) {
      const href = `${SITE}/${locale}/${slug}/`;
      // `getRelativeLocaleUrl` emits a root-relative path (`/id/download/`) while
      // the canonical/alternate arms compare absolute URLs, so both forms are
      // accepted here — the locale is what this check is about, not the spelling.
      const link = links.find(
        (candidate) => candidate.href === href || candidate.href === `/${locale}/${slug}/`,
      );
      if (!link) {
        add(
          'docs next step',
          page.url,
          `has no link to ${href} in its body — a reader who finishes this article has no route into the product`,
        );
        continue;
      }
      const label = resolveKey(DICTS[locale], key);
      if (link.text !== label) {
        add(
          'docs next step',
          page.url,
          `links to ${href} as ${JSON.stringify(link.text)}, but the ${locale} label is ${JSON.stringify(label)}`,
        );
      }
    }
  }
}

// 9b. Guides: what a guide owes over and above being a valid page.
//
//     (a) A UNIQUE `target`. Two pages declaring the same query in the same
//         language are two pages competing with each other, and that is the one
//         content defect no amount of copy can fix — Google picks one, usually
//         neither of the ones you wanted. Checked per locale: an Indonesian
//         query and its English translation are not the same query.
//     (b) A BODY LINK to the commercial page it declares as its parent. This is
//         the rule that makes the whole layer earn its keep. The docs layer has
//         the same rule pointing at /download/ and /pricing/; a guide points at
//         the page its own subject supports, and it is authored in the markdown
//         so the sentence around the link is the argument for clicking it.
//
//     Both are judged against the source, not only the render, so a guide whose
//     front matter lies is named even while it still renders correctly.
function checkGuideTargets(guidesCorpus, add) {
  const guideTargets = new Map();
  for (const [url, entry] of guidesCorpus) {
    if (!entry.locale) continue;
    if (!entry.target) {
      add(
        'guide contract',
        entry.source,
        'declares no `target` — a guide with no query it exists to answer cannot be told apart from the pages it will end up competing with',
      );
      continue;
    }
    const key = `${entry.locale}|${entry.target.toLowerCase()}`;
    if (guideTargets.has(key)) {
      add(
        'guide contract',
        entry.source,
        `declares the target query "${entry.target}", the same as ${guideTargets.get(key)} — two ${entry.locale} pages competing for one query`,
      );
    } else {
      guideTargets.set(key, entry.source);
    }
  }
}

function checkGuideParents(pages, add, guidesCorpus, builtPaths) {
  for (const page of pages.filter((p) => p.rec?.kind === 'guide')) {
    const entry = guidesCorpus.get(page.rec.path);
    if (!entry) continue;
    const locale = page.rec.locale;
    const hrefs = [...page.articleHtml.matchAll(/<a\b[^>]*href="([^"]*)"/g)].map((m) => m[1]);
    if (!entry.commercialParent) {
      add('guide contract', page.url, 'declares no `commercialParent` — a guide that supports no commercial page is content with no route into the product');
      continue;
    }
    const parentPath = `/${locale}/${entry.commercialParent.replace(/^\/+|\/+$/g, '')}/`;
    if (!builtPaths.has(parentPath)) {
      add('guide contract', page.url, `declares commercialParent "${entry.commercialParent}", which is not a built page (${parentPath})`);
    }
    if (!hrefs.some((href) => href === parentPath || href === `${SITE}${parentPath}`)) {
      add(
        'guide contract',
        page.url,
        `declares commercialParent "${entry.commercialParent}" but its body never links to ${parentPath} — the traffic this guide earns has nowhere to go`,
      );
    }
  }
}

export function runCopyChecks({ pages, add, isLocalePage, guidesCorpus, builtPaths }) {
  checkFooterLocaleCopy(pages, add, isLocalePage);
  checkDocsNextStep(pages, add);
  checkGuideTargets(guidesCorpus, add);
  checkGuideParents(pages, add, guidesCorpus, builtPaths);
}
