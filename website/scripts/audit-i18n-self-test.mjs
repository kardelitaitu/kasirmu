// Self-test for audit-i18n.mjs claim/parity guards: each check must catch a
// seeded violation and pass clean input, so a green audit means the checks
// ran, not that they silently stopped matching. Mirrors the rows/want
// convention of check-budgets/check-file-sizes self-tests.
// Run: node scripts/audit-i18n-self-test.mjs
let audit;
try {
  audit = await import('./audit-i18n.mjs');
} catch (err) {
  console.log(`  FAIL audit-i18n.mjs imports cleanly — ${err.message}`);
  console.log('\naudit-i18n self-test: 0/1 passed');
  process.exit(1);
}

const rows = [];
const want = (name, got, expected) =>
  rows.push({ name, ok: JSON.stringify(got) === JSON.stringify(expected), detail: JSON.stringify(got) });
const mentions = (problems, needle) =>
  Array.isArray(problems) && problems.some((p) => String(p).includes(needle));
const fn = (name) => {
  if (typeof audit[name] !== 'function') {
    rows.push({ name: `exports ${name}()`, ok: false, detail: typeof audit[name] });
    return () => ['missing export'];
  }
  return audit[name];
};

const arrayLengthProblems = fn('arrayLengthProblems');
const numericParityProblems = fn('numericParityProblems');
const claimProblems = fn('claimProblems');
const extractReferencedKeys = fn('extractReferencedKeys');
const dictChains = fn('dictChains');
const typeShapeProblems = fn('typeShapeProblems');

// --- Array-length parity -------------------------------------------------
want('equal arrays pass', arrayLengthProblems({ a: [1, 2] }, { a: ['x', 'y'] }, []), []);
want(
  'divergent array length is named',
  mentions(arrayLengthProblems({ support: { faq: [1, 2] } }, { support: { faq: [1, 2, 3] } }, []), 'support.faq'),
  true,
);
const faqAllow = [{ key: 'support.faq', en: 9, id: 10, reason: 'test' }];
want(
  'allowlisted divergence passes at recorded lengths',
  arrayLengthProblems(
    { support: { faq: Array(9) } },
    { support: { faq: Array(10) } },
    faqAllow,
  ),
  [],
);
want(
  'allowlisted key drifting past recorded lengths fails',
  mentions(arrayLengthProblems(
    { support: { faq: Array(9) } },
    { support: { faq: Array(11) } },
    faqAllow,
  ), 'support.faq'),
  true,
);
want(
  'nested arrays are checked',
  mentions(arrayLengthProblems({ a: [{ b: [1] }] }, { a: [{ b: [1, 2] }] }, []), 'a[0].b'),
  true,
);

// --- Type-shape parity -------------------------------------------------------
want('same shapes pass', typeShapeProblems({ a: 'x', b: [1, { c: true }] }, { a: 'y', b: [2, { c: false }] }), []);
want('string vs number leaf named', mentions(typeShapeProblems({ a: '1' }, { a: 1 }), 'a en=string id=number'), true);
want('string vs boolean/null named', mentions(typeShapeProblems({ a: 'x', b: 'y' }, { a: true, b: null }), 'TYPE SHAPE'), true);
want('array element object vs string named', mentions(typeShapeProblems({ a: [{ q: 'x' }] }, { a: ['x'] }), 'a[0] en=object id=string'), true);
want('object vs array named', mentions(typeShapeProblems({ a: { b: 'x' } }, { a: ['x'] }), 'a en=object id=array'), true);

want('array-object key drift named both ways', mentions(typeShapeProblems({ a: [{ q: 'x', r: 'y' }] }, { a: [{ q: 'x', s: 'y' }] }), 'a[0].r en-only'), true);
want('array-object extra id key named', mentions(typeShapeProblems({ a: [{ q: 'x' }] }, { a: [{ q: 'x', s: 'y' }] }), 'a[0].s id-only'), true);
want('nested object key drift named', mentions(typeShapeProblems({ a: { b: 'x' } }, { a: { c: 'x' } }), 'a.b en-only'), true);

// --- Numeric-token parity --------------------------------------------------
want('identical numbers pass', numericParityProblems({ a: '14 days' }, { a: '14 hari' }, []), []);
want(
  'divergent numbers are named',
  mentions(numericParityProblems({ a: '14 days' }, { a: '30 hari' }, []), 'a:'),
  true,
);
want(
  'thousands separators normalise across locales',
  numericParityProblems({ a: 'Rp3.990.000' }, { a: '3,990,000' }, []),
  [],
);
want(
  'decimal comma and point normalise',
  numericParityProblems({ a: '$4.99' }, { a: '4,99 dolar' }, []),
  [],
);
want(
  'version strings still compare exactly',
  mentions(numericParityProblems({ a: 'Version 0.0.43' }, { a: 'Versi 0.0.44' }, []), '0.0.43'),
  true,
);
want(
  'numbers inside arrays compare per index',
  mentions(numericParityProblems({ a: [{ t: '2 stores' }] }, { a: [{ t: '3 toko' }] }, []), 'a[0].t'),
  true,
);
const ordinalAllow = [
  { key: 'vertical.warehouse.features[2].title', en: ['3', '3'], id: ['3'], reason: 'test' },
];
want(
  'allowlisted ordinal divergence passes at recorded tokens',
  numericParityProblems(
    { vertical: { warehouse: { features: [{}, {}, { title: '3rd-Party Warehousing (3PL)' }] } } },
    { vertical: { warehouse: { features: [{}, {}, { title: 'Gudang Pihak Ketiga (3PL)' }] } } },
    ordinalAllow,
  ),
  [],
);
want(
  'allowlisted key with changed tokens fails',
  mentions(numericParityProblems(
    { vertical: { warehouse: { features: [{}, {}, { title: '4th-Party Warehousing (4PL)' }] } } },
    { vertical: { warehouse: { features: [{}, {}, { title: 'Gudang Pihak Ketiga (3PL)' }] } } },
    ordinalAllow,
  ), 'vertical.warehouse.features[2].title'),
  true,
);

// --- Banned absolute-claim scan beyond the dictionaries --------------------
const file = (path, text) => ({ path, text });
want('clean copy passes', claimProblems([file('guides/en/x.md', 'Sync runs when online.')], []), []);
want(
  '"never lost" in a guide fails',
  mentions(claimProblems([file('guides/en/x.md', 'Your data is never lost.')], []), 'never lost'),
  true,
);
want(
  '"cloud backup" as a product claim fails',
  mentions(claimProblems([file('docs/en/x.md', 'Cloud backup protects every sale.')], []), 'cloud backup'),
  true,
);
want(
  'free-plan cloud-sync phrasing fails (en)',
  mentions(claimProblems([file('pages/x.astro', 'The free plan syncs to the cloud.')], []), 'free'),
  true,
);
want(
  'free-plan cloud-sync phrasing fails (id)',
  mentions(claimProblems([file('guides/id/x.md', 'Paket gratis tersinkron ke cloud.')], []), 'gratis'),
  true,
);
want(
  'paid-plan sync copy passes',
  claimProblems(
    [file('docs/en/x.md', 'Cloud sync is available from Plus up. It syncs to the cloud when online.')],
    [],
  ),
  [],
);
want(
  'phrases inside HTML comments (audit stamps) are not rendered copy',
  claimProblems([file('docs/en/x.md', '<!-- stamp: removed "never lost" claim --> Body.')], []),
  [],
);
const claimAllow = [
  { path: 'guides/id/x.md', phrase: 'sinkronisasi instan', count: 1, reason: 'test' },
];
want(
  'allowlisted phrase passes at recorded count',
  claimProblems([file('guides/id/x.md', 'Keuntungannya adalah sinkronisasi instan.')], claimAllow),
  [],
);
want(
  'allowlisted phrase past recorded count fails',
  mentions(claimProblems(
    [file('guides/id/x.md', 'sinkronisasi instan, sinkronisasi instan lagi.')],
    claimAllow,
  ), 'sinkronisasi instan'),
  true,
);

// --- Referenced-key extraction ------------------------------------------------
want('t(locale) key extracted', [...extractReferencedKeys("t(locale, 'a.b')").referenced], ['a.b']);
want('t(labels) island key extracted', [...extractReferencedKeys("t(labels, 'account.devices')").referenced], ['account.devices']);
want('ternary keys extracted', [...extractReferencedKeys("t(locale, c ? 'a.b' : 'c.d')").referenced].sort(), ['a.b', 'c.d']);
want('template prefix extracted', [...extractReferencedKeys('t(locale, `docs.categories.${x}`)').tplPrefixes], ['docs.categories']);
want('dict chain kept whole', dictChains('dict(locale).features.items'), [['features', 'items']]);

for (const r of rows) console.log(`  ${r.ok ? 'ok  ' : 'FAIL'} ${r.name}${r.ok ? '' : ` — ${r.detail}`}`);
const failed = rows.filter((r) => !r.ok).length;
console.log(`\naudit-i18n self-test: ${rows.length - failed}/${rows.length} passed`);
process.exitCode = failed === 0 ? 0 : 1;
