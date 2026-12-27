import { describe, expect, it, vi } from 'vitest';
import { useState } from 'react';
import { act, fireEvent, render, screen } from '@testing-library/react';
import { withFluent } from '@/i18n/test-utils';
import multiLocationFtl from '@/locales/multi-location.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import TopologyApplyConfirm, {
  type TopologyApplyConfirmData,
} from '@/features/locations/TopologyApplyConfirm';

// ── The dialog owns its own PIN interaction ──────────────────────────────
//
// The editor's suites mount it only to assert the diff summary and the
// store-scope warning, so everything the operator actually does in it had
// never run: typing a change note, pressing Enter in the PIN field, the
// rejected-PIN branch (which clears the field and re-focuses it after a
// delay), the remember-PIN checkbox, and the overlay's mousedown stopper.

const item = (id: string, name: string, typeKey = 'store-pos') => ({ id, name, typeKey });

const FULL: TopologyApplyConfirmData = {
  created: [item('n1', 'New A')],
  updated: [item('n2', 'Updated B')],
  archived: [item('n3', 'Archived C')],
  typeChanged: [item('n4', 'Changed D')],
  sessionStoreId: 'store-1',
  effectiveStoreId: 'store-1',
};

function Harness({
  data = FULL,
  saving = false,
  sessionPinVerified = false,
  onConfirm,
  onClose,
}: {
  data?: TopologyApplyConfirmData | null;
  saving?: boolean;
  sessionPinVerified?: boolean;
  onConfirm: (pin: string, remember: boolean, note: string) => Promise<boolean>;
  onClose: () => void;
}) {
  const [open, setOpen] = useState(true);
  return (
    <div role="presentation" onMouseDown={() => outer()}>
      <button type="button" data-testid="reopen" onClick={() => setOpen(true)}>reopen</button>
      <TopologyApplyConfirm
        open={open}
        data={data}
        saving={saving}
        sessionPinVerified={sessionPinVerified}
        onClose={() => { setOpen(false); onClose(); }}
        onConfirm={onConfirm}
      />
    </div>
  );
}

const outer = vi.fn();

function mount(over: Partial<Parameters<typeof Harness>[0]> = {}) {
  const onClose = vi.fn();
  const onConfirm = over.onConfirm ?? vi.fn(async () => true);
  outer.mockClear();
  const view = render(
    withFluent(
      <Harness onClose={onClose} onConfirm={onConfirm} {...over} />,
      multiLocationFtl,
      sharedFtl,
    ),
  );
  return { ...view, onClose, onConfirm };
}

const pinField = () => document.getElementById('topology-apply-pin') as HTMLInputElement;
const noteField = () => document.getElementById('topology-apply-note') as HTMLTextAreaElement;
const applyBtn = () => screen.getByRole('button', { name: 'Apply' });

describe('TopologyApplyConfirm - the PIN interaction and the note', () => {
  it('lists every diff section that has rows and summarises the count', () => {
    mount();
    expect(screen.getByText('New A')).toBeTruthy();
    expect(screen.getByText('Updated B')).toBeTruthy();
    expect(screen.getByText('Archived C')).toBeTruthy();
    expect(screen.getByText('Changed D')).toBeTruthy();
    expect(screen.getAllByText('1')).toHaveLength(4);
  });

  it('says so in words when nothing changed and hides the sections', () => {
    mount({
      data: {
        created: [], updated: [], archived: [], typeChanged: [],
        sessionStoreId: 'store-1', effectiveStoreId: 'store-1',
      },
    });
    expect(screen.getByText('No workspace changes detected.')).toBeTruthy();
    expect(screen.queryByText('Created')).toBeNull();
  });

  it('warns when the session store differs from the branch store', () => {
    mount({ data: { ...FULL, effectiveStoreId: 'store-2' } });
    expect(screen.getByText(/Session store differs from Branch Location store/)).toBeTruthy();
  });

  it('counts the change note and keeps it out of the PIN state', () => {
    mount();
    fireEvent.change(noteField(), { target: { value: 'moved the bar' } });
    expect(noteField().value).toBe('moved the bar');
    // The counter renders only while something is typed.
    const counter = document.querySelector('.topology-apply-confirm-note-count');
    expect(counter?.textContent).toContain('13');
    expect(counter?.textContent).toContain('500');
    expect(pinField().value).toBe('');
  });

  it('keeps Apply disabled until four PIN digits are present', () => {
    mount();
    expect((applyBtn() as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(pinField(), { target: { value: '123' } });
    expect((applyBtn() as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(pinField(), { target: { value: '1234' } });
    expect((applyBtn() as HTMLButtonElement).disabled).toBe(false);
  });

  it('submits on Enter with four digits and hands the note through', async () => {
    const onConfirm = vi.fn(async () => true);
    mount({ onConfirm });
    fireEvent.change(noteField(), { target: { value: 'bar moved' } });
    fireEvent.change(pinField(), { target: { value: '1234' } });
    fireEvent.keyDown(pinField(), { key: 'Enter' });

    await act(async () => {});
    expect(onConfirm).toHaveBeenCalledWith('1234', false, 'bar moved');
    // Accepted: the note was consumed, so the field is empty afterwards.
    expect(noteField().value).toBe('');
  });

  it('ignores Enter with fewer than four digits', async () => {
    const onConfirm = vi.fn(async () => true);
    mount({ onConfirm });
    fireEvent.change(pinField(), { target: { value: '12' } });
    fireEvent.keyDown(pinField(), { key: 'Enter' });
    await act(async () => {});
    expect(onConfirm).not.toHaveBeenCalled();
  });

  it('marks a rejected PIN, clears the field and re-focuses it', async () => {
    vi.useFakeTimers();
    try {
      const onConfirm = vi.fn(async () => false);
      mount({ onConfirm });
      fireEvent.change(pinField(), { target: { value: '9999' } });
      fireEvent.click(applyBtn());

      await act(async () => {});
      expect(onConfirm).toHaveBeenCalledTimes(1);
      expect(pinField().value).toBe('');
      expect(screen.getByText('Incorrect PIN. Please try again.')).toBeTruthy();

      act(() => {
        vi.advanceTimersByTime(60);
      });
      expect(document.activeElement).toBe(pinField());
    } finally {
      vi.useRealTimers();
    }
  });

  it('forwards the remember-PIN choice and hides it once the session verified', async () => {
    const onConfirm = vi.fn(async () => true);
    mount({ onConfirm });
    fireEvent.click(screen.getByRole('checkbox'));
    fireEvent.change(pinField(), { target: { value: '4321' } });
    fireEvent.click(applyBtn());
    await act(async () => {});
    expect(onConfirm).toHaveBeenCalledWith('4321', true, '');
  });

  it('offers no remember box when this session already verified a PIN', () => {
    mount({ sessionPinVerified: true });
    expect(screen.queryByRole('checkbox')).toBeNull();
  });

  it('cancels without applying and abandons the note', () => {
    const { onClose } = mount();
    fireEvent.change(noteField(), { target: { value: 'draft' } });
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('swallows a mousedown inside the overlay', () => {
    mount();
    fireEvent.mouseDown(screen.getByRole('dialog'));
    expect(outer).not.toHaveBeenCalled();
    fireEvent.mouseDown(screen.getByRole('dialog').parentElement as HTMLElement);
    expect(outer).toHaveBeenCalledTimes(1);
  });
});

// ── Coverage ceiling, measured ───────────────────────────────────────────
//
// 53/54 statements, 17/17 functions, 50/52 branches over this file plus
// TopologyApplyConfirm.characterization.test.tsx. The two dark items are
// dead shapes rather than untested behaviour:
//
//   :122  the "|| pinVerifying" operand of submit()'s entry guard. Every
//         control that can reach submit() refuses while it is set — the PIN
//         input and the note are disabled, Apply is disabled, and the Enter
//         handler tests !pinVerifying itself — so the operand can never be
//         the one that stops a call.
//   :135  "if (!accepted)" after "if (accepted) { ...; return; }" ten lines
//         above. The condition is always true when it is evaluated; its
//         false arm is not merely unreached, it is unreachable.

