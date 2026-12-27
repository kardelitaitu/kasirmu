import { describe, expect, it, vi, beforeEach } from 'vitest';
import { useEffect, useState } from 'react';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import { ToastProvider } from '@/components/Toast';
import WarehouseCountFlow from '@/features/warehouse/WarehouseCountFlow';
import stockCountingFtl from '@/locales/stock-counting.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import salesFtl from '@/locales/sales.ftl?raw';

// ── WarehouseCountFlow, the session and location guards (round 123) ─────────
//
// The sibling suite always mounts with a live token AND a location, so every
// guard that exists for the absent case was unreachable by construction:
//   :106  loadCounts     no token   -> read nothing, claim nothing
//   :121  products effect no token or no location -> products = null
//   :155  loadLines      refused read -> banner
//   :167  handleCreate   no token   -> write nothing
//   :197  resolveScan    no token   -> no scan handling
//   :255  handleRecord   no token   -> write nothing
//   :269  handleRemove   no token   -> write nothing
//   :281  handleComplete no token   -> complete nothing
//
// The token and the location are PROPS, so a lapse is a re-render; the harness
// below holds both in state and publishes its setters from an effect (a
// module binding assigned during render is what the react-hooks rules forbid).

const apiMocks = vi.hoisted(() => ({
  listStockCounts: vi.fn(),
  getCountLines: vi.fn(),
  updateCountLine: vi.fn(),
  addCountLine: vi.fn(),
  removeCountLine: vi.fn(),
  createStockCount: vi.fn(),
  updateStockCountStatus: vi.fn(),
  completeStockCount: vi.fn(),
  listWarehouseProductsAtLocation: vi.fn(),
  shell: { tablet: false },
}));

vi.mock('@/api/inventoryCounts', () => ({
  listStockCounts: (...args: unknown[]) => apiMocks.listStockCounts(...args),
  getCountLines: (...args: unknown[]) => apiMocks.getCountLines(...args),
  updateCountLine: (...args: unknown[]) => apiMocks.updateCountLine(...args),
  addCountLine: (...args: unknown[]) => apiMocks.addCountLine(...args),
  removeCountLine: (...args: unknown[]) => apiMocks.removeCountLine(...args),
  createStockCount: (...args: unknown[]) => apiMocks.createStockCount(...args),
  updateStockCountStatus: (...args: unknown[]) => apiMocks.updateStockCountStatus(...args),
  completeStockCount: (...args: unknown[]) => apiMocks.completeStockCount(...args),
}));

vi.mock('@/api/products', () => ({
  listWarehouseProductsAtLocation: (...args: unknown[]) => apiMocks.listWarehouseProductsAtLocation(...args),
}));

vi.mock('@/utils/shellKind', () => ({ isTabletShell: () => apiMocks.shell.tablet }));

const count = (over: Record<string, unknown> = {}) => ({
  id: 'sc-1',
  count_number: 'SC-101',
  status: 'in_progress',
  count_type: 'full',
  notes: '',
  counted_by: 'user-1',
  created_at: '2026-07-01',
  completed_at: null,
  updated_at: '2026-07-01',
  ...over,
});

const line = (over: Record<string, unknown> = {}) => ({
  id: 'line-1',
  count_id: 'sc-1',
  sku: 'SKU-9',
  product_name: 'Widget',
  expected_qty: 12,
  counted_qty: null as number | null,
  difference: null,
  notes: '',
  ...over,
});

const product = (over: Record<string, unknown> = {}) => ({
  sku: 'SKU-9',
  name: 'Widget',
  barcode: 'BC-9',
  stock_qty: 12,
  price: { minor_units: 1000, currency: 'IDR' },
  ...over,
});

const onCompleted = vi.fn();
const setters = { token: (_v: string) => {}, location: (_v: string) => {} };

function Harness({ token, location }: { token: string; location: string }) {
  const [tok, setTok] = useState(token);
  const [loc, setLoc] = useState(location);
  useEffect(() => {
    setters.token = setTok;
    setters.location = setLoc;
  }, []);
  return (
    <ToastProvider>
      <WarehouseCountFlow sessionToken={tok} locationId={loc} onCompleted={onCompleted} />
    </ToastProvider>
  );
}

const renderFlow = (token = 'tok', location = 'loc-1') => renderWithFluentSync(
  <Harness token={token} location={location} />,
  stockCountingFtl,
  sharedFtl,
  salesFtl,
);

const scanInput = () => document.querySelector('.warehouse-scan-input') as HTMLInputElement | null;

async function openCount(name: RegExp) {
  const button = await screen.findByRole('button', { name });
  await act(async () => {
    fireEvent.click(button);
  });
  await screen.findByRole('button', { name: /^Back$/ });
}

beforeEach(() => {
  vi.clearAllMocks();
  apiMocks.shell.tablet = false;
  apiMocks.listStockCounts.mockResolvedValue([count()]);
  apiMocks.getCountLines.mockResolvedValue([line()]);
  apiMocks.updateCountLine.mockResolvedValue({});
  apiMocks.addCountLine.mockResolvedValue({});
  apiMocks.removeCountLine.mockResolvedValue({});
  apiMocks.createStockCount.mockResolvedValue(count({ id: 'sc-new', count_number: 'SC-200' }));
  apiMocks.updateStockCountStatus.mockResolvedValue({});
  apiMocks.completeStockCount.mockResolvedValue([]);
  apiMocks.listWarehouseProductsAtLocation.mockResolvedValue([product()]);
});

describe('WarehouseCountFlow — session and location guards', () => {
  it('reads nothing and claims no empty list without a session', async () => {
    renderFlow('', 'loc-1');
    await act(async () => {
      await Promise.resolve();
    });
    expect(apiMocks.listStockCounts).not.toHaveBeenCalled();
    expect(apiMocks.listWarehouseProductsAtLocation).not.toHaveBeenCalled();
    expect(screen.queryByText(/are none|No counts/i)).toBeNull();
  });

  it('leaves the catalogue unknown when no location is chosen', async () => {
    renderFlow('tok', '');
    await waitFor(() => expect(apiMocks.listStockCounts).toHaveBeenCalled());
    expect(apiMocks.listWarehouseProductsAtLocation).not.toHaveBeenCalled();
  });

  it('starts reading once a session and a location arrive', async () => {
    renderFlow('', '');
    await act(async () => {
      setters.token('tok');
      setters.location('loc-1');
    });
    await waitFor(() => expect(apiMocks.listStockCounts).toHaveBeenCalled());
    expect(apiMocks.listStockCounts.mock.calls[0]![0]).toBe('tok');
    await waitFor(() => expect(apiMocks.listWarehouseProductsAtLocation).toHaveBeenCalled());
  });

  it('reports a refused line read instead of showing an empty count', async () => {
    apiMocks.getCountLines.mockRejectedValue(new Error('lines unreadable'));
    renderFlow();
    await openCount(/SC-101/);
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('Count failed');
    expect(alert.textContent).not.toContain('lines unreadable');
  });

  it('writes nothing from any control once the session lapses', async () => {
    renderFlow();
    await openCount(/SC-101/);
    // The rows are already read; lapse the token WITHOUT a re-read.
    await act(async () => {
      setters.token('');
    });

    // scan
    const input = scanInput()!;
    await act(async () => {
      fireEvent.change(input, { target: { value: 'SKU-9' } });
      fireEvent.keyDown(input, { key: 'Enter' });
    });
    // record
    const counted = screen.getByLabelText('Counted SKU-9');
    await act(async () => {
      fireEvent.change(counted, { target: { value: '11' } });
      fireEvent.blur(counted);
    });
    // remove
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Remove SKU-9' }));
    });
    // complete
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Complete Count' }));
    });

    expect(apiMocks.addCountLine).not.toHaveBeenCalled();
    expect(apiMocks.updateCountLine).not.toHaveBeenCalled();
    expect(apiMocks.removeCountLine).not.toHaveBeenCalled();
    expect(apiMocks.completeStockCount).not.toHaveBeenCalled();
  });

  it('refuses a create once the session lapses', async () => {
    renderFlow();
    await screen.findByRole('button', { name: /SC-101/ });
    await act(async () => {
      setters.token('');
    });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Start Count' }));
    });
    await act(async () => {
      fireEvent.click(screen.getByTestId('confirm-dialog-confirm'));
    });
    expect(apiMocks.createStockCount).not.toHaveBeenCalled();
  });

  it('ignores a blank scan and does not add a line', async () => {
    renderFlow();
    await openCount(/SC-101/);
    const input = scanInput()!;
    await act(async () => {
      fireEvent.change(input, { target: { value: '   ' } });
      fireEvent.keyDown(input, { key: 'Enter' });
    });
    expect(apiMocks.addCountLine).not.toHaveBeenCalled();
  });

  it('dismisses the create dialog without a write', async () => {
    renderFlow();
    await act(async () => {
      fireEvent.click(await screen.findByRole('button', { name: 'Start Count' }));
    });
    await act(async () => {
      fireEvent.click(screen.getByTestId('confirm-dialog-cancel'));
    });
    expect(apiMocks.createStockCount).not.toHaveBeenCalled();
  });

  it('reports a refused record and keeps the typed quantity', async () => {
    apiMocks.updateCountLine.mockRejectedValue(new Error('write refused'));
    renderFlow();
    await openCount(/SC-101/);
    const counted = screen.getByLabelText('Counted SKU-9') as HTMLInputElement;
    await act(async () => {
      fireEvent.change(counted, { target: { value: '11' } });
      fireEvent.blur(counted);
    });
    await waitFor(() => expect(apiMocks.updateCountLine).toHaveBeenCalled());
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).not.toContain('write refused');
    expect(screen.getByLabelText('Counted SKU-9')).toBeInTheDocument();
  });

  it('reports a refused remove and keeps the line on screen', async () => {
    apiMocks.removeCountLine.mockRejectedValue(new Error('delete refused'));
    renderFlow();
    await openCount(/SC-101/);
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Remove SKU-9' }));
    });
    await waitFor(() => expect(apiMocks.removeCountLine).toHaveBeenCalled());
    expect(await screen.findByRole('alert')).toBeInTheDocument();
    expect(screen.getByLabelText('Counted SKU-9')).toBeInTheDocument();
  });
});
