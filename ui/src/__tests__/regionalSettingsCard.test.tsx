// ── RegionalSettingsCard tests ─────────────────────────────────────
//
// Covers: the slice-3 Business Defaults card — effective values with
// provenance rendering, single-entity usability (primary location, no
// picker), the save flow through set_regional_config_scoped with the
// read-after-write response, and typed error display.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, render, screen, fireEvent, waitFor } from '@testing-library/react';
import { LocalizationProvider } from '@fluent/react';
import type { ReactNode, ReactElement } from 'react';
import { RegionalSettingsCard } from '@/features/settings/screens/RegionalSettingsCard';
import type { RegionalConfig } from '@/api/regional';
import type * as RegionalApi from '@/api/regional';

// ── Fluent test l10n ───────────────────────────────────────────────

const REGIONAL_KEYS: Record<string, string> = {
  'settings-regional-title': 'Regional',
  'settings-regional-subtitle': 'Market facts this location answers.',
  'settings-regional-locale': 'Locale (BCP-47)',
  'settings-regional-locale-placeholder': 'e.g. id-ID — blank inherits',
  'settings-regional-currency': 'Currency (ISO-4217)',
  'settings-regional-currency-placeholder': 'e.g. IDR — blank inherits',
  'settings-regional-currency-inherit': 'Inherit (scope above)',
  'settings-regional-timezone': 'Timezone',
  'settings-regional-timezone-inherit': 'Inherit (scope above)',
  'settings-regional-timezone-utc': 'UTC (legacy sentinel)',
  'settings-regional-timezone-legacy': 'legacy',
  'settings-regional-country': 'Market anchor (ISO-3166)',
  'settings-regional-country-placeholder': 'e.g. ID — blank leaves the entity unchanged',
  'settings-regional-country-hint': "Resolved through the location's legal entity.",
  'settings-regional-save': 'Save regional defaults',
  'settings-regional-saving': 'Saving…',
  'settings-regional-saved': 'Regional defaults saved.',
  'settings-regional-error-save': 'Could not save the regional defaults.',
  'settings-regional-error-load': 'Could not load the regional defaults.',
  'settings-regional-no-location': 'No location to configure yet.',
  'settings-regional-scope-location': 'Set at this location',
  'settings-regional-scope-legal-entity': 'Inherited from the legal entity',
  'settings-regional-scope-organization': 'Organization default',
  'settings-regional-scope-built-in': 'Built-in default',
  'settings-section-loading': 'Loading…',
};

const testL10n = {
  bundles: [],
  areBundlesEmpty: () => true,
  parseMarkup: (str: string) => [{ nodeName: '#text', textContent: str } as unknown as Node],
  getElement: (sourceElement: ReactElement) => sourceElement,
  getString: (id: string) => REGIONAL_KEYS[id] ?? id,
  reportError: () => {},
  getBundle: () => null,
  getChildren: (str: string) => str,
};

// ── Fixtures ───────────────────────────────────────────────────────

const baseConfig: RegionalConfig = {
  location_id: 'loc-1',
  legal_entity_id: 'ent-1',
  country_code: null,
  locale: { value: 'en-US', scope: 'built_in' },
  timezone: { value: 'Asia/Makassar', scope: 'legal_entity' },
  currency: { value: 'USD', scope: 'location' },
};

const mockGetPrimaryLocationScoped = vi.fn();
const mockGetRegionalConfigScoped = vi.fn();
const mockSetRegionalConfigScoped = vi.fn();
const mockListCurrenciesScoped = vi.fn();

// Mutable so a case can lapse the session after the card has loaded.
const wsState = vi.hoisted(() => ({ sessionToken: 'tok-123' as string | null }));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: wsState.sessionToken }),
}));

vi.mock('@/api/locations', () => ({
  getPrimaryLocationScoped: (...args: unknown[]) => mockGetPrimaryLocationScoped(...args),
}));

vi.mock('@/api/regional', async (importOriginal) => {
  const actual = await importOriginal<typeof RegionalApi>();
  return {
    ...actual,
    getRegionalConfigScoped: (...args: unknown[]) => mockGetRegionalConfigScoped(...args),
    setRegionalConfigScoped: (...args: unknown[]) => mockSetRegionalConfigScoped(...args),
  };
});

vi.mock('@/api/currency', () => ({
  listCurrenciesScoped: (...args: unknown[]) => mockListCurrenciesScoped(...args),
}));

vi.mock('@/features/settings/SettingsSelect', () => ({
  default: ({ id, value, onChange, options, disabled, ariaLabel, placeholder }: {
    id?: string; value: string; onChange: (v: string) => void;
    options: { value: string; label: string }[];
    disabled?: boolean; ariaLabel?: string; placeholder?: string;
  }) => (
    <select
      id={id}
      value={value}
      onChange={(e) => onChange(e.target.value)}
      disabled={disabled}
      aria-label={ariaLabel}
      data-testid={id}
      data-placeholder={placeholder}
    >
      {options.map((opt) => (
        <option key={opt.value} value={opt.value}>{opt.label}</option>
      ))}
    </select>
  ),
}));

// ── Wrapper ─────────────────────────────────────────────────────────

function Wrapper({ children }: { children: ReactNode }) {
  return (
    <LocalizationProvider l10n={testL10n as unknown as React.ComponentProps<typeof LocalizationProvider>['l10n']}>
      {children}
    </LocalizationProvider>
  );
}

function renderCard() {
  return render(
    <Wrapper>
      <RegionalSettingsCard />
    </Wrapper>,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  wsState.sessionToken = 'tok-123';
  mockGetPrimaryLocationScoped.mockResolvedValue({ id: 'loc-1', name: 'Main', is_primary: true });
  mockGetRegionalConfigScoped.mockResolvedValue(baseConfig);
  mockListCurrenciesScoped.mockResolvedValue([
    { code: 'USD', name: 'US Dollar', minor_exponent: 2, symbol: '$' },
    { code: 'IDR', name: 'Rupiah', minor_exponent: 2, symbol: 'Rp' },
  ]);
});

describe('RegionalSettingsCard', () => {
  it('renders the effective values with provenance from the read', async () => {
    renderCard();
    await waitFor(() => expect(screen.getByTestId('regional-timezone-select')).toBeTruthy());

    // The effective currency (location layer) is preselected; the timezone
    // inherited from the entity shows as the inherit option (blank draft).
    expect((screen.getByTestId('regional-currency-select') as HTMLSelectElement).value).toBe('USD');
    expect((screen.getByTestId('regional-timezone-select') as HTMLSelectElement).value).toBe('');
    // Provenance copy resolves from the scope names.
    expect(screen.getByText('Inherited from the legal entity')).toBeTruthy();
    expect(screen.getByText('Built-in default')).toBeTruthy();
  });

  it('is single-entity usable: no location picker, primary location only', async () => {
    renderCard();
    await waitFor(() => expect(screen.getByTestId('regional-timezone-select')).toBeTruthy());
    // Exactly two selects (timezone + currency): no location or entity picker.
    expect(screen.getAllByRole('combobox').length).toBe(2);
    expect(mockGetRegionalConfigScoped).toHaveBeenCalledWith('tok-123', 'loc-1');
  });

  it('saves the edited draft and applies the read-after-write response', async () => {
    const updated: RegionalConfig = {
      ...baseConfig,
      locale: { value: 'id-ID', scope: 'location' },
      currency: { value: 'IDR', scope: 'location' },
      country_code: 'ID',
    };
    mockSetRegionalConfigScoped.mockResolvedValue(updated);
    renderCard();

    fireEvent.change(await screen.findByLabelText('Locale (BCP-47)'), { target: { value: 'id-ID' } });
    fireEvent.change(screen.getByTestId('regional-currency-select'), { target: { value: 'IDR' } });
    fireEvent.change(screen.getByLabelText('Market anchor (ISO-3166)'), { target: { value: 'ID' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save regional defaults' }));

    await waitFor(() => expect(mockSetRegionalConfigScoped).toHaveBeenCalledTimes(1));
    expect(mockSetRegionalConfigScoped).toHaveBeenCalledWith('tok-123', 'loc-1', {
      locale: 'id-ID',
      timezone: '',
      currency: 'IDR',
      country_code: 'ID',
    });
    // The response replaces the state: provenance + saved status update.
    // Locale AND currency both answer at location provenance now.
    await waitFor(() => expect(screen.getByText('Regional defaults saved.')).toBeTruthy());
    expect(screen.getAllByText('Set at this location').length).toBe(2);
  });

  it('renders the typed error copy when the save is rejected', async () => {
    // An untyped rejection falls through parseAppError to the card's own
    // localized fallback copy.
    mockSetRegionalConfigScoped.mockRejectedValue('storage failure');
    renderCard();

    fireEvent.click(await screen.findByRole('button', { name: 'Save regional defaults' }));

    await waitFor(() => expect(screen.getByRole('alert')).toBeTruthy());
    expect(screen.getByText('Could not save the regional defaults.')).toBeTruthy();
  });
});

// ── Round 131: the empty/error/guard renders and the draft plumbing ──
describe('RegionalSettingsCard — resilience and the draft', () => {
  const editableConfig: RegionalConfig = {
    ...baseConfig,
    locale: { value: 'en-US', scope: 'location' },
    timezone: { value: '', scope: 'location' },
    currency: { value: 'USD', scope: 'legal_entity' },
  };

  it('says there is no location and reads no config', async () => {
    mockGetPrimaryLocationScoped.mockResolvedValue(null);
    renderCard();
    await waitFor(() => expect(screen.getByText('No location to configure yet.')).toBeTruthy());
    expect(mockGetRegionalConfigScoped).not.toHaveBeenCalled();
  });

  it('shows the load failure copy and never the backend text', async () => {
    mockGetRegionalConfigScoped.mockRejectedValue(new Error('db is locked'));
    renderCard();
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('Could not load the regional defaults.');
    expect(alert.textContent).not.toContain('db is locked');
  });

  it('reads nothing and stays on the loading card without a session', async () => {
    wsState.sessionToken = null;
    renderCard();
    await waitFor(() => expect(screen.getByText('Loading…')).toBeTruthy());
    expect(mockGetPrimaryLocationScoped).not.toHaveBeenCalled();
    expect(mockListCurrenciesScoped).not.toHaveBeenCalled();
  });

  it('labels each provenance tier', async () => {
    mockGetRegionalConfigScoped.mockResolvedValue({
      ...baseConfig,
      locale: { value: 'en-US', scope: 'organization' },
      timezone: { value: 'UTC', scope: 'built_in' },
      currency: { value: 'IDR', scope: 'legal_entity' },
    });
    renderCard();
    await waitFor(() => expect(screen.getByTestId('regional-currency-select')).toBeTruthy());
    expect(screen.getByText('Organization default')).toBeTruthy();
    expect(screen.getByText('Built-in default')).toBeTruthy();
    expect(screen.getByText('Inherited from the legal entity')).toBeTruthy();
  });

  it('clears the market anchor when the write answers without one', async () => {
    mockGetRegionalConfigScoped.mockResolvedValue({ ...editableConfig, country_code: 'ID' });
    mockSetRegionalConfigScoped.mockResolvedValue({ ...editableConfig, country_code: null });
    renderCard();
    await waitFor(() => expect(screen.getByTestId('regional-currency-select')).toBeTruthy());
    expect((screen.getByLabelText('Market anchor (ISO-3166)') as HTMLInputElement).value).toBe('ID');

    fireEvent.click(screen.getByRole('button', { name: 'Save regional defaults' }));
    await waitFor(() => expect(screen.getByText('Regional defaults saved.')).toBeTruthy());
    expect((screen.getByLabelText('Market anchor (ISO-3166)') as HTMLInputElement).value).toBe('');
  });

  it('keeps a pre-preset timezone visible as a legacy option and saves it unchanged', async () => {
    const legacyTz = 'Europe/Berlin';
    mockGetRegionalConfigScoped.mockResolvedValue({
      ...editableConfig,
      timezone: { value: legacyTz, scope: 'location' },
    });
    mockSetRegionalConfigScoped.mockResolvedValue({
      ...editableConfig,
      timezone: { value: legacyTz, scope: 'location' },
    });
    renderCard();
    const select = await screen.findByTestId('regional-timezone-select') as HTMLSelectElement;
    await waitFor(() => expect(select.value).toBe(legacyTz));
    // The row is labelled as legacy so a cursor pass does not silently rewrite it.
    const option = Array.from(select.options).find((o) => o.value === legacyTz);
    expect(option?.textContent).toContain(legacyTz + ' — legacy');

    fireEvent.click(screen.getByRole('button', { name: 'Save regional defaults' }));
    await waitFor(() => expect(mockSetRegionalConfigScoped).toHaveBeenCalledTimes(1));
    expect(mockSetRegionalConfigScoped.mock.calls[0]![2]).toMatchObject({ timezone: legacyTz });
  });

  it('sends a timezone picked from the presets', async () => {
    mockGetRegionalConfigScoped.mockResolvedValue(editableConfig);
    mockSetRegionalConfigScoped.mockResolvedValue({
      ...editableConfig,
      timezone: { value: 'Asia/Makassar', scope: 'location' },
    });
    renderCard();
    const select = await screen.findByTestId('regional-timezone-select') as HTMLSelectElement;
    fireEvent.change(select, { target: { value: 'Asia/Makassar' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save regional defaults' }));
    await waitFor(() => expect(mockSetRegionalConfigScoped).toHaveBeenCalledTimes(1));
    expect(mockSetRegionalConfigScoped.mock.calls[0]![2]).toMatchObject({ timezone: 'Asia/Makassar' });
  });

  it('writes once for a double click while the first save is in flight', async () => {
    mockGetRegionalConfigScoped.mockResolvedValue(editableConfig);
    let release: (v: unknown) => void = () => {};
    const held = new Promise((resolve) => { release = resolve; });
    mockSetRegionalConfigScoped.mockImplementationOnce(() => held);
    renderCard();
    await screen.findByRole('button', { name: 'Save regional defaults' });

    const button = screen.getByRole('button', { name: 'Save regional defaults' });
    // Both taps inside ONE act(): React commits saving=true after the first
    // click and disables the button, so the disabled attribute would mask the
    // latch. The latch is what protects a replay that beats the commit.
    act(() => {
      fireEvent.click(button);
      fireEvent.click(button);
    });
    release({ ...editableConfig });
    await waitFor(() => expect(screen.getByText('Regional defaults saved.')).toBeTruthy());
    expect(mockSetRegionalConfigScoped).toHaveBeenCalledTimes(1);
  });

  it('refuses to write once the session has lapsed', async () => {
    mockGetRegionalConfigScoped.mockResolvedValue(editableConfig);
    const view = renderCard();
    await screen.findByRole('button', { name: 'Save regional defaults' });

    wsState.sessionToken = null;
    // Re-render so the click handler sees the lapsed token rather than the one
    // captured by the render that mounted the card.
    view.rerender(
      <Wrapper>
        <RegionalSettingsCard />
      </Wrapper>,
    );
    fireEvent.click(screen.getByRole('button', { name: 'Save regional defaults' }));
    expect(mockSetRegionalConfigScoped).not.toHaveBeenCalled();
  });
});
