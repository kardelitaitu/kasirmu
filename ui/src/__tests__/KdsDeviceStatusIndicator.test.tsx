// KdsDeviceStatusIndicator - the kitchen display status pill.
//
// The component had NO suite of its own: it was only reached as a child of the
// Expo/kitchen screens, so the zero-device enrollment entry point, the polling
// interval, the non-array answer guard and every per-device row were unproven.
import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { act, render, screen, waitFor } from '@testing-library/react';
import { LocalizationProvider, ReactLocalization } from '@fluent/react';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import {
  KdsDeviceStatusIndicator,
  overallDeviceStatus,
} from '@/features/kds/components/KdsDeviceStatusIndicator';
import { listKdsDevicesScoped } from '@/api/kds';
import type { KdsDevice } from '@/api/kds';
import kdsFtl from '@/locales/kds.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

vi.mock('@/api/kds', () => ({
  listKdsDevicesScoped: vi.fn(),
}));

function l10n() {
  const bundle = new FluentBundle('en-US');
  bundle.addResource(new FluentResource(`${kdsFtl}\n${sharedFtl}`));
  return new ReactLocalization([bundle]);
}

function device(over: Partial<KdsDevice> = {}): KdsDevice {
  return {
    id: 'dev-1',
    name: 'Kitchen Display',
    connection_status: 'connected',
    last_seen_at: null,
    station_ids: [],
    is_active: true,
    ...over,
  } as unknown as KdsDevice;
}

function renderIndicator(props: Partial<React.ComponentProps<typeof KdsDeviceStatusIndicator>> = {}) {
  return render(
    <LocalizationProvider l10n={l10n()}>
      <KdsDeviceStatusIndicator sessionToken="tok-1" {...props} />
    </LocalizationProvider>,
  );
}

beforeEach(() => {
  vi.mocked(listKdsDevicesScoped).mockReset();
  vi.mocked(listKdsDevicesScoped).mockResolvedValue([]);
});

afterEach(() => {
  vi.useRealTimers();
});

describe('overallDeviceStatus', () => {
  it('reads all-connected as connected, some as stale and none as disconnected', () => {
    expect(overallDeviceStatus(3, 3)).toBe('connected');
    expect(overallDeviceStatus(1, 3)).toBe('stale');
    expect(overallDeviceStatus(0, 3)).toBe('disconnected');
    // 0/0 is 'connected' by the equality arm: an empty board is not a broken one.
    expect(overallDeviceStatus(0, 0)).toBe('connected');
  });
});

describe('KdsDeviceStatusIndicator', () => {
  it('renders nothing for an empty board with no enrollment entry point', async () => {
    const { container } = renderIndicator();
    await waitFor(() => {
      expect(listKdsDevicesScoped).toHaveBeenCalledWith('tok-1');
    });
    expect(container).toBeEmptyDOMElement();
  });

  it('offers the enroll action alone on an empty board when a parent supplies it', async () => {
    const onEnrollDevice = vi.fn();
    renderIndicator({ onEnrollDevice });

    const enroll = await screen.findByTestId('kds-device-status-enroll');
    expect(enroll).toHaveAccessibleName(/enroll/i);
    enroll.click();
    expect(onEnrollDevice).toHaveBeenCalledTimes(1);
    // The zero-device branch renders the button INSTEAD of the badge.
    expect(screen.queryByTestId('kds-device-status-toggle')).toBeNull();
  });

  it('counts connected devices and reflects a stale board', async () => {
    vi.mocked(listKdsDevicesScoped).mockResolvedValue([
      device({ id: 'a', name: 'Grill', connection_status: 'connected' }),
      device({ id: 'b', name: 'Fry', connection_status: 'connected' }),
      device({ id: 'c', name: 'Bar', connection_status: 'disconnected' }),
    ]);
    renderIndicator();

    const toggle = await screen.findByTestId('kds-device-status-toggle');
    expect(toggle).toHaveTextContent('2/3');
    expect(toggle.className).toContain('kds-device-status--stale');
    expect(toggle).toHaveAttribute('aria-label');
  });

  it('uses the disconnected modifier when nothing is connected', async () => {
    vi.mocked(listKdsDevicesScoped).mockResolvedValue([
      device({ id: 'a', connection_status: 'disconnected' }),
    ]);
    renderIndicator();

    const toggle = await screen.findByTestId('kds-device-status-toggle');
    expect(toggle.className).toContain('kds-device-status--disconnected');
    expect(toggle).toHaveTextContent('0/1');
  });

  it('lists every device with its own status only while expanded', async () => {
    vi.mocked(listKdsDevicesScoped).mockResolvedValue([
      device({ id: 'a', name: 'Grill', connection_status: 'connected' }),
      device({ id: 'b', name: 'Bar', connection_status: 'disconnected' }),
    ]);
    renderIndicator();

    const toggle = await screen.findByTestId('kds-device-status-toggle');
    expect(screen.queryByRole('list')).toBeNull();
    expect(toggle).toHaveAttribute('aria-expanded', 'false');

    act(() => { toggle.click(); });

    const list = screen.getByRole('list');
    const items = screen.getAllByRole('listitem');
    expect(items).toHaveLength(2);
    expect(list).toHaveTextContent('Grill');
    expect(list).toHaveTextContent('Bar');
    expect(items[0]!.className).toContain('kds-device-status--connected');
    expect(items[1]!.className).toContain('kds-device-status--disconnected');
    expect(toggle).toHaveAttribute('aria-expanded', 'true');

    act(() => { toggle.click(); });
    expect(screen.queryByRole('list')).toBeNull();
  });

  it('closes the dropdown before handing control to enrollment', async () => {
    const onEnrollDevice = vi.fn();
    vi.mocked(listKdsDevicesScoped).mockResolvedValue([device({ id: 'a' })]);
    renderIndicator({ onEnrollDevice });

    const toggle = await screen.findByTestId('kds-device-status-toggle');
    act(() => { toggle.click(); });
    const enroll = screen.getByTestId('kds-device-status-enroll');

    act(() => { enroll.click(); });

    expect(onEnrollDevice).toHaveBeenCalledTimes(1);
    // The dropdown must not stay open behind the modal the parent opens.
    expect(screen.queryByRole('list')).toBeNull();
  });

  it('issues no read without a session token', async () => {
    render(
      <LocalizationProvider l10n={l10n()}>
        <KdsDeviceStatusIndicator sessionToken="" />
      </LocalizationProvider>,
    );
    // Give the mount effect room to fire; the guard is its first line.
    await act(async () => { await Promise.resolve(); });
    expect(listKdsDevicesScoped).not.toHaveBeenCalled();
  });

  it('treats a non-array answer as an empty board', async () => {
    vi.mocked(listKdsDevicesScoped).mockResolvedValue(
      { devices: [] } as unknown as KdsDevice[],
    );
    const onEnrollDevice = vi.fn();
    renderIndicator({ onEnrollDevice });

    // A shell that answers an object instead of a list must not crash the pill;
    // it reads as zero devices, which is what offers enrollment.
    expect(await screen.findByTestId('kds-device-status-enroll')).toBeInTheDocument();
  });

  it('stays silent when the read is refused', async () => {
    vi.mocked(listKdsDevicesScoped).mockRejectedValue(new Error('offline'));
    const { container } = renderIndicator();

    await act(async () => { await Promise.resolve(); });
    await waitFor(() => {
      expect(listKdsDevicesScoped).toHaveBeenCalled();
    });
    // A refused read is a non-critical UI failure: nothing renders, nothing throws.
    expect(container).toBeEmptyDOMElement();
  });

  it('polls on its interval and stops when unmounted', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.mocked(listKdsDevicesScoped).mockResolvedValue([device({ id: 'a' })]);
    const view = renderIndicator({ pollIntervalMs: 5_000 });

    await waitFor(() => {
      expect(listKdsDevicesScoped).toHaveBeenCalledTimes(1);
    });

    await act(async () => {
      await vi.advanceTimersByTimeAsync(5_000);
    });
    expect(listKdsDevicesScoped).toHaveBeenCalledTimes(2);

    view.unmount();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(15_000);
    });
    // The interval is cleared on unmount: a dead pill must not keep polling.
    expect(listKdsDevicesScoped).toHaveBeenCalledTimes(2);
  });

  it('shows the empty count while the first read is still in flight', async () => {
    let release: (v: KdsDevice[]) => void = () => {};
    vi.mocked(listKdsDevicesScoped).mockReturnValue(
      new Promise<KdsDevice[]>((res) => { release = res; }),
    );
    renderIndicator();

    // `loading` suppresses the empty-board branch, so the badge paints 0/0 rather
    // than claiming the kitchen has no displays before the first answer lands.
    const toggle = await screen.findByTestId('kds-device-status-toggle');
    expect(toggle).toHaveTextContent('0/0');

    await act(async () => {
      release([device({ id: 'a', name: 'Grill' })]);
    });
    await waitFor(() => {
      expect(screen.getByTestId('kds-device-status-toggle')).toHaveTextContent('1/1');
    });
  });
});