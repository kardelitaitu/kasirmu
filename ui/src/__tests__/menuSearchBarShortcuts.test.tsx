// ── The header search field's two global shortcuts ──────────────────────
//
// MenuSearchBar owns the app's type-to-search and Ctrl+F behaviour: a keystroke
// ANYWHERE focuses the header field and injects the character, Escape clears it,
// and both stand down while an overlay owns the keyboard. The existing
// menuSearchNativeSetter.test.ts asserts the injection MECHANISM by reading the
// source, and MenuHeaderControls.a11y only renders the field, so none of these
// handlers had ever EXECUTED.
//
// The harness keeps the query in real state, so the injected keystroke is proven
// end to end: native setter -> input event -> React onChange -> re-render.

import { describe, it, expect, vi } from 'vitest';
import { useRef, useState } from 'react';
import { render, screen, fireEvent, act } from '@testing-library/react';
import { MenuSearchBar } from '@/features/restaurant/components/MenuSearchBar';

vi.mock('@fluent/react', () => ({
  useLocalization: () => ({ l10n: { getString: (id: string) => id } }),
}));

interface HarnessProps {
  initial?: string;
  menuOpen?: boolean;
  contextMenuOpen?: boolean;
  onChangeSpy?: (value: string) => void;
}

function Harness({ initial = '', menuOpen = false, contextMenuOpen = false, onChangeSpy }: HarnessProps) {
  const [value, setValue] = useState(initial);
  const contextMenuOpenRef = useRef(contextMenuOpen);
  const popoverRef = useRef<HTMLDivElement | null>(null);

  return (
    <div>
      <div ref={popoverRef} data-testid="popover">
        <button type="button">inside popover</button>
      </div>
      <MenuSearchBar
        value={value}
        onChange={(next) => {
          onChangeSpy?.(next);
          setValue(next);
        }}
        menuOpen={menuOpen}
        contextMenuOpenRef={contextMenuOpenRef}
        popoverRef={popoverRef}
      />
    </div>
  );
}

const input = () => document.querySelector('.restaurant-search-input') as HTMLInputElement;
const typeOnBody = (key: string, init: KeyboardEventInit = {}) =>
  act(() => {
    document.body.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init }));
  });

describe('MenuSearchBar — Ctrl+F (app-search) focuses the field', () => {
  it('focuses the field and never touches the query', () => {
    const spy = vi.fn();
    render(<Harness initial="nas" onChangeSpy={spy} />);
    expect(document.activeElement).not.toBe(input());

    act(() => {
      window.dispatchEvent(new Event('app-search'));
    });

    expect(document.activeElement).toBe(input());
    expect(spy).not.toHaveBeenCalled();
  });

  it('leaves focus alone while the hamburger popover is open', () => {
    render(<Harness menuOpen />);
    act(() => {
      window.dispatchEvent(new Event('app-search'));
    });
    expect(document.activeElement).not.toBe(input());
  });

  it('leaves focus alone while the product context menu is open', () => {
    render(<Harness contextMenuOpen />);
    act(() => {
      window.dispatchEvent(new Event('app-search'));
    });
    expect(document.activeElement).not.toBe(input());
  });

  it('leaves focus alone while any aria-modal dialog is open', () => {
    render(<Harness />);
    const dialog = document.createElement('div');
    dialog.setAttribute('aria-modal', 'true');
    document.body.appendChild(dialog);
    try {
      act(() => {
        window.dispatchEvent(new Event('app-search'));
      });
      expect(document.activeElement).not.toBe(input());
    } finally {
      dialog.remove();
    }
  });

  it('leaves focus alone while the operator is already inside the popover', () => {
    render(<Harness />);
    screen.getByText('inside popover').focus();
    act(() => {
      window.dispatchEvent(new Event('app-search'));
    });
    // The popover owns its own focus management: yanking focus back to the search
    // field would close the keyboard path the operator is already using.
    expect(document.activeElement).toBe(screen.getByText('inside popover'));
  });

  it('stops listening once unmounted', () => {
    const view = render(<Harness />);
    view.unmount();
    act(() => {
      window.dispatchEvent(new Event('app-search'));
    });
    expect(input()).toBeNull();
  });
});

describe('MenuSearchBar — Escape clears and blurs', () => {
  it('clears the query and hands focus back to the grid', () => {
    const spy = vi.fn();
    render(<Harness initial="nasi" onChangeSpy={spy} />);
    input().focus();

    typeOnBody('Escape');

    expect(spy).toHaveBeenLastCalledWith('');
    expect(document.activeElement).not.toBe(input());
  });

  it('does nothing while an overlay owns the keyboard', () => {
    const spy = vi.fn();
    render(<Harness initial="nasi" menuOpen onChangeSpy={spy} />);
    typeOnBody('Escape');
    expect(spy).not.toHaveBeenCalled();
    expect(input().value).toBe('nasi');
  });
});

describe('MenuSearchBar — type anywhere injects at the caret', () => {
  it('appends the character to the end of the query', () => {
    const spy = vi.fn();
    render(<Harness initial="nas" onChangeSpy={spy} />);

    typeOnBody('g');

    expect(input().value).toBe('nasg');
    expect(spy).toHaveBeenLastCalledWith('nasg');
    expect(document.activeElement).toBe(input());
  });

  it('inserts at the caret rather than appending', () => {
    render(<Harness initial="nas" />);
    input().focus();
    input().setSelectionRange(1, 1);

    typeOnBody('X');

    expect(input().value).toBe('nXas');
  });

  it('replaces the selected range', () => {
    render(<Harness initial="nasi goreng" />);
    input().focus();
    input().setSelectionRange(0, 4);

    typeOnBody('m');

    expect(input().value).toBe('m goreng');
  });

  it('ignores modifiers, multi-character keys and the Shift chords', () => {
    const spy = vi.fn();
    render(<Harness initial="nas" onChangeSpy={spy} />);

    typeOnBody('a', { ctrlKey: true });
    typeOnBody('a', { metaKey: true });
    typeOnBody('a', { altKey: true });
    typeOnBody('Tab');
    typeOnBody('Enter');
    typeOnBody('K', { shiftKey: true });

    expect(spy).not.toHaveBeenCalled();
    expect(input().value).toBe('nas');
  });

  it('leaves other fields alone', () => {
    render(
      <div>
        <Harness initial="" />
        <textarea data-testid="notes" />
        <select data-testid="pick">
          <option value="a">a</option>
        </select>
      </div>,
    );
    const notes = screen.getByTestId('notes');
    notes.focus();
    act(() => {
      notes.dispatchEvent(new KeyboardEvent('keydown', { key: 'z', bubbles: true, cancelable: true }));
    });
    expect((notes as unknown as HTMLTextAreaElement).value).toBe('');
    expect(input().value).toBe('');

    const pick = screen.getByTestId('pick');
    act(() => {
      pick.dispatchEvent(new KeyboardEvent('keydown', { key: 'z', bubbles: true, cancelable: true }));
    });
    expect(input().value).toBe('');
  });

  it('keeps out of the way while the hamburger popover is open', () => {
    const spy = vi.fn();
    render(<Harness menuOpen onChangeSpy={spy} />);
    typeOnBody('g');
    expect(spy).not.toHaveBeenCalled();
  });

  it('prevents the default so the keystroke is not typed twice', () => {
    render(<Harness initial="" />);
    let prevented = false;
    act(() => {
      const ev = new KeyboardEvent('keydown', { key: 'g', bubbles: true, cancelable: true });
      document.body.dispatchEvent(ev);
      prevented = ev.defaultPrevented;
    });
    expect(prevented).toBe(true);
  });
});

describe('MenuSearchBar — the clear button', () => {
  it('appears only with a query and clears it', () => {
    render(<Harness initial="" />);
    expect(screen.queryByLabelText('restaurant-search-clear-aria')).toBeNull();

    fireEvent.change(input(), { target: { value: 'nasi' } });
    const clear = screen.getByLabelText('restaurant-search-clear-aria');
    expect(input().value).toBe('nasi');

    fireEvent.click(clear);
    expect(input().value).toBe('');
    expect(screen.queryByLabelText('restaurant-search-clear-aria')).toBeNull();
  });

  it('forwards every keystroke in the field itself', () => {
    const spy = vi.fn();
    render(<Harness initial="" onChangeSpy={spy} />);
    fireEvent.change(input(), { target: { value: 'es teh' } });
    expect(spy).toHaveBeenLastCalledWith('es teh');
  });
});
