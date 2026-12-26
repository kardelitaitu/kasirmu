import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, screen, fireEvent, waitFor } from '@testing-library/react';
import { renderInAct } from '@/test-utils/renderInAct';
import { withFluent, withFluentLocale } from '@/i18n/test-utils';
import EmailReportSettings from '@/features/settings/EmailReportSettings';
import { HARNESS_SESSION_TOKEN } from '@/__tests__/test-utils/harnessDefaults';
import salesFtl from '@/locales/sales.ftl?raw';
import settingsFtl from '@/locales/settings.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import salesIdFtl from '@/locales/sales.id.ftl?raw';
import settingsIdFtl from '@/locales/settings.id.ftl?raw';
import sharedIdFtl from '@/locales/shared.id.ftl?raw';

// ── Mocks ────────────────────────────────────────────────────────

const mockGetSetting = vi.fn();
const mockSetSetting = vi.fn();
const mockGetReportSchedule = vi.fn();
const mockSaveReportSchedule = vi.fn();
const mockGetReportScheduleScoped = vi.fn();
const mockSendTestReport = vi.fn();
const mockAddToast = vi.fn();

vi.mock('@/api/settings', () => ({
  getSettingScoped: (...args: unknown[]) => mockGetSetting(...args),
  setSettingScoped: (...args: unknown[]) => mockSetSetting(...args),
}));

vi.mock('@/api/email', () => ({
  getReportSchedule: () => mockGetReportSchedule(),
  // Separate spy, not a delegate: a mirror registers a call on the unscoped spy, which makes
  // `expect(unscoped).not.toHaveBeenCalled()` unprovable. See DataManagementBackup.test.tsx.
  getReportScheduleScoped: (token: string) => mockGetReportScheduleScoped(token),
  saveReportSchedule: (...args: unknown[]) => mockSaveReportSchedule(...args),
  sendTestReport: () => mockSendTestReport(),
}));

vi.mock('@/components/Toast', () => ({
  useToast: () => ({ addToast: mockAddToast }),
}));

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({
    session: { user_id: 'test-user' },
    loading: false,
  }),
}));

// Mutable so a test can SWITCH STORES: loadConfig and loadSchedule both depend on
// sessionToken, so changing it issues a second read while the first is in flight.
// Reset in beforeEach so the token cannot leak between cases.
const wsState = vi.hoisted(() => ({ sessionToken: 'mock-session-token' }));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({
    sessionToken: wsState.sessionToken,
    terminalId: 'test-terminal',
  }),
}));

// The card is mounted on BOTH shells but its schedule/send commands are
// desktop-only; a mutable flag lets a case sit on the tablet.
const { shellState } = vi.hoisted(() => ({ shellState: { tablet: false } }));
vi.mock('@/utils/shellKind', () => ({
  isTabletShell: () => shellState.tablet,
}));

vi.mock('@/app/Tooltip', () => ({
  default: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));

vi.mock('@/components', () => ({
  ...vi.importActual('@/components'),
  requiredLocalized: (l10n: { getString: (id: string) => string }, id: string) =>
    l10n.getString(id),
}));

vi.mock('@/components/Card', () => ({
  Card: ({ children, header }: { children: React.ReactNode; header?: React.ReactNode }) => (
    <div className="card">
      {header && <div className="card-header">{header}</div>}
      <div className="card-body">{children}</div>
    </div>
  ),
}));

vi.mock('@/components/Button', () => ({
  Button: ({
    children,
    onClick,
    disabled,
    'aria-label': ariaLabel,
  }: {
    children: React.ReactNode;
    onClick?: () => void;
    disabled?: boolean;
    'aria-label'?: string;
  }) => (
    <button type="button" onClick={onClick} disabled={disabled} aria-label={ariaLabel}>
      {children}
    </button>
  ),
}));

// ── Test utilities ────────────────────────────────────────────────

async function renderWithFluent(ui: React.ReactElement) {
  return renderInAct(withFluent(ui, sharedFtl, salesFtl, settingsFtl));
}

async function renderWithFluentId(ui: React.ReactElement) {
  return renderInAct(
    withFluentLocale('id', ui, sharedIdFtl, salesIdFtl, settingsIdFtl),
  );
}

// ── Default mocks ────────────────────────────────────────────────

beforeEach(() => {
  vi.clearAllMocks();
  // A store-switching test mutates this, so later cases need it restored.
  wsState.sessionToken = 'mock-session-token';
  mockGetSetting.mockResolvedValue(null);
  mockGetReportSchedule.mockResolvedValue(null);
  // Configured in parallel rather than by delegating, for the reason above.
  mockGetReportScheduleScoped.mockResolvedValue(null);
});

// ── Tests ────────────────────────────────────────────────────────

describe('EmailReportSettings — EN', () => {
  describe('Loading state', () => {
    it('shows loading indicator while settings load', async () => {
      mockGetSetting.mockReturnValue(new Promise(() => {})); // Never resolves
      await renderWithFluent(<EmailReportSettings />);
      expect(screen.getByText(/loading email settings/i)).toBeInTheDocument();
    });
  });

  describe('Schedule loading', () => {
    it('reads the schedule through the scoped command, passing the session token', async () => {
      // get_report_schedule_scoped (email.rs:148) enforces permissions::REPORTS_SCHEDULE; the
      // unscoped command checks nothing. The write half of this pair already requires a token --
      // saveReportSchedule(sessionToken, config) at api/email.ts:29 -- so the read was the odd one
      // out, and the component already holds sessionToken (:45) and uses it for getSettingScoped
      // (:70).
      await renderWithFluent(<EmailReportSettings />);
      await waitFor(() => {
        expect(mockGetReportScheduleScoped).toHaveBeenCalledWith(HARNESS_SESSION_TOKEN);
      });
      expect(mockGetReportSchedule).not.toHaveBeenCalled();
    });
  });

  describe('SMTP form rendering', () => {
    it('renders the email settings card', async () => {
      await renderWithFluent(<EmailReportSettings />);
      expect(screen.getByText(/email reports/i)).toBeInTheDocument();
    });

  // A store switch must not let a SLOWER earlier config read win (guard added in
  // ac8910736). The sink is the SMTP host input, controlled from `config`, so it is
  // directly inspectable -- and this file already locates it by placeholder.
  //
  // It matters more than a mislabelled field: saveConfig writes the config state that was
  // just rendered, so a stale read can persist the PREVIOUS store's SMTP host, username
  // and password over this one.
  //
  // Order is enforced by CALL COUNT and the stale arm answers with a DIFFERENT host, so
  // the late write is observable rather than a no-op.
  it('ignores a slower earlier SMTP config read after the token changes', async () => {
    let releaseStale: (v: unknown) => void = () => {};
    const stalePending = new Promise((resolve) => { releaseStale = resolve; });

    // Call 1 (store A) held open; it will answer with the PREVIOUS host.
    mockGetSetting.mockImplementationOnce(() => stalePending);
    mockGetSetting.mockImplementation(() =>
      Promise.resolve(JSON.stringify({ host: 'current-store.example.com', port: 587 })),
    );

    const view = await renderWithFluent(<EmailReportSettings />);
    await waitFor(() => expect(mockGetSetting).toHaveBeenCalledTimes(1));

    // Switch stores; the second read is issued and wins with the CURRENT host.
    wsState.sessionToken = 'mock-session-token-2';
    await act(async () => {
      view.rerender(withFluent(<EmailReportSettings />, sharedFtl, salesFtl, settingsFtl));
    });
    await waitFor(() => expect(mockGetSetting).toHaveBeenCalledTimes(2));
    await waitFor(() => {
      expect(screen.getByPlaceholderText('smtp.example.com')).toHaveValue('current-store.example.com');
    });

    // Only NOW does the store-A read settle, after store B already won.
    await act(async () => {
      releaseStale(JSON.stringify({ host: 'stale-store.example.com', port: 25 }));
      await stalePending;
    });

    // The guard held: the late host was discarded.
    expect(screen.getByPlaceholderText('smtp.example.com')).toHaveValue('current-store.example.com');
  });

    it('renders SMTP host input', async () => {
      await renderWithFluent(<EmailReportSettings />);
      expect(screen.getByPlaceholderText('smtp.example.com')).toBeInTheDocument();
    });

    it('renders SMTP port input', async () => {
      await renderWithFluent(<EmailReportSettings />);
      const portInput = screen.getByDisplayValue('587');
      expect(portInput).toBeInTheDocument();
    });

  it('renders username input', async () => {
    await renderWithFluent(<EmailReportSettings />);
    const inputs = screen.getAllByRole('textbox');
    // Username field should exist (value is empty string initially)
    const usernameInput = inputs.find((i) => i.id === 'settings-email-username');
    expect(usernameInput).toBeInTheDocument();
  });

    it('renders password input', async () => {
      await renderWithFluent(<EmailReportSettings />);
      const passwordInput = screen.getByPlaceholderText(/password/i);
      expect(passwordInput).toBeInTheDocument();
      expect(passwordInput).toHaveAttribute('type', 'password');
    });

    it('renders from address input', async () => {
      await renderWithFluent(<EmailReportSettings />);
      expect(screen.getByPlaceholderText('reports@mystore.com')).toBeInTheDocument();
    });

  it('renders TLS toggle', async () => {
    await renderWithFluent(<EmailReportSettings />);
    const toggles = screen.getAllByRole('switch');
    expect(toggles.length).toBeGreaterThanOrEqual(1);
    // First switch is TLS (checked by default)
    expect(toggles[0]).toBeChecked();
  });

    it('renders Save button', async () => {
      await renderWithFluent(<EmailReportSettings />);
      expect(screen.getByText(/save smtp settings/i)).toBeInTheDocument();
    });

    it('renders Send Test button', async () => {
      await renderWithFluent(<EmailReportSettings />);
      expect(screen.getByText(/send test report/i)).toBeInTheDocument();
    });
  });

  describe('Loading existing config', () => {
    it('loads SMTP config from settings API', async () => {
      mockGetSetting.mockResolvedValue(
        JSON.stringify({
          host: 'mail.example.com',
          port: 465,
          username: 'user',
          password: 'pass',
          from: 'test@example.com',
          use_tls: false,
        }),
      );
      await renderWithFluent(<EmailReportSettings />);
      expect(mockGetSetting).toHaveBeenCalledWith('mock-session-token', 'smtp_config');
      expect(screen.getByDisplayValue('mail.example.com')).toBeInTheDocument();
      expect(screen.getByDisplayValue('465')).toBeInTheDocument();
      expect(screen.getByDisplayValue('user')).toBeInTheDocument();
      expect(screen.getByDisplayValue('test@example.com')).toBeInTheDocument();
    });

    it('uses defaults when no config exists', async () => {
      mockGetSetting.mockResolvedValue(null);
      await renderWithFluent(<EmailReportSettings />);
      expect(screen.getByDisplayValue('587')).toBeInTheDocument();
    });
  });

  describe('Form input changes', () => {
    it('updates host when typed', async () => {
      await renderWithFluent(<EmailReportSettings />);
      const hostInput = screen.getByPlaceholderText('smtp.example.com');
      fireEvent.change(hostInput, { target: { value: 'smtp.gmail.com' } });
      expect(hostInput).toHaveValue('smtp.gmail.com');
    });

    it('updates port when changed', async () => {
      await renderWithFluent(<EmailReportSettings />);
      const portInput = screen.getByDisplayValue('587');
      fireEvent.change(portInput, { target: { value: '465' } });
      expect(portInput).toHaveValue(465);
    });

    it('updates from address', async () => {
      await renderWithFluent(<EmailReportSettings />);
      const fromInput = screen.getByPlaceholderText('reports@mystore.com');
      fireEvent.change(fromInput, { target: { value: 'noreply@mystore.com' } });
      expect(fromInput).toHaveValue('noreply@mystore.com');
    });

  it('toggles TLS off', async () => {
    await renderWithFluent(<EmailReportSettings />);
    const toggle = screen.getAllByRole('switch')[0]!;
    fireEvent.click(toggle);
    expect(toggle).not.toBeChecked();
  });
  });

  describe('Password visibility toggle', () => {
    it('toggles password visibility on click', async () => {
      await renderWithFluent(<EmailReportSettings />);
      const passwordInput = screen.getByPlaceholderText(/password/i);
      expect(passwordInput).toHaveAttribute('type', 'password');

      // Find the eye toggle button (the one without role="switch")
      const toggleBtn = screen.getByPlaceholderText(/password/i)
        .closest('.settings-input-wrap')
        ?.querySelector('button');
      if (toggleBtn) {
        fireEvent.click(toggleBtn);
        expect(passwordInput).toHaveAttribute('type', 'text');
      }
    });
  });

  describe('SMTP validation', () => {
    it('shows error when host is empty', async () => {
      await renderWithFluent(<EmailReportSettings />);
      fireEvent.click(screen.getByText(/save smtp settings/i));
      await waitFor(() => {
        expect(mockAddToast).toHaveBeenCalledWith(
          expect.objectContaining({ type: 'error' }),
        );
      });
    });

    it('shows error when from is empty', async () => {
      await renderWithFluent(<EmailReportSettings />);
      fireEvent.change(screen.getByPlaceholderText('smtp.example.com'), {
        target: { value: 'smtp.example.com' },
      });
      fireEvent.click(screen.getByText(/save smtp settings/i));
      await waitFor(() => {
        expect(mockAddToast).toHaveBeenCalledWith(
          expect.objectContaining({ type: 'error' }),
        );
      });
    });

    it('shows error when from has no @', async () => {
      await renderWithFluent(<EmailReportSettings />);
      fireEvent.change(screen.getByPlaceholderText('smtp.example.com'), {
        target: { value: 'smtp.example.com' },
      });
      fireEvent.change(screen.getByPlaceholderText('reports@mystore.com'), {
        target: { value: 'invalid-email' },
      });
      fireEvent.click(screen.getByText(/save smtp settings/i));
      await waitFor(() => {
        expect(mockAddToast).toHaveBeenCalledWith(
          expect.objectContaining({ type: 'error' }),
        );
      });
    });
  });

  describe('Save config', () => {
    it('saves valid SMTP config', async () => {
      mockSetSetting.mockResolvedValue(undefined);
      await renderWithFluent(<EmailReportSettings />);

      fireEvent.change(screen.getByPlaceholderText('smtp.example.com'), {
        target: { value: 'smtp.example.com' },
      });
      fireEvent.change(screen.getByPlaceholderText('reports@mystore.com'), {
        target: { value: 'reports@example.com' },
      });
      fireEvent.click(screen.getByText(/save smtp settings/i));

      await waitFor(() => {
        expect(mockSetSetting).toHaveBeenCalledWith(
          'mock-session-token',
          'smtp_config',
          expect.stringContaining('smtp.example.com'),
        );
        expect(mockAddToast).toHaveBeenCalledWith(
          expect.objectContaining({ type: 'success' }),
        );
      });
    });

    // Regression guard for the smtp_config data-loss bug: the card cannot read
    // the stored password back (smtp_config is on the backend credential deny
    // list), so it used to post the whole blob with password:null on every save
    // and silently destroyed the secret. An untouched field must now be OMITTED
    // so the server-side keep-on-blank merge can carry it forward.
    it('omits the password key when the field was never touched', async () => {
      mockSetSetting.mockResolvedValue(undefined);
      await renderWithFluent(<EmailReportSettings />);

      fireEvent.change(screen.getByPlaceholderText('smtp.example.com'), {
        target: { value: 'smtp.example.com' },
      });
      fireEvent.change(screen.getByPlaceholderText('reports@mystore.com'), {
        target: { value: 'reports@example.com' },
      });
      fireEvent.click(screen.getByText(/save smtp settings/i));

      await waitFor(() => expect(mockSetSetting).toHaveBeenCalled());
      const written = mockSetSetting.mock.calls[0]?.[2];
      const payload = JSON.parse(typeof written === 'string' ? written : '{}') as {
        host?: string;
        password?: string;
      };
      expect(Object.prototype.hasOwnProperty.call(payload, 'password')).toBe(false);
      expect(payload.host).toBe('smtp.example.com');
    });

    it('writes a typed password and then reports it masked, not blank', async () => {
      mockSetSetting.mockResolvedValue(undefined);
      await renderWithFluent(<EmailReportSettings />);

      fireEvent.change(screen.getByPlaceholderText('smtp.example.com'), {
        target: { value: 'smtp.example.com' },
      });
      fireEvent.change(screen.getByPlaceholderText('reports@mystore.com'), {
        target: { value: 'reports@example.com' },
      });
      fireEvent.change(screen.getByPlaceholderText(/enter password/i), {
        target: { value: 's3cret' },
      });
      fireEvent.click(screen.getByText(/save smtp settings/i));

      await waitFor(() => expect(mockSetSetting).toHaveBeenCalled());
      const written = mockSetSetting.mock.calls[0]?.[2];
      const payload = JSON.parse(typeof written === 'string' ? written : '{}') as {
        password?: string;
      };
      expect(payload.password).toBe('s3cret');
      // Keep-on-blank must not become keep-forever, and once a secret is on
      // file the field says so instead of pretending to be empty.
      await waitFor(() => {
        expect(screen.getByPlaceholderText('\u2022\u2022\u2022\u2022\u2022\u2022\u2022\u2022')).toBeInTheDocument();
      });
      expect(screen.getByPlaceholderText('\u2022\u2022\u2022\u2022\u2022\u2022\u2022\u2022')).toHaveValue('');
    });
  });

  describe('Stored password is masked, never echoed', () => {
    it('does not load a stored password into the editable field', async () => {
      mockGetSetting.mockResolvedValue(
        JSON.stringify({
          host: 'mail.example.com',
          port: 465,
          username: 'user',
          password: 'stored-secret',
          from: 'test@example.com',
          use_tls: false,
        }),
      );
      await renderWithFluent(<EmailReportSettings />);
      expect(screen.queryByDisplayValue('stored-secret')).toBeNull();
      expect(screen.getByPlaceholderText('\u2022\u2022\u2022\u2022\u2022\u2022\u2022\u2022')).toBeInTheDocument();
      // The rest of the config still loads.
      expect(screen.getByDisplayValue('mail.example.com')).toBeInTheDocument();
    });
  });

  describe('Send test report', () => {
    it('disables Send Test button when host is empty', async () => {
      await renderWithFluent(<EmailReportSettings />);
      const sendBtn = screen.getByText(/send test report/i).closest('button');
      expect(sendBtn).toBeDisabled();
    });

    it('enables Send Test button when host is filled', async () => {
      await renderWithFluent(<EmailReportSettings />);
      fireEvent.change(screen.getByPlaceholderText('smtp.example.com'), {
        target: { value: 'smtp.example.com' },
      });
      const sendBtn = screen.getByText(/send test report/i).closest('button');
      expect(sendBtn).not.toBeDisabled();
    });
  });

  describe('Report schedule', () => {
    it('renders the schedule card', async () => {
      await renderWithFluent(<EmailReportSettings />);
      expect(screen.getByText(/report schedule/i)).toBeInTheDocument();
    });

  it('renders enabled toggle', async () => {
    await renderWithFluent(<EmailReportSettings />);
    const toggles = screen.getAllByRole('switch');
    expect(toggles.length).toBeGreaterThanOrEqual(2);
  });

    it('renders cadence select', async () => {
      await renderWithFluent(<EmailReportSettings />);
      expect(screen.getByDisplayValue(/daily/i)).toBeInTheDocument();
    });

    it('renders time input', async () => {
      await renderWithFluent(<EmailReportSettings />);
      expect(screen.getByDisplayValue('08:00')).toBeInTheDocument();
    });

    it('renders timezone input', async () => {
      await renderWithFluent(<EmailReportSettings />);
      expect(screen.getByDisplayValue('UTC')).toBeInTheDocument();
    });

    it('renders lookback days input', async () => {
      await renderWithFluent(<EmailReportSettings />);
      expect(screen.getByDisplayValue('1')).toBeInTheDocument();
    });

    it('renders report type checkboxes', async () => {
      await renderWithFluent(<EmailReportSettings />);
      const checkboxes = screen.getAllByRole('checkbox');
      expect(checkboxes.length).toBeGreaterThanOrEqual(7);
    });

    it('renders Add Recipient button', async () => {
      await renderWithFluent(<EmailReportSettings />);
      expect(screen.getByText(/\+ add recipient/i)).toBeInTheDocument();
    });

    it('adds a recipient input when Add Recipient clicked', async () => {
      await renderWithFluent(<EmailReportSettings />);
      fireEvent.click(screen.getByText(/\+ add recipient/i));
      const emailInputs = screen.getAllByRole('textbox', { name: /recipient/i });
      expect(emailInputs.length).toBe(1);
    });
  });

  describe('Re-entry guards', () => {
    // Each of the three handlers writes (or SENDS) once per tap. The buttons are not
    // disabled while busy -- `loading` only swaps their label -- so two clicks inside one
    // tick both pass the state flag, which React commits on the NEXT render.
    beforeEach(() => {
      mockSetSetting.mockResolvedValue(undefined);
      mockSaveReportSchedule.mockResolvedValue(undefined);
      mockSendTestReport.mockResolvedValue('Sent');
    });

    async function doubleTap(name: RegExp) {
      const btn = screen.getByRole('button', { name });
      await act(async () => {
        fireEvent.click(btn);
        fireEvent.click(btn);
      });
    }

    it('writes the SMTP settings once when Save is double-tapped', async () => {
      await renderWithFluent(<EmailReportSettings />);
      await waitFor(() => expect(screen.getByLabelText(/smtp host/i)).toBeTruthy());
      fireEvent.change(screen.getByLabelText(/smtp host/i), { target: { value: 'smtp.test' } });
      fireEvent.change(screen.getByLabelText(/from address/i), { target: { value: 'a@b.c' } });

      await doubleTap(/save smtp settings/i);

      await waitFor(() => expect(mockSetSetting).toHaveBeenCalledTimes(1));
    });

    it('sends ONE test report when Send Test Report is double-tapped', async () => {
      // The only handler here whose cost is outside the database: a replay delivers two
      // emails to the configured recipients.
      await renderWithFluent(<EmailReportSettings />);
      await waitFor(() => expect(screen.getByRole('button', { name: /send test report/i })).toBeTruthy());
      // The button is DISABLED without a host, and a disabled button fires no handler at
      // all -- the case would pass green against no guard whatsoever.
      fireEvent.change(screen.getByPlaceholderText('smtp.example.com'), {
        target: { value: 'smtp.example.com' },
      });

      await doubleTap(/send test report/i);

      await waitFor(() => expect(mockSendTestReport).toHaveBeenCalledTimes(1));
    });

    it('saves the schedule once when Save Schedule is double-tapped', async () => {
      await renderWithFluent(<EmailReportSettings />);
      await waitFor(() => expect(screen.getByRole('button', { name: /save schedule/i })).toBeTruthy());

      await doubleTap(/save schedule/i);

      await waitFor(() => expect(mockSaveReportSchedule).toHaveBeenCalledTimes(1));
    });
  });
});

describe('EmailReportSettings — ID', () => {
  it('renders in Indonesian locale', async () => {
    await renderWithFluentId(<EmailReportSettings />);
    expect(screen.getByPlaceholderText('smtp.example.com')).toBeInTheDocument();
  });

  it('renders schedule card in Indonesian', async () => {
    await renderWithFluentId(<EmailReportSettings />);
    expect(screen.getByDisplayValue('08:00')).toBeInTheDocument();
  });
});

// ── Coverage ceiling, measured (2026-12-26) ──────────────────────
// EmailReportSettings.tsx is at 163/164 statements, 38/38 functions and 86/94
// branches over this file. The one statement left is the SECOND staleness
// check in loadConfig (:116): it sits immediately after :113 with only
// synchronous work in between (setHasStoredPassword and a destructure), so the
// sequence counter provably cannot move between the two reads.
// ─────────────────────────────────────────────────────────────────
// ── The schedule card's write paths, the shell guards and the failure arms ──
// The suite above RENDERS the schedule card and double-taps its Save; nothing
// there changes a field, and the two desktop-only refusals and every rejection
// branch were unexecuted.
describe('EmailReportSettings — schedule writes, shell guards and failures', () => {
  beforeEach(() => {
    shellState.tablet = false;
    mockSetSetting.mockResolvedValue(undefined);
    mockSaveReportSchedule.mockResolvedValue(undefined);
    mockSendTestReport.mockResolvedValue('Test email sent');
  });
  afterEach(() => {
    shellState.tablet = false;
    vi.useRealTimers();
  });

  async function open() {
    await renderWithFluent(<EmailReportSettings />);
    await waitFor(() => expect(screen.getByText(/email reports/i)).toBeTruthy());
    return {
      host: () => screen.getByPlaceholderText('smtp.example.com'),
      from: () => screen.getByPlaceholderText('reports@mystore.com'),
      enabled: () => document.getElementById('settings-schedule-enabled') as HTMLInputElement,
      cadence: () => document.getElementById('settings-schedule-cadence') as HTMLSelectElement,
      time: () => document.getElementById('settings-schedule-time') as HTMLInputElement,
      timezone: () => document.getElementById('settings-schedule-tz') as HTMLInputElement,
      lookback: () => document.getElementById('settings-schedule-lookback') as HTMLInputElement,
      saveSchedule: () => screen.getByRole('button', { name: /save schedule/i }),
      saveSmtp: () => screen.getByRole('button', { name: /save smtp settings/i }),
      sendTest: () => screen.getByRole('button', { name: /send test report/i }),
    };
  }

  it('renders a stored schedule from the scoped read', async () => {
    mockGetReportScheduleScoped.mockResolvedValue({
      enabled: true,
      cadence: 'weekly',
      report_types: ['top_products'],
      recipients: ['ops@store.test'],
      send_at_time: '09:30',
      timezone: 'Asia/Jakarta',
      lookback_days: 7,
    });
    const ui = await open();

    await waitFor(() => expect(ui.enabled()).toBeChecked());
    expect(ui.cadence().value).toBe('weekly');
    expect(ui.time().value).toBe('09:30');
    expect(ui.timezone().value).toBe('Asia/Jakarta');
    expect(ui.lookback().value).toBe('7');
    expect(screen.getByRole('textbox', { name: /recipient 1/i })).toHaveValue('ops@store.test');
    expect(screen.getByRole('checkbox', { name: 'Top Products' })).toBeChecked();
  });

  it('persists every edited schedule field and strips a blank recipient', async () => {
    const ui = await open();
    await waitFor(() => expect(mockGetReportScheduleScoped).toHaveBeenCalled());

    // A blank recipient row is exactly what Add Recipient inserts; it must not
    // reach the backend.
    fireEvent.click(screen.getByText(/\+ add recipient/i));
    const recipient = screen.getByRole('textbox', { name: /recipient 1/i });
    fireEvent.change(recipient, { target: { value: '  ops@store.test  ' } });
    fireEvent.click(screen.getByRole('button', { name: /add recipient/i }));
    expect(screen.getAllByRole('textbox', { name: /recipient/i })).toHaveLength(2);
    // Remove the row the button just added again (the remove control names it).
    fireEvent.click(screen.getByRole('button', { name: /remove recipient 2/i }));
    expect(screen.getAllByRole('textbox', { name: /recipient/i })).toHaveLength(1);
    // Add one more and leave it blank: the save must strip it.
    fireEvent.click(screen.getByRole('button', { name: /add recipient/i }));

    fireEvent.click(ui.enabled());
    fireEvent.change(ui.cadence(), { target: { value: 'monthly' } });
    fireEvent.change(ui.time(), { target: { value: '07:15' } });
    fireEvent.change(ui.timezone(), { target: { value: 'Asia/Jakarta' } });
    fireEvent.change(ui.lookback(), { target: { value: '3' } });
    // A fractional lookback is refused outright rather than truncated.
    fireEvent.change(ui.lookback(), { target: { value: '3.5' } });
    expect(ui.lookback().value).toBe('3');
    // Swap the report-type selection: the default pair drops one, gains one.
    fireEvent.click(screen.getByRole('checkbox', { name: 'Daily Revenue' }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'Low Stock Alerts' }));

    fireEvent.click(ui.saveSchedule());
    await waitFor(() => expect(mockSaveReportSchedule).toHaveBeenCalledTimes(1));

    const [token, saved] = mockSaveReportSchedule.mock.calls[0] as [string, Record<string, unknown>];
    expect(token).toBe('mock-session-token');
    expect(saved).toMatchObject({
      enabled: true,
      cadence: 'monthly',
      send_at_time: '07:15',
      timezone: 'Asia/Jakarta',
      lookback_days: 3,
      // The blank row Add Recipient inserted is stripped; the typed address is
      // kept (the email input sanitizes its own surrounding whitespace).
      recipients: ['ops@store.test'],
    });
    expect((saved['recipients'] as string[]).length).toBe(1);
    expect(saved['report_types']).toContain('low_stock_alerts');
    expect(saved['report_types']).toContain('top_products');
    expect(saved['report_types']).not.toContain('daily_revenue');
    expect(mockAddToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'success' }));
  });

  it('drops a stale schedule read that lands after a store switch', async () => {
    let releaseStale: (v: unknown) => void = () => {};
    const stalePending = new Promise((resolve) => { releaseStale = resolve; });
    mockGetReportScheduleScoped.mockImplementationOnce(() => stalePending);
    mockGetReportScheduleScoped.mockImplementation(() => Promise.resolve({
      enabled: false,
      cadence: 'daily',
      report_types: ['daily_revenue'],
      recipients: [],
      send_at_time: '08:00',
      timezone: 'Asia/Jakarta',
      lookback_days: 2,
    }));

    const view = await renderWithFluent(<EmailReportSettings />);
    const timezone = () => (document.getElementById('settings-schedule-tz') as HTMLInputElement).value;
    const lookback = () => (document.getElementById('settings-schedule-lookback') as HTMLInputElement).value;
    // The FIRST read (store A) is the one held open, so the card stays on its
    // loading state until the store switch issues the second, winning read.
    await waitFor(() => expect(mockGetReportScheduleScoped).toHaveBeenCalledTimes(1));

    wsState.sessionToken = 'mock-session-token-2';
    await act(async () => {
      view.rerender(withFluent(<EmailReportSettings />, sharedFtl, salesFtl, settingsFtl));
    });
    await waitFor(() => expect(timezone()).toBe('Asia/Jakarta'));

    // The first (store A) read settles LAST and must be discarded.
    await act(async () => {
      releaseStale({
        enabled: true,
        cadence: 'weekly',
        report_types: ['top_products'],
        recipients: [],
        send_at_time: '23:45',
        timezone: 'Europe/Berlin',
        lookback_days: 30,
      });
      await stalePending;
    });
    expect(timezone()).toBe('Asia/Jakarta');
    expect(lookback()).toBe('2');
  });

  it('keeps the schedule defaults when there is no session token', async () => {
    wsState.sessionToken = '';
    const ui = await open();

    // No token: the read is skipped rather than issued against an empty scope.
    expect(mockGetReportScheduleScoped).not.toHaveBeenCalled();
    expect(ui.lookback().value).toBe('1');
    expect(ui.timezone().value).toBe('UTC');
  });

  it('reports a string rejection from the schedule save verbatim', async () => {
    mockSaveReportSchedule.mockRejectedValue('REPORTS_SCHEDULE_DENIED');
    const ui = await open();

    fireEvent.click(ui.saveSchedule());

    await waitFor(() => expect(mockAddToast).toHaveBeenCalledWith({
      message: 'REPORTS_SCHEDULE_DENIED',
      type: 'error',
    }));
  });

  it('falls back to the localized message for a non-string schedule failure', async () => {
    mockSaveReportSchedule.mockRejectedValue(new Error('transport exploded'));
    const ui = await open();

    fireEvent.click(ui.saveSchedule());

    await waitFor(() => expect(mockAddToast).toHaveBeenCalledWith({
      message: 'Failed to save schedule',
      type: 'error',
    }));
  });

  it('sends the test report and toasts the backend message', async () => {
    const ui = await open();
    fireEvent.change(ui.host(), { target: { value: 'smtp.example.com' } });

    fireEvent.click(ui.sendTest());

    await waitFor(() => expect(mockAddToast).toHaveBeenCalledWith({
      message: 'Test email sent',
      type: 'success',
    }));
    expect(mockSendTestReport).toHaveBeenCalledTimes(1);
  });

  it('reports a refused test send, keeping a string rejection verbatim', async () => {
    mockSendTestReport.mockRejectedValueOnce('SMTP_AUTH_FAILED').mockRejectedValueOnce(new Error('nope'));
    const ui = await open();
    fireEvent.change(ui.host(), { target: { value: 'smtp.example.com' } });

    fireEvent.click(ui.sendTest());
    await waitFor(() => expect(mockAddToast).toHaveBeenCalledWith({ message: 'SMTP_AUTH_FAILED', type: 'error' }));

    fireEvent.click(ui.sendTest());
    await waitFor(() => expect(mockAddToast).toHaveBeenCalledWith({ message: 'Failed to send test email', type: 'error' }));
  });

  it('reports a refused SMTP save without claiming success', async () => {
    mockSetSetting.mockRejectedValue(new Error('disk full'));
    const ui = await open();
    fireEvent.change(ui.host(), { target: { value: 'smtp.example.com' } });
    fireEvent.change(ui.from(), { target: { value: 'reports@example.com' } });

    fireEvent.click(ui.saveSmtp());

    await waitFor(() => expect(mockAddToast).toHaveBeenCalledWith({ message: 'Failed to save SMTP settings', type: 'error' }));
    expect(screen.queryByText(/saved/i)).toBeNull();
  });

  it('saves a cleared username as null rather than an empty string', async () => {
    const ui = await open();
    const username = screen.getByLabelText(/username/i) as HTMLInputElement;
    fireEvent.change(username, { target: { value: 'reports' } });
    expect(username).toHaveValue('reports');
    fireEvent.change(username, { target: { value: '' } });
    fireEvent.change(ui.host(), { target: { value: 'smtp.example.com' } });
    fireEvent.change(ui.from(), { target: { value: 'reports@example.com' } });

    fireEvent.click(ui.saveSmtp());

    await waitFor(() => expect(mockSetSetting).toHaveBeenCalledTimes(1));
    const payload = JSON.parse(mockSetSetting.mock.calls[0]![2] as string) as Record<string, unknown>;
    expect(payload['username']).toBeNull();
  });

  it('clears the saved tick two seconds after a successful save', async () => {
    const ui = await open();
    fireEvent.change(ui.host(), { target: { value: 'smtp.example.com' } });
    fireEvent.change(ui.from(), { target: { value: 'reports@example.com' } });

    fireEvent.click(ui.saveSmtp());

    await waitFor(() => expect(screen.getByText(/saved/i)).toBeInTheDocument());
    // The button's accessible name never changes (its aria-label is fixed), so
    // the tick has to be watched through the visible label.
    await waitFor(() => expect(screen.queryByText(/saved/i)).toBeNull(), { timeout: 3000 });
  });

  it('refuses both report actions on the tablet shell, before any invoke', async () => {
    shellState.tablet = true;
    mockGetReportScheduleScoped.mockResolvedValue({
      enabled: true, cadence: 'weekly', report_types: ['top_products'], recipients: [],
      send_at_time: '09:30', timezone: 'Asia/Jakarta', lookback_days: 7,
    });
    const ui = await open();

    // The tablet keeps its defaults instead of asking a shell that has no email
    // module, and neither write is attempted.
    expect(mockGetReportScheduleScoped).not.toHaveBeenCalled();
    expect(ui.lookback().value).toBe('1');
    expect(ui.timezone().value).toBe('UTC');

    fireEvent.change(ui.host(), { target: { value: 'smtp.example.com' } });
    fireEvent.click(ui.saveSchedule());
    fireEvent.click(ui.sendTest());

    const tabletMessage = 'Sending and scheduling reports needs the desktop app.';
    await waitFor(() => expect(mockAddToast).toHaveBeenCalledWith({ message: tabletMessage, type: 'warning' }));
    expect(mockAddToast).toHaveBeenCalledTimes(2);
    expect(mockSaveReportSchedule).not.toHaveBeenCalled();
    expect(mockSendTestReport).not.toHaveBeenCalled();
  });
});
