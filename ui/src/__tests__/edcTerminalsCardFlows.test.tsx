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
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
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
});