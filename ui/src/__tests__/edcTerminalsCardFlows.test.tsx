// ── EdcTerminalsCard: the terminal register, not just its add form ──────
//
// The two existing suites cover the add form's double-submit guard and the
// default-terminal prop contract. Everything else the card does was unguarded:
// the row rendering (badges, default badge, vendor/model optionality), the
// Test Connection round trip with its three arms (ready / error / lapsed
// session), the edit path, the wireless connection-type switch that also
// re-picks the transport, the delete confirmation, and the boundary defence
// against a non-array list response.
//
// The API module and WorkspaceContext are the only mocks; ToastProvider,
// Modal, ConfirmDialog, SettingsSelect and the form state all run real.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ToastProvider } from '@/components/Toast';
import settingsFtl from '@/locales/settings.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import { EdcTerminalsCard } from '@/features/settings/components/EdcTerminalsCard';
import type { EdcTerminalDto } from '@/api/edc';

const apiMocks = vi.hoisted(() => ({
  list: vi.fn(),
  create: vi.fn(),
  update: vi.fn(),
  remove: vi.fn(),
  status: vi.fn(),
}));
vi.mock('@/api/edc', () => ({
  listEdcTerminalsScoped: (...a: unknown[]) => apiMocks.list(...a),
  createEdcTerminalScoped: (...a: unknown[]) => apiMocks.create(...a),
  updateEdcTerminalScoped: (...a: unknown[]) => apiMocks.update(...a),
  deleteEdcTerminalScoped: (...a: unknown[]) => apiMocks.remove(...a),
  edcTerminalStatusScoped: (...a: unknown[]) => apiMocks.status(...a),
}));
const ws = vi.hoisted(() => ({ token: 'tok-1' as string | null }));
vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: ws.token, resolvedStoreId: 'store-1' }),
}));

const T1 = {
  id: 't1',
  name: 'Counter One',
  connectionType: 'wired',
  transport: 'serial',
  address: 'COM3',
  vendor: 'ingenico',
  model: 'iPP320',
  isActive: true,
} as EdcTerminalDto;
const T2 = {
  id: 't2',
  name: 'Counter Two',
  connectionType: 'wireless',
  transport: 'tcp',
  address: '10.0.0.5:9100',
  vendor: null,
  model: null,
  isActive: false,
} as unknown as EdcTerminalDto;

/**
 * Render the card under the app's real provider stack.
 *
 * The plain `render()` helper leaves out LocalizationProvider, so every
 * `useLocalization()` call renders the message id instead of the copy; the
 * shared `renderWithProviders` adds theme, zoom, brand, toast and the bundles.
 */
async function renderCard(props: { onSelectDefaultTerminal?: (id: string) => void } = {}) {
  const { renderWithProviders } = await import('@/__tests__/test-utils/render');
  return renderWithProviders(
    <ToastProvider>
      <EdcTerminalsCard defaultTerminalId="t1" {...props} />
    </ToastProvider>,
    settingsFtl,
    sharedFtl,
  );
}

const row = (name: string) => screen.getByText(name).closest('.edc-terminal-item') as HTMLElement;
const nameInput = () => document.querySelector('#edc-name') as HTMLInputElement;
const addrInput = () => document.querySelector('#edc-address') as HTMLInputElement;
const form = () => document.querySelector('.edc-form') as HTMLFormElement;
const formError = () => document.querySelector('.edc-form-error');

beforeEach(() => {
  vi.clearAllMocks();
  ws.token = 'tok-1';
  apiMocks.list.mockResolvedValue([T1, T2]);
  apiMocks.status.mockResolvedValue({ status: 'ready' });
  apiMocks.create.mockResolvedValue({});
  apiMocks.update.mockResolvedValue({});
  apiMocks.remove.mockResolvedValue({});
});

describe('EdcTerminalsCard rows', () => {
  it('renders the badges, the default badge and only the optional details that exist', async () => {
    await renderCard({ onSelectDefaultTerminal: vi.fn() });
    await waitFor(() => expect(screen.getByText('Counter One')).toBeInTheDocument());
    const one = row('Counter One');
    expect(one.textContent).toContain('wired');
    expect(one.textContent).toContain('serial');
    expect(one.textContent).toContain('Active');
    expect(one.textContent).toContain('ingenico');
    expect(one.textContent).toContain('iPP320');
    // The default badge marks t1; t2 has neither the badge nor a set-default
    // button, and it omits the vendor/model details entirely.
    expect(within(one).getByText(/default/i)).toBeInTheDocument();
    const two = row('Counter Two');
    expect(two.textContent).toContain('Inactive');
    expect(two.textContent).not.toContain('ingenico');
    // The default row itself offers no Set-as-Default control; the other row does.
    expect(within(one).queryByRole('button', { name: /set as default/i })).toBeNull();
    expect(within(two).getByRole('button', { name: /set as default/i })).toBeDefined();
  });

  it('offers Set default on a non-default row and reports the choice', async () => {
    const onSelect = vi.fn();
    await renderCard({ onSelectDefaultTerminal: onSelect });
    await waitFor(() => expect(screen.getByText('Counter Two')).toBeInTheDocument());
    await userEvent.click(within(row('Counter Two')).getByRole('button', { name: /set as default/i }));
    expect(onSelect).toHaveBeenCalledWith('t2');
  });

  it('hides the set-default control when the card is used without the prop', async () => {
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter Two')).toBeInTheDocument());
    expect(screen.queryByRole('button', { name: /set as default/i })).toBeNull();
  });
});

describe('EdcTerminalsCard reads', () => {
  it('shows the loading sentence, then the empty sentence for an empty list', async () => {
    let release: (v: EdcTerminalDto[]) => void = () => {};
    apiMocks.list.mockReturnValue(new Promise<EdcTerminalDto[]>((r) => { release = r; }));
    await renderCard();
    expect(screen.getByText(/loading/i)).toBeInTheDocument();
    release([]);
    await waitFor(() => expect(screen.getByText(/no edc card terminals/i)).toBeInTheDocument());
  });

  it('normalises a non-array answer instead of crashing the render', async () => {
    apiMocks.list.mockResolvedValue(null);
    await renderCard();
    await waitFor(() => expect(screen.getByText(/no edc card terminals/i)).toBeInTheDocument());
  });

  it('toasts the load failure and still shows the empty state', async () => {
    apiMocks.list.mockRejectedValue(new Error('boom'));
    await renderCard();
    await waitFor(() => expect(screen.getByText(/no edc card terminals/i)).toBeInTheDocument());
    expect(document.querySelector('.toast')).not.toBeNull();
  });
});

describe('EdcTerminalsCard Test Connection', () => {
  it('shows the returned status on the row', async () => {
    apiMocks.status.mockResolvedValue({ status: 'offline' });
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter One')).toBeInTheDocument());
    await userEvent.click(within(row('Counter One')).getByRole('button', { name: /test connection counter one/i }));
    await waitFor(() => expect(within(row('Counter One')).getByText(/offline/i)).toBeInTheDocument());
    expect(apiMocks.status).toHaveBeenCalledWith('tok-1', 't1');
  });

  it('marks the row as errored and toasts when the probe itself fails', async () => {
    apiMocks.status.mockRejectedValue(new Error('no port'));
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter One')).toBeInTheDocument());
    await userEvent.click(within(row('Counter One')).getByRole('button', { name: /test connection counter one/i }));
    await waitFor(() => expect(within(row('Counter One')).getByText(/^error$/i)).toBeInTheDocument());
    expect(document.querySelector('.toast')).not.toBeNull();
  });

  it('refuses to test with no session and says so', async () => {
    ws.token = null;
    // With no token the initial read is skipped too, so the card is empty.
    await renderCard();
    await waitFor(() => expect(screen.getByText(/no edc card terminals/i)).toBeInTheDocument());
    expect(apiMocks.status).not.toHaveBeenCalled();
  });
});

describe('EdcTerminalsCard add and edit', () => {
  it('lets the browser block a save with no address', async () => {
    // Both name and address carry the native `required` attribute, so clicking
    // Save never reaches onSubmit at all. Pin that: the guard that matters for a
    // real operator is the browser's, and the card must not create anything.
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter One')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /add edc terminal/i }));
    await userEvent.type(nameInput(), 'Lane 3');
    await userEvent.click(screen.getByRole('button', { name: /save terminal/i }));
    expect(apiMocks.create).not.toHaveBeenCalled();
    expect(form()).not.toBeNull();
  });

  it('still refuses a blank address when the submit skips native validation', async () => {
    // A programmatic submit (\`fireEvent.submit\`, or Enter from a field the
    // browser does not constrain) reaches handleSubmit with an empty address, so
    // the handler's own guard is the one that has to hold.
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter One')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /add edc terminal/i }));
    await userEvent.type(nameInput(), 'Lane 3');
    fireEvent.submit(form());
    await waitFor(() => expect(formError()).not.toBeNull());
    expect(apiMocks.create).not.toHaveBeenCalled();
  });

  it('refuses a blank name the same way, through the handler guard', async () => {
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter One')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /add edc terminal/i }));
    await userEvent.type(addrInput(), 'COM9');
    fireEvent.submit(form());
    await waitFor(() => expect(formError()).not.toBeNull());
    expect(apiMocks.create).not.toHaveBeenCalled();
  });

  it('creates a terminal with trimmed values and nulls for the blank optional fields', async () => {
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter One')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /add edc terminal/i }));
    await userEvent.type(nameInput(), '  Lane 3  ');
    await userEvent.type(addrInput(), '  /dev/ttyUSB1  ');
    await userEvent.type(document.querySelector('#edc-vendor') as HTMLInputElement, '   ');
    await userEvent.click(screen.getByRole('button', { name: /save terminal/i }));
    await waitFor(() =>
      expect(apiMocks.create).toHaveBeenCalledWith('tok-1', {
        name: 'Lane 3',
        connectionType: 'wired',
        transport: 'serial',
        address: '/dev/ttyUSB1',
        vendor: null,
        model: null,
        isActive: true,
      }),
    );
    // The list is re-read after a successful write, and the modal closes.
    await waitFor(() => expect(apiMocks.list).toHaveBeenCalledTimes(2));
    expect(form()).toBeNull();
  });

  it('prefills the edit form and updates the row it came from', async () => {
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter One')).toBeInTheDocument());
    await userEvent.click(within(row('Counter One')).getByRole('button', { name: /edit edc terminal counter one/i }));
    expect(nameInput()).toHaveValue('Counter One');
    expect(addrInput()).toHaveValue('COM3');
    expect((document.querySelector('#edc-vendor') as HTMLInputElement)).toHaveValue('ingenico');
    await userEvent.clear(nameInput());
    await userEvent.type(nameInput(), 'Counter 1A');
    await userEvent.click(screen.getByRole('button', { name: /save terminal/i }));
    await waitFor(() =>
      expect(apiMocks.update).toHaveBeenCalledWith(
        'tok-1',
        expect.objectContaining({ id: 't1', name: 'Counter 1A', vendor: 'ingenico', model: 'iPP320' }),
      ),
    );
  });

  it('reports a failed write in the form instead of closing it', async () => {
    apiMocks.create.mockRejectedValue(new Error('duplicate address'));
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter One')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /add edc terminal/i }));
    await userEvent.type(nameInput(), 'Lane 3');
    await userEvent.type(addrInput(), 'COM4');
    await userEvent.click(screen.getByRole('button', { name: /save terminal/i }));
    await waitFor(() => expect(formError()).not.toBeNull());
    expect(form()).not.toBeNull();
  });
});

describe('EdcTerminalsCard delete', () => {
  it('deletes after confirmation and re-reads the list', async () => {
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter One')).toBeInTheDocument());
    await userEvent.click(within(row('Counter One')).getByRole('button', { name: /delete counter one/i }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByTestId('confirm-dialog-confirm'));
    await waitFor(() => expect(apiMocks.remove).toHaveBeenCalledWith('tok-1', 't1'));
    await waitFor(() => expect(apiMocks.list).toHaveBeenCalledTimes(2));
  });

  it('leaves the terminal alone when the confirmation is cancelled', async () => {
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter One')).toBeInTheDocument());
    await userEvent.click(within(row('Counter One')).getByRole('button', { name: /delete counter one/i }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByTestId('confirm-dialog-cancel'));
    expect(apiMocks.remove).not.toHaveBeenCalled();
  });

  it('toasts a failed delete and keeps the row', async () => {
    apiMocks.remove.mockRejectedValue(new Error('in use'));
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter One')).toBeInTheDocument());
    await userEvent.click(within(row('Counter One')).getByRole('button', { name: /delete counter one/i }));
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByTestId('confirm-dialog-confirm'));
    await waitFor(() => expect(document.querySelector('.toast')).not.toBeNull());
    expect(screen.getByText('Counter One')).toBeInTheDocument();
  });
// ── Round 143: the form's own writers and both replay latches ───────────
//
// A statement map over these two suites left the connection-type switch's
// transport re-pick, the lapsed-session submit guard, both double-submit
// latches, the edit form's transport/model/active writers and both dismiss
// controls dark. Each case below names the arm it pays.
describe('EdcTerminalsCard — form writers and replay latches (round 143)', () => {
  beforeEach(() => {
    apiMocks.list.mockResolvedValue([
      T1,
      T2,
    ]);
  });

  it('re-picks the transport when the connection type changes, both directions', async () => {
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter One')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /add edc terminal/i }));
    // The id sits on SettingsSelect's hidden native <select> (the trigger is a
    // separate button), so a change on it is the same call the popover makes.
    const conn = document.querySelector('#edc-conn-type') as HTMLSelectElement;
    const transportValue = () => (document.querySelector('#edc-transport') as HTMLSelectElement).value;
    // Wired starts on serial; switching to wireless must move it to tcp so the
    // form never carries a transport the new connection cannot use.
    expect(transportValue()).toBe('serial');
    fireEvent.change(conn, { target: { value: 'wireless' } });
    expect(transportValue()).toBe('tcp');
    fireEvent.change(document.querySelector('#edc-conn-type') as HTMLSelectElement, { target: { value: 'wired' } });
    expect(transportValue()).toBe('serial');
  });

  it('refuses a submit whose session lapsed while the form was open', async () => {
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter One')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /add edc terminal/i }));
    ws.token = null;
    // Typing re-renders, so the handler closes over the lapsed token.
    await userEvent.type(nameInput(), 'Lane 9');
    await userEvent.type(addrInput(), 'COM10');
    fireEvent.submit(form());
    await waitFor(() => expect(formError()).not.toBeNull());
    // settingsFtl/sharedFtl do not carry pos-toast-auth-required (it lives in
    // sales.ftl), so the missing-key fallback IS the id; asserted so a bundle
    // change that starts resolving it shows up here.
    expect(formError()!.textContent).toBe('pos-toast-auth-required');
    expect(apiMocks.create).not.toHaveBeenCalled();
  });

  it('writes once when two submits land in the same tick', async () => {
    const gate: { resolve: ((v: unknown) => void) | null } = { resolve: null };
    apiMocks.create.mockReturnValue(new Promise((resolve) => { gate.resolve = resolve; }));
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter One')).toBeInTheDocument());
    await userEvent.click(screen.getByRole('button', { name: /add edc terminal/i }));
    await userEvent.type(nameInput(), 'Lane 9');
    await userEvent.type(addrInput(), 'COM10');
    await act(async () => {
      fireEvent.submit(form());
      fireEvent.submit(form());
    });
    expect(apiMocks.create).toHaveBeenCalledTimes(1);
    await act(async () => { gate.resolve?.({}); });
  });

  it('carries the transport, the model and the active switch into an edit', async () => {
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter One')).toBeInTheDocument());
    await userEvent.click(within(row('Counter One')).getByRole('button', { name: /edit edc terminal counter one/i }));
    fireEvent.change(document.querySelector('#edc-transport') as HTMLSelectElement, { target: { value: 'usb' } });
    const model = document.querySelector('#edc-model') as HTMLInputElement;
    await userEvent.clear(model);
    await userEvent.type(model, 'iPP350');
    await userEvent.click(document.querySelector('#edc-active') as HTMLElement);
    await userEvent.click(screen.getByRole('button', { name: /save terminal/i }));
    await waitFor(() =>
      expect(apiMocks.update).toHaveBeenCalledWith(
        'tok-1',
        expect.objectContaining({ id: 't1', transport: 'usb', model: 'iPP350', isActive: false }),
      ),
    );
  });

  it('dismisses an edit form from the header X and from the footer Cancel without writing', async () => {
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter One')).toBeInTheDocument());
    await userEvent.click(within(row('Counter One')).getByRole('button', { name: /edit edc terminal counter one/i }));
    await userEvent.click(document.querySelector('.modal-close-btn') as HTMLElement);
    await waitFor(() => expect(form()).toBeNull());
    await userEvent.click(within(row('Counter One')).getByRole('button', { name: /edit edc terminal counter one/i }));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(form()).toBeNull());
    expect(apiMocks.update).not.toHaveBeenCalled();
  });

  it('deletes once when two confirms land in the same tick', async () => {
    const gate: { resolve: ((v: unknown) => void) | null } = { resolve: null };
    apiMocks.remove.mockReturnValue(new Promise((resolve) => { gate.resolve = resolve; }));
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter One')).toBeInTheDocument());
    await userEvent.click(within(row('Counter One')).getByRole('button', { name: /delete counter one/i }));
    const dialog = await screen.findByRole('dialog');
    const confirm = within(dialog).getByTestId('confirm-dialog-confirm');
    await act(async () => {
      fireEvent.click(confirm);
      fireEvent.click(confirm);
    });
    expect(apiMocks.remove).toHaveBeenCalledTimes(1);
    await act(async () => { gate.resolve?.({}); });
    await waitFor(() => expect(apiMocks.list).toHaveBeenCalledTimes(2));
  });
});
  it('warns instead of going silent when Test lands on a lapsed session', async () => {
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter One')).toBeInTheDocument());
    ws.token = null;
    // Opening the add form re-renders, so the row's handler closes over the lapsed token.
    await userEvent.click(screen.getByRole('button', { name: /add edc terminal/i }));
    await userEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    await userEvent.click(within(row('Counter One')).getByRole('button', { name: /test connection counter one/i }));
    await waitFor(() => expect(document.querySelector('.toast')).not.toBeNull());
    expect(apiMocks.status).not.toHaveBeenCalled();
    expect(within(row('Counter One')).queryByText(/offline|ready/i)).toBeNull();
  });

  it('refuses a delete whose session lapsed while the dialog was open', async () => {
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter One')).toBeInTheDocument());
    await userEvent.click(within(row('Counter One')).getByRole('button', { name: /delete counter one/i }));
    const dialog = await screen.findByRole('dialog');
    ws.token = null;
    // Opening the add form re-renders the card while the confirmation stays
    // mounted, so the confirm button's handler closes over the null token.
    await userEvent.click(screen.getByRole('button', { name: /add edc terminal/i }));
    await userEvent.click(within(dialog).getByTestId('confirm-dialog-confirm'));
    expect(apiMocks.remove).not.toHaveBeenCalled();
  });
  it('saves an edit whose vendor and model were never set', async () => {
    // Counter Two came back with null vendor/model, so opening it and saving
    // exercises the ?? '' seeds on the way in and the || null folds on the way out.
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter Two')).toBeInTheDocument());
    await userEvent.click(within(row('Counter Two')).getByRole('button', { name: /edit edc terminal counter two/i }));
    await userEvent.click(screen.getByRole('button', { name: /save terminal/i }));
    await waitFor(() =>
      expect(apiMocks.update).toHaveBeenCalledWith(
        'tok-1',
        expect.objectContaining({ id: 't2', vendor: null, model: null }),
      ),
    );
  });

  it('prints a busy probe result as Busy, not as ready', async () => {
    apiMocks.status.mockResolvedValue({ status: 'busy' });
    await renderCard();
    await waitFor(() => expect(screen.getByText('Counter One')).toBeInTheDocument());
    await userEvent.click(within(row('Counter One')).getByRole('button', { name: /test connection counter one/i }));
    await waitFor(() => expect(within(row('Counter One')).getByText(/^busy$/i)).toBeInTheDocument());
  });
  it('ignores a superseded terminal list that answers after a session switch', async () => {
    // The list read is scoped to the session, so a slow answer for the
    // previous store must not replace the current store's register: its row
    // ids feed edit, delete and set-default writes under the NEW session.
    let resolveOld!: (v: EdcTerminalDto[]) => void;
    let resolveNew!: (v: EdcTerminalDto[]) => void;
    apiMocks.list.mockImplementation((token: string) =>
      token === 'tok-2'
        ? new Promise<EdcTerminalDto[]>((r) => { resolveNew = r; })
        : new Promise<EdcTerminalDto[]>((r) => { resolveOld = r; }),
    );
    await renderCard();
    await waitFor(() => expect(apiMocks.list).toHaveBeenCalledWith('tok-1'));

    ws.token = 'tok-2';
    // Any interaction re-renders the card under the new token, which re-runs
    // the load effect for the new session while the old read is in flight.
    await userEvent.click(screen.getByRole('button', { name: /add edc terminal/i }));
    await waitFor(() => expect(apiMocks.list).toHaveBeenCalledWith('tok-2'));

    await act(async () => {
      resolveNew([{ ...T2, name: 'New Store Terminal' }]);
    });
    await waitFor(() => expect(screen.getByText('New Store Terminal')).toBeInTheDocument());

    await act(async () => {
      resolveOld([T1]);
    });
    expect(screen.getByText('New Store Terminal')).toBeInTheDocument();
    expect(screen.queryByText('Counter One')).toBeNull();
  });

});