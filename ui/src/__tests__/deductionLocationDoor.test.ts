// ── The deduction-location door is scoped-only ───────────────────────
//
// The ambient `get_cart_deduction_location` command (tablet-only, no
// session) is retired; both shells register only the `_scoped` twin.
// This source-level guard keeps it retired: a future call site that
// reintroduces the ambient name would compile against nothing (the
// wrapper is deleted) or, worse, against a re-added unauthenticated
// door. The behavioural half lives beside the hook
// (`usePosCartActions.deductionDoor.test.tsx`) and in
// `PosScreenDeductionLocation.test.tsx`.

import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

/** Production files that read deduction-location metadata. */
const LOOKUP_SITES = [
  'src/api/sales.ts',
  'src/features/sales/PosScreen.tsx',
  'src/features/sales/hooks/usePosCartActions.ts',
];

describe('deduction-location door — scoped only, ambient retired', () => {
  for (const rel of LOOKUP_SITES) {
    it(`${rel} never names the ambient command`, () => {
      const source = readFileSync(resolve(process.cwd(), rel), 'utf8');
      // The scoped name contains the ambient stem, so match the ambient
      // spelling only where it is not followed by the scoped suffix.
      expect(source).not.toMatch(/getCartDeductionLocation(?!Scoped)/);
      expect(source).not.toMatch(/'get_cart_deduction_location'/);
    });
  }

  it('both call sites use the scoped wrapper', () => {
    for (const rel of LOOKUP_SITES.slice(1)) {
      const source = readFileSync(resolve(process.cwd(), rel), 'utf8');
      expect(source).toMatch(/getCartDeductionLocationScoped\(/);
    }
  });
});
