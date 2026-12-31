// ── Dev-mock general-ledger round-trips ──────────────────────────
//
// The eight `*_ledger_*_scoped` commands had no dev-mock handler (scoped-
// only, so the alias rule cannot reach them) and the IPC-parity gate failed
// on exactly that: invoke() returned null in browser preview and
// GeneralLedgerScreen silently rendered its failure path.
//
// These pin the mock's contract against the real implementation
// (crates/kasirmu-bridge/src/ledger.rs over the core ledger modules):
//   - a fresh store has an empty chart and no mappings;
//   - seeding creates the 16-account standard chart once, then 0;
//   - mappings upsert by (purpose, method), persist, toggle, and refuse
//     the shapes the bridge refuses;
//   - statements are zero (no journals post in the mock) but still
//     validate their dates like the bridge.
//
// State is module-level, so the cases run in order against one session,
// like a browser preview would.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { invoke } from '@/dev-mock/tauri-api';
import type {
  LedgerAccount,
  LedgerBalanceSheet,
  LedgerIncomeStatement,
  LedgerMapping,
} from '@/api/ledger';

beforeEach(() => {
  vi.spyOn(console, 'log').mockImplementation(() => {});
  vi.spyOn(console, 'warn').mockImplementation(() => {});
});

describe('dev-mock ledger surface', () => {
  it('starts with an empty chart and no mappings', async () => {
    await expect(
      invoke('list_ledger_accounts_scoped', { sessionToken: 't' }),
    ).resolves.toEqual([]);
    await expect(
      invoke('list_ledger_mappings_scoped', { sessionToken: 't' }),
    ).resolves.toEqual([]);
  });

  it('seeds the 16-account standard chart exactly once', async () => {
    await expect(
      invoke('seed_ledger_chart_scoped', { sessionToken: 't' }),
    ).resolves.toBe(16);
    await expect(
      invoke('seed_ledger_chart_scoped', { sessionToken: 't' }),
    ).resolves.toBe(0);

    const accounts = (await invoke('list_ledger_accounts_scoped', {
      sessionToken: 't',
    })) as LedgerAccount[];
    expect(accounts).toHaveLength(16);
    expect(accounts[0]).toEqual({
      id: 'coa:default:IDR:1000',
      code: '1000',
      name: 'Cash on Hand',
      accountType: 'asset',
      currency: 'IDR',
      parentId: null,
      active: true,
    });
    expect(accounts.map((a) => a.code)).toEqual(
      [...accounts.map((a) => a.code)].sort(),
    );
  });

  it('upserts, lists, and toggles a mapping like the real store', async () => {
    const saved = (await invoke('upsert_ledger_mapping_scoped', {
      args: { purpose: 'revenue', method: null, accountId: 'coa:default:IDR:4000' },
      sessionToken: 't',
    })) as LedgerMapping;
    expect(saved).toEqual({
      id: 'map:default:IDR:revenue:',
      currency: 'IDR',
      purpose: 'revenue',
      method: '',
      accountId: 'coa:default:IDR:4000',
      active: true,
    });

    await expect(
      invoke('set_ledger_mapping_active_scoped', {
        args: { purpose: 'revenue', method: null, active: false },
        sessionToken: 't',
      }),
    ).resolves.toBe(true);
    const mappings = (await invoke('list_ledger_mappings_scoped', {
      sessionToken: 't',
    })) as LedgerMapping[];
    expect(mappings).toHaveLength(1);
    expect(mappings[0]?.active).toBe(false);

    // Re-saving reactivates, like the bridge's always-active upsert.
    const resaved = (await invoke('upsert_ledger_mapping_scoped', {
      args: { purpose: 'tender', method: 'qris', accountId: 'coa:default:IDR:1020' },
      sessionToken: 't',
    })) as LedgerMapping;
    expect(resaved.id).toBe('map:default:IDR:tender:qris');
    await expect(
      invoke('set_ledger_mapping_active_scoped', {
        args: { purpose: 'returns', method: null, active: true },
        sessionToken: 't',
      }),
    ).resolves.toBe(false);
  });

  it('refuses the mapping shapes the bridge refuses', async () => {
    await expect(
      invoke('upsert_ledger_mapping_scoped', {
        args: { purpose: 'tender', method: null, accountId: 'coa:default:IDR:1020' },
        sessionToken: 't',
      }),
    ).rejects.toThrow('a tender mapping requires a payment method');
    await expect(
      invoke('upsert_ledger_mapping_scoped', {
        args: { purpose: 'revenue', method: 'cash', accountId: 'coa:default:IDR:4000' },
        sessionToken: 't',
      }),
    ).rejects.toThrow('this purpose does not take a tender method');
    await expect(
      invoke('upsert_ledger_mapping_scoped', {
        args: { purpose: 'revenue', method: null, accountId: 'coa:default:IDR:9999' },
        sessionToken: 't',
      }),
    ).rejects.toThrow(/does not exist or is inactive/);
  });

  it('answers zero statements but validates dates like the bridge', async () => {
    await expect(
      invoke('get_ledger_trial_balance_scoped', { sessionToken: 't' }),
    ).resolves.toEqual([]);

    const income = (await invoke('get_ledger_income_statement_scoped', {
      startDate: '2026-12-01',
      endDate: '2026-12-31',
      sessionToken: 't',
    })) as LedgerIncomeStatement;
    expect(income).toEqual({
      rows: [],
      totalRevenueMinor: 0,
      totalCostOfGoodsSoldMinor: 0,
      totalExpenseMinor: 0,
      netIncomeMinor: 0,
      currency: 'IDR',
    });

    const sheet = (await invoke('get_ledger_balance_sheet_scoped', {
      asOfDate: '2026-12-31',
      sessionToken: 't',
    })) as LedgerBalanceSheet;
    expect(sheet.totalAssetsMinor).toBe(0);
    expect(sheet.currency).toBe('IDR');

    await expect(
      invoke('get_ledger_income_statement_scoped', {
        startDate: '2026-12-31',
        endDate: '2026-12-01',
        sessionToken: 't',
      }),
    ).rejects.toThrow('the income statement period must end on or after its start');
    await expect(
      invoke('get_ledger_balance_sheet_scoped', {
        asOfDate: '31/12/2026',
        sessionToken: 't',
      }),
    ).rejects.toThrow(/expected YYYY-MM-DD/);
  });
});
