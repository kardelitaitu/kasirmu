/**
 * Which guides are "related" to a guide — ranked, not collection order.
 *
 * The slug page used to take the first four other guides in collection
 * order, so most articles carried the identical related list regardless
 * of topic: a QRIS guide recommended the offline guides because they
 * sort first, not because a reader of one wants the other.
 *
 * The guides schema (src/content.config.ts) has no category or tags.
 * What it has is `commercialParent` — the page a guide supports — which
 * is the closest thing to a topic grouping the frontmatter carries, so
 * a shared parent outranks everything else. Below that, keyword overlap
 * over title (weighted most), the `target` query, and description,
 * discounted by how many guides use the word: "qris" appearing in two
 * guides is a topic, "kasir" appearing in all of them is the site.
 *
 * Ties — including the zero-score tail, which still fills the list
 * rather than leaving it short — break by the guide's own `order`
 * (the hub's reading order), then by id, so the result is deterministic
 * for a given corpus and does not depend on collection iteration order.
 *
 * Consumed by: src/pages/[locale]/[guideSegment]/[...slug].astro.
 * Pinned by: src/__tests__/related-guides.test.ts.
 */

/** The frontmatter fields ranking reads; a collection entry's data plus its id. */
export interface RelatedGuideInput {
  id: string;
  title: string;
  description: string;
  target?: string;
  commercialParent?: string;
  order?: number;
}

/** A shared parent must beat any keyword score, however many words match. */
const PARENT_BONUS = 100;

/**
 * Words that carry no topic in either locale: function words, plus the
 * site's own vocabulary (`kasir`, `pos`, `toko`, `shop`) which appears
 * in nearly every guide and would otherwise rank by noise. The
 * document-frequency discount below handles the rest.
 */
const STOPWORDS = new Set([
  'the', 'and', 'for', 'with', 'your', 'you', 'how', 'what', 'when', 'why',
  'are', 'can', 'from', 'that', 'this', 'into', 'without', 'app', 'apps',
  'pos', 'kasir', 'toko', 'shop', 'shops', 'store', 'stores', 'small',
  'dan', 'yang', 'untuk', 'dengan', 'dari', 'ini', 'itu', 'anda', 'cara',
  'tanpa', 'pada', 'atau', 'juga', 'akan', 'lebih', 'usaha', 'bisnis',
]);

/** Lowercase word tokens, stopwords and fragments removed. */
function tokens(text: string): Set<string> {
  return new Set(
    text
      .toLowerCase()
      .split(/[^\p{L}\p{N}]+/u)
      .filter((word) => word.length >= 3 && !STOPWORDS.has(word)),
  );
}

/** Token weights for one guide: title words count most, description least. */
function weightedTokens(guide: RelatedGuideInput): Map<string, number> {
  const weights = new Map<string, number>();
  const add = (text: string | undefined, weight: number) => {
    if (!text) return;
    for (const word of tokens(text)) {
      weights.set(word, Math.max(weights.get(word) ?? 0, weight));
    }
  };
  add(guide.title, 3);
  add(guide.target, 2);
  add(guide.description, 1);
  return weights;
}

/**
 * The `limit` guides most related to `current`, best first. `current`
 * itself is excluded even when present in `candidates` (the slug page
 * passes the whole locale corpus). Zero-score guides fill any remaining
 * places in `order`/id order — a short list would read as "nothing else
 * exists", which is never true of a hub with a dozen articles.
 */
export function relatedGuides<T extends RelatedGuideInput>(
  current: T,
  candidates: readonly T[],
  limit = 4,
): T[] {
  const others = candidates.filter((guide) => guide.id !== current.id);
  const currentTokens = weightedTokens(current);
  const candidateTokens = others.map(weightedTokens);

  // Document frequency across the corpus being ranked, current included:
  // a word every guide uses is discounted to near-nothing.
  const frequency = new Map<string, number>();
  for (const weights of [currentTokens, ...candidateTokens]) {
    for (const word of weights.keys()) {
      frequency.set(word, (frequency.get(word) ?? 0) + 1);
    }
  }

  const score = (guide: T, weights: Map<string, number>): number => {
    let total =
      current.commercialParent && guide.commercialParent === current.commercialParent
        ? PARENT_BONUS
        : 0;
    for (const [word, weight] of weights) {
      const mine = currentTokens.get(word);
      if (mine !== undefined) {
        total += Math.min(mine, weight) / (frequency.get(word) ?? 1);
      }
    }
    return total;
  };

  return others
    .map((guide, index) => ({ guide, score: score(guide, candidateTokens[index]) }))
    .sort(
      (a, b) =>
        b.score - a.score ||
        (a.guide.order ?? 0) - (b.guide.order ?? 0) ||
        a.guide.id.localeCompare(b.guide.id),
    )
    .slice(0, Math.max(0, limit))
    .map(({ guide }) => guide);
}
