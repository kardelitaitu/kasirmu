/**
 * Strip a redundant "Table" prefix from a stored table name.
 *
 * WHY THIS EXISTS
 *   The table names this product stores LITERALLY CONTAIN THE WORD. A fresh
 *   restaurant terminal is seeded with rows named 'Table 1', 'Table 2',
 *   'Table 12' (read from the tablet's store db, 2026-10-09), and
 *   `TableManagementScreen` hands `selected.name` straight to the cart
 *   (the `onSelectTable(selected.name)` call — anchored by name; the :411 this once
 *   cited is a blank line now) — so `tableNumber` arrives already reading
 *   "Table 12".
 *
 *   Both places that render it ALSO add the word:
 *
 *     PaymentModal.tsx  <Localized id="payment-table-number" vars={{ number: tableNumber }}>
 *                       with `payment-table-number = Table { $number }` (sales.ftl:45)
 *     CartPanel.tsx:761 `Table ${bareTableNumber(tableNumber!)}`
 *
 *   which composed "Table Table 12" on a real restaurant order.
 *
 * THE RULE
 *   Remove a leading whole word "table" (case-insensitive, with any following
 *   separator) and return the remainder. 'Table 12' -> '12'; 'A5' -> 'A5'.
 *   A trailing `\b` guards an identifier like "Tabletop 3" from being mangled.
 *
 *   This runs BEFORE localisation: the visible prefix comes from the Fluent value
 *   ('Table ' in en, 'Meja ' in id), so only the English word is stripped here.
 *
 * SCOPE
 *   Display only. The raw `tableNumber` keeps its stored form for the payload,
 *   the receipt and the sale record — this never rewrites what is persisted.
 */
export function bareTableNumber(tableNumber: string): string {
  const trimmed = tableNumber.trim();
  if (trimmed.length === 0) return '';
  const stripped = trimmed.replace(/^(?:table|meja)\b[\s:-]*/i, '').trim();
  // Fall back to the input when stripping would leave nothing (a table literally
  // named "Table" or "Meja"), so the badge never renders an empty label.
  return stripped.length > 0 ? stripped : trimmed;
}

/**
 * Compose the persisted label for a held cart / open bill tab.
 *
 * WHY THIS EXISTS
 *   Two sites built this string by hand, identically:
 *     PaymentModal.tsx:1113   (the hold on the payment path)
 *     hooks/usePosHeldCarts.ts:166 (the hold on the Save Tab path)
 *   Both interpolated the RAW table value as
 *     "Table " + trimmedTable, plus " (" + name + ")" when a customer was set.
 *   The stored table names ALREADY read "Table 12" (see bareTableNumber above),
 *   so the label persisted as "Table Table 12" — and unlike the badge, this one is
 *   SAVED: it is the name the operator sees in the open-bill list, so the defect
 *   outlives the screen.
 *
 *   Extracted here rather than fixed twice, because the duplication is the reason
 *   the first fix (commit c40ec0228, which covered the badge and the cart banner)
 *   missed it: I fixed the two render sites I could see and did not check whether
 *   the same phrase was composed anywhere else.
 *
 * @param tableNumber the stored table name (may already contain the word)
 * @param customerName optional customer attached to the tab
 * @returns the label to persist, or null when neither is present
 */
export function heldCartLabel(
  tableNumber: string | null | undefined,
  customerName: string | null | undefined,
): string | null {
  const table = tableNumber ? bareTableNumber(tableNumber) : '';
  const name = (customerName ?? '').trim();
  if (table && name) return 'Table ' + table + ' (' + name + ')';
  if (table) return 'Table ' + table;
  if (name) return name;
  return null;
}

/**
 * Match an open bill / held cart to a table name.
 * Handles variations like 'Table 2 (Bapak Budi)', 'Table 2', 'Meja 2', or bare '2'.
 * Avoids false substring collisions (e.g. Table 20 matching Table 2).
 *
 * The table must come FIRST. Every producer writes it there -- heldCartLabel
 * ('Table 2 (Budi)'), the reservation label ('Table 1 · Res: ... (20:00)'),
 * a table-tagged customer_name ('Table 2') -- so a bare number later in the
 * string is a reservation time, a party note or part of a customer name, not
 * a table. Matching anywhere let table 20 claim table 1's 20:00 reservation.
 */
export function matchesTableBill(
  bill: { label?: string; customer_name?: string | null } | null | undefined,
  tableName: string | null | undefined,
): boolean {
  if (!bill || !tableName) return false;
  const bare = bareTableNumber(tableName);
  if (!bare) return false;
  const escapedBare = bare.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const trimmedTable = tableName.trim();
  const escapedTable = trimmedTable.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  // The boundary refuses a hyphen too, not just a word character: an
  // unspaced hyphen belongs to the identifier (A-1, 2-1), so the shorter
  // name (A, 2) must not claim that table's bill. A spaced dash
  // ("Table 2 - Budi") still passes, because the space comes first.
  // The same holds for a bare digit-bearing token after a space: custom
  // names are multi-word (VIP 1, Booth B1), and every producer separates
  // a customer/reservation suffix with a parenthesis, a spaced dash, a
  // middle dot, or a bracket tag ("[+T5]") -- never a bare digit-bearing
  // token. So "Table VIP 1 (Ana)" is VIP 1's bill, not VIP's; the second
  // lookahead refuses that longer identifier while letting every
  // producer separator through.
  const pattern = new RegExp(
    `^\\s*(?:(?:table|meja)[\\s:-]+)?(?:${escapedTable}|${escapedBare})(?![\\w-])(?!\\s+[^\\s[\u00b7(\u2013-]*\\d)`,
    'i',
  );

  const bareLower = bare.toLowerCase();
  const tableLower = trimmedTable.toLowerCase();

  if (bill.label) {
    const lblLower = bill.label.toLowerCase();
    if (pattern.test(bill.label) || lblLower === tableLower || lblLower === bareLower) {
      return true;
    }
  }
  if (bill.customer_name) {
    const custLower = bill.customer_name.toLowerCase();
    if (pattern.test(bill.customer_name) || custLower === tableLower || custLower === bareLower) {
      return true;
    }
  }
  return false;
}

/**
 * Extract an attached customer name from a stored open bill customer_name string.
 *
 * Stored customer names on held tabs can be:
 *   "Table 2 (Budi)" -> "Budi"
 *   "Meja 2 (Budi)"  -> "Budi"
 *   "Table 2 - Budi" -> "Budi"
 *   "Table VIP 1 (Budi)" -> "Budi" (custom table names are multi-word)
 *   "Table 2"        -> null (table identifier only, no customer)
 *   "Table VIP 1"    -> null (ditto -- the identifier's last fragment
 *                      is not a customer named "1")
 *   "Meja 2"         -> null
 *   "Budi"           -> "Budi"
 */
export function extractCustomerNameFromTableBill(raw?: string | null): string | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;

  const prefix = /^(?:table|meja)\b/i.exec(trimmed);
  if (!prefix) return trimmed;
  const rest = trimmed.slice(prefix[0].length).trim();
  if (!rest) return null;

  // An extracted name that itself reads as a table tag ("Table 5
  // (Table 7)") is a table name in the customer slot, not a customer.
  const accept = (name: string): string | null =>
    name.length > 0 && !/^(?:table|meja)\b/i.test(name) ? name : null;

  // Parenthesised customer at the end: "VIP 1 (Budi)", "A-1 (Siti Aminah)".
  // The identifier before the parenthesis may be any shape, so anchor on
  // the parenthesis itself rather than on a single identifier token.
  const paren = /\((.*)\)\s*$/.exec(rest);
  if (paren) {
    return accept((paren[1] ?? '').trim());
  }

  // Spaced-dash separator: "2 - Budi", "A-1 - Budi". An unspaced hyphen
  // belongs to the identifier. A digit-bearing tail ("VIP - 1") is still
  // identifier, not a customer.
  const dash = /^.+?\s+[-\u2013]\s+(.+)$/.exec(rest);
  if (dash) {
    const name = (dash[1] ?? '').trim();
    if (!name || /^\S*\d\S*$/.test(name)) return null;
    return accept(name);
  }

  // Bare remainder: either a table-only tag or "identifier name...".
  // Identifiers end in a digit-bearing token ("2", "VIP 1", "Booth B1",
  // "A-1"); anything after the last such token is the customer, and
  // nothing after it means no customer was attached.
  const tokens = rest.split(/\s+/);
  if (tokens.length === 1) return null;
  let lastDigitIdx = -1;
  tokens.forEach((token, i) => {
    if (/\d/.test(token)) lastDigitIdx = i;
  });
  if (lastDigitIdx >= 0) {
    return accept(tokens.slice(lastDigitIdx + 1).join(' ').trim());
  }
  // No digit anywhere ("VIP North"): keep the long-standing reading of
  // first token as identifier, remainder as the customer.
  return accept(tokens.slice(1).join(' ').trim());
}
