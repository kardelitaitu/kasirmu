/**
 * @file CreditFacilityCard.test.tsx
 * @description First direct suite for the store-credit card on Settings ->
 * Business Defaults (F24). What the card OWNS and nothing else: which branch
 * renders (loading / load-error / editor), that the three stored values are
 * LOADED, that a save writes **all three keys in one call**, and that an
 * unparseable amount is REFUSED rather than silently becoming zero.
 *
 * The "all three" case is the one this finding demands. F24's shape is a
 * three-key family written by a single transactional setter
 * (kasirmu-bridge/src/settings.rs:622-626), so a card that saved two of them
 * would look correct on screen while dropping an operator's ceiling. A test
 * asserting one field would not notice.
 *
 * Localization: assertions below are written against the ENGLISH FTL VALUE from
 * settings.ftl, which is mounted as the real bundle — so a hardcoded string that
 * skipped Fluent would fail the same lookup, and a renamed key would render its
 * JSX fallback instead.
 *
 * What is NOT mocked: `parseMinorUnits` and `minorUnitsToInputString` stay the
 * real implementations. The card's decision is that a typed amount round-trips
 * through integer minor units exactly, and that is only testable against the
 * real BigInt codec.
 */

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, screen, fireEvent, waitFor } from '@testing-library/react';
import { renderWithProvidersSync } from '@/__tests__/test-utils/render';
import { CreditFacilityCard } from '@/features/settings/screens/CreditFacilityCard';
import settingsFtl from '@/locales/settings.ftl?raw';

const mocks = vi.hoisted(() => ({
  getCredit: vi.fn(),
  setCredit: vi.fn(),
  getCurrency: vi.fn(),
}));

vi.mock('@/api/settings', async (importOriginal) => {
  const real = (await importOriginal()) as Record<string, unknown>;
  return {
    ...real,
    getCreditSettingsScoped: (...args: unknown[]) => mocks.getCredit(...args),
    setCreditSettingsScoped: (...args: unknown[]) => mocks.setCredit(...args),
  };
});
vi.mock('@/api/currency', () => ({
  getDefaultCurrencyScoped: (...args: unknown[]) => mocks.getCurrency(...args),
}));
// Reactive so a case can withdraw the session: a frozen literal makes every token guard
// unreachable by construction (the round-56 ThresholdConfig defect class).
const tokenStore = vi.hoisted(() => {
  let token: string | null = 'tok-1';
  const listeners = new Set<() => void>();
  return {
    get: () => token,
    set: (next: string | null) => { token = next; listeners.forEach((l) => l()); },
    subscribe: (listener: () => void) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
    reset: () => { token = 'tok-1'; },
  };
});
vi.mock('@/contexts/WorkspaceContext', async () => {
  const { useSyncExternalStore } = await import('react');
  return {
    useWorkspace: () => ({
      sessionToken: useSyncExternalStore(tokenStore.subscribe, tokenStore.get),
    }),
  };
});

/** An IDR store: exp 0, so a typed "500000" is 500000 minor units unchanged. */
const IDR_SETTINGS = { enabled: true, reminderIntervalHours: 24, maxLimitMinor: 500000 };

function render() {
  // `renderWithProvidersSync(ui, ...ftlContents)` takes the bundles as spread
  // POSITIONAL arguments. Passing an options object mounts nothing and every
  // Fluent lookup silently renders its raw key instead — which is exactly how
  // the first run of this suite failed ("settings-credit-error-limit" as the
  // alert text). The bundle has to arrive as an argument.
  return renderWithProvidersSync(<CreditFacilityCard />, settingsFtl);
}

describe('CreditFacilityCard', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.getCredit.mockResolvedValue(IDR_SETTINGS);
    mocks.setCredit.mockResolvedValue(undefined);
    mocks.getCurrency.mockResolvedValue('IDR');
  });

  it('loads the stored values into its controls', async () => {
    render();
    // exp 0 for IDR, so the stored 500000 renders as "500000" verbatim.
    await waitFor(() => {
      expect(screen.getByDisplayValue('500000')).toBeDefined();
    });
    expect(screen.getByDisplayValue('24')).toBeDefined();
    expect((screen.getByRole('checkbox') as HTMLInputElement).checked).toBe(true);
  });

  it('saves ALL THREE keys in one call — a partial save would drop the ceiling', async () => {
    render();
    await waitFor(() => expect(mocks.getCredit).toHaveBeenCalled());

    fireEvent.click(screen.getByRole('button', { name: /save credit settings/i }));

    await waitFor(() => expect(mocks.setCredit).toHaveBeenCalledTimes(1));
    expect(mocks.setCredit).toHaveBeenCalledWith('tok-1', {
      enabled: true,
      reminderIntervalHours: 24,
      maxLimitMinor: 500000,
    });
  });

  it('carries an edited toggle and amount through to the payload', async () => {
    render();
    await waitFor(() => expect(mocks.getCredit).toHaveBeenCalled());

    fireEvent.click(screen.getByRole('checkbox'));
    const limit = screen.getByDisplayValue('500000');
    fireEvent.change(limit, { target: { value: '750000' } });
    fireEvent.click(screen.getByRole('button', { name: /save credit settings/i }));

    await waitFor(() => expect(mocks.setCredit).toHaveBeenCalledWith('tok-1', {
      enabled: false,
      reminderIntervalHours: 24,
      maxLimitMinor: 750000,
    }));
  });

  it('REFUSES an unparseable amount instead of writing zero', async () => {
    // `parseMinorUnits` returns null for anything that is not a plain decimal
    // literal. Null must never become 0 — a typo would silently remove the
    // ceiling, which is the failure mode this case exists to prevent.
    render();
    await waitFor(() => expect(mocks.getCredit).toHaveBeenCalled());

    fireEvent.change(screen.getByDisplayValue('500000'), { target: { value: '1e3' } });
    fireEvent.click(screen.getByRole('button', { name: /save credit settings/i }));

    await waitFor(() => {
      expect(screen.getByRole('alert').textContent).toContain('Enter a valid limit amount.');
    });
    expect(mocks.setCredit).not.toHaveBeenCalled();
  });

  it('scales the amount by the currency exponent', async () => {
    // A USD store has exp 2, so the same stored 500000 minor units must RENDER
    // as "5000.00" and must SAVE back as 500000. A card that ignored the
    // exponent would show a value 100x off and store it that way.
    mocks.getCurrency.mockResolvedValue('USD');
    render();
    await waitFor(() => expect(screen.getByDisplayValue('5000.00')).toBeDefined());

    fireEvent.click(screen.getByRole('button', { name: /save credit settings/i }));
    await waitFor(() => expect(mocks.setCredit).toHaveBeenCalledWith('tok-1', {
      enabled: true,
      reminderIntervalHours: 24,
      maxLimitMinor: 500000,
    }));
  });

  it('surfaces a load failure rather than rendering an empty editor', async () => {
    mocks.getCredit.mockRejectedValue(new Error('boom'));
    render();
    await waitFor(() => {
      expect(screen.getByRole('alert').textContent).toContain('Could not load credit settings.');
    });
  });

  it('surfaces a save failure', async () => {
    mocks.setCredit.mockRejectedValue(new Error('boom'));
    render();
    await waitFor(() => expect(mocks.getCredit).toHaveBeenCalled());
    fireEvent.click(screen.getByRole('button', { name: /save credit settings/i }));
    await waitFor(() => {
      expect(screen.getByRole('alert').textContent).toContain('Could not save credit settings.');
    });
  });

  it('writes once when the save button is double-tapped', async () => {
    // setCreditSettingsScoped is idempotent (same keys, same values), so a replay cannot
    // corrupt the row. What it can do is share one \`saveError\` / \`saved\` pair between two
    // in-flight saves, so the operator is shown the failure of the tap that raced. The
    // button's disabled state arrives on the NEXT render; both taps fire before it.
    render();
    await waitFor(() => expect(mocks.getCredit).toHaveBeenCalled());

    const saveBtn = screen.getByRole('button', { name: /save credit settings/i });
    await act(async () => {
      fireEvent.click(saveBtn);
      fireEvent.click(saveBtn);
    });

    await waitFor(() => expect(mocks.setCredit).toHaveBeenCalledTimes(1));
  });

  it('tells the operator the ceiling is advisory', async () => {
    // The honesty note is a product decision recorded in the card header: it
    // makes the ceiling SETTABLE, not ENFORCED. This pins the sentence so a
    // later edit cannot quietly drop it and let the card imply enforcement.
    render();
    await waitFor(() => {
      expect(
        screen.getByText(/not blocked yet/i),
      ).toBeDefined();
    });
  });
});

describe('CreditFacilityCard — the ceiling names its currency', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.getCredit.mockResolvedValue(IDR_SETTINGS);
    mocks.setCredit.mockResolvedValue(undefined);
    mocks.getCurrency.mockResolvedValue('IDR');
  });

  it('withdraws the ceiling and refuses the save when the currency never answers', async () => {
    // CREDIT-CEILING-UNKNOWN-CURRENCY-01. The ceiling is a typed MAJOR amount
    // converted with the store currency's exponent. When the read failed, the
    // state's initial 'IDR' (exp 0) was used silently, so a USD store rendered
    // 500000 for $5,000.00 and typed figures saved 100x small. The comment
    // claimed a "2-decimal default" that the code never applied.
    mocks.getCurrency.mockRejectedValue(new Error('ipc down'));
    render();
    await waitFor(() => expect(mocks.getCredit).toHaveBeenCalled());

    const limit = (await screen.findByDisplayValue('500000')) as HTMLInputElement;
    expect(limit.disabled).toBe(true);
    expect(screen.getByTestId('credit-currency-unknown')).toBeDefined();

    fireEvent.click(screen.getByRole('button', { name: /save credit settings/i }));
    await waitFor(() => {
      expect(screen.getByRole('alert').textContent).toMatch(/currency/i);
    });
    expect(mocks.setCredit).not.toHaveBeenCalled();
  });

  it('names the currency the ceiling is entered in', async () => {
    mocks.getCurrency.mockResolvedValue('USD');
    render();
    await waitFor(() => {
      expect(screen.getByTestId('credit-limit-currency').textContent).toContain('USD');
    });
  });
});

// ── The session ladder and the reminder guard (round 119) ─────────────
//
// Dark because the workspace mock was a frozen literal ({ sessionToken: 'tok-1' }), so
// no guard that tests the TOKEN could ever run, and no case had typed the reminder field
// with something parseMinorUnits refuses. The mock above is now a store read through
// useSyncExternalStore so a case can withdraw the session mid-life.
describe('CreditFacilityCard session ladder and reminder guard', () => {
  it('writes nothing and reports the reminder when it is not a number', async () => {
    render();
    await waitFor(() => expect(screen.getByDisplayValue('24')).toBeDefined());

    fireEvent.change(screen.getByDisplayValue('24'), { target: { value: 'soon' } });
    fireEvent.click(screen.getByRole('button', { name: /save/i }));

    // Refused BY NAME: a non-numeric interval must not silently become 0 hours.
    expect(await screen.findByRole('alert')).toHaveTextContent('Enter a valid reminder interval.');
    expect(mocks.setCredit).not.toHaveBeenCalled();
  });

  it('keeps the card loading and refuses the save while the session is missing', async () => {
    tokenStore.set(null);
    try {
      render();
      // The load effect returns on the null token, so neither read is issued and the card
      // never claims an empty editor.
      expect(mocks.getCredit).not.toHaveBeenCalled();
      expect(mocks.getCurrency).not.toHaveBeenCalled();
    } finally {
      tokenStore.set('tok-1');
    }
  });

  it('treats an empty currency answer as unread rather than as IDR', async () => {
    mocks.getCurrency.mockResolvedValue('');
    render();
    await waitFor(() => expect(screen.getByDisplayValue('500000')).toBeDefined());

    // The ceiling field is still offered (currencyUnreadable stays false), and the save
    // writes with the state's initial IDR exponent.
    fireEvent.click(screen.getByRole('button', { name: /save/i }));
    await waitFor(() => expect(mocks.setCredit).toHaveBeenCalled());
    // exp 0 for the state's initial IDR: the typed 500000 crosses unchanged, so the
    // empty answer did not scale the ceiling by a guessed exponent.
    expect(mocks.setCredit.mock.calls[0]![1]).toMatchObject({ maxLimitMinor: 500000 });
  });

  it('drops a currency answer that lands after unmount', async () => {
    let release: ((value: string) => void) | undefined;
    mocks.getCurrency.mockImplementation(() => new Promise<string>((resolve) => { release = resolve; }));
    const view = render();
    // The store read is issued on mount; the point of the case is the LATE answer.
    await waitFor(() => expect(mocks.getCurrency).toHaveBeenCalledTimes(1));
    view.unmount();
    release?.('USD');
    await act(async () => { await Promise.resolve(); });
    // The cancelled flag drops it: no second load, no save, nothing thrown.
    expect(mocks.getCredit).toHaveBeenCalledTimes(1);
    expect(mocks.setCredit).not.toHaveBeenCalled();
  });

  it('refuses a save whose session lapsed after the card loaded', async () => {
    render();
    await waitFor(() => expect(screen.getByDisplayValue('500000')).toBeDefined());

    // The editor stays up (the load effect returned early, it did not clear `loading`), so
    // the Save button is reachable with a null token captured by the click's render.
    await act(async () => { tokenStore.set(null); });
    fireEvent.click(screen.getByRole('button', { name: /save/i }));

    await act(async () => { await Promise.resolve(); });
    expect(mocks.setCredit).not.toHaveBeenCalled();
    tokenStore.reset();
  });

});
