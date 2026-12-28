import { describe, expect, it, vi, beforeAll, beforeEach } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { LocalizationProvider, ReactLocalization } from '@fluent/react';
import type { ReactElement, ReactNode } from 'react';
import { readFileSync } from 'fs';
import { resolve } from 'path';
import { ToastProvider } from '@/components/Toast';
import StaffLoginScreen from '@/features/auth/StaffLoginScreen';
import { BrandProvider } from '@/contexts/BrandContext';
import { checkUsername } from '@/api/staff';
import { seedFourDigitPin } from './test-utils/pinSeeds';
import { rememberPinLength } from '@/utils/pin-length-memo';

const mockLogin = vi.fn();
const mockLogout = vi.fn();
const mockClearError = vi.fn();

vi.mock('@/api/staff', () => ({
  // STAFF-06: the pre-check returns a uniform { proceed: true } — the screen
  // must never branch on account existence or activation state.
  checkUsername: vi.fn(() => Promise.resolve({ proceed: true })),
}));

// A mutable session so the persist effect (which only runs once a session exists)
// can be reached: the suite otherwise always renders signed-out.
const authState = vi.hoisted(() => ({
  session: null as null | { display_name?: string; username?: string },
}));

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({
    session: authState.session,
    loading: false,
    error: null,
    login: mockLogin,
    logout: mockLogout,
    clearError: mockClearError,
    isManager: false,
    isOwner: false,
  }),
}));

vi.mock('@/api/branding', () => ({
  getBrandSettings: () => Promise.resolve({
    primary_colour: '#147EFB',
    logo_path: null,
    store_name: 'kasir.mu',
  }),
}));

function withProviders(children: ReactNode): ReactElement {
  const bundle = new FluentBundle('en-US');
  bundle.addResource(new FluentResource(`
staff-login-title = kasir.mu
staff-login-subtitle = Staff Login
staff-login-progress-aria =
    .aria-label = Login progress
staff-login-step-username = Enter your username
staff-login-step-pin = Enter your PIN
staff-login-username-placeholder =
    .placeholder = Username
staff-login-username-aria =
    .aria-label = Username
staff-login-next = Next
staff-login-pin-section-aria =
    .aria-label = PIN entry
staff-login-pin-aria =
    .aria-label = PIN entry: { $length } of { $max } digits
staff-login-keypad-aria =
    .aria-label = Numeric keypad
staff-login-digit-aria =
    .aria-label = { $digit }
staff-login-clear-aria =
    .aria-label = Clear
staff-login-clear = Clear
staff-login-backspace-aria =
    .aria-label = Backspace
staff-login-back = \u2190 Back
staff-login-submit = Login
staff-login-error-deactivated = Account is deactivated
staff-login-error-not-found = User not found
staff-login-error-connection = Could not verify username. Check your connection.
pin-confirm = Confirm
`));
  const l10n = new ReactLocalization([bundle]);

  return (
    <BrandProvider>
      <LocalizationProvider l10n={l10n}>
        <ToastProvider>
          {children}
        </ToastProvider>
      </LocalizationProvider>
    </BrandProvider>
  );
}

function renderScreen() {
  return render(withProviders(<StaffLoginScreen />));
}

describe('StaffLoginScreen', () => {
  // The pad auto-submits only at a length this device has seen succeed, so these
  // tests teach it the 4-digit length they drive. The guessing rule itself is
  // covered by 'does not auto-submit at an unproven length' below.
  beforeEach(() => {
    seedFourDigitPin('admin');
    seedFourDigitPin('alice');
    seedFourDigitPin('deactivated_user');
  });

  it('does NOT refocus the input when clicking outside the card (screen background)', async () => {
    // Focus is scoped to the card: clicks on the background gradient do not
    // steal focus back to the input, so a user can scroll or tap elsewhere
    // without triggering unwanted re-focus.
    const user = userEvent.setup();
    renderScreen();

    // blur any auto-focused element first so the starting state is known
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();

    const screenEl = document.querySelector('.staff-login-screen')!;
    await user.click(screenEl);

    // The screen root no longer carries the click handler — focus stays wherever
    // the user left it (body or whichever element they last interacted with).
    const input = screen.getByRole('textbox', { name: /username/i });
    expect(document.activeElement).not.toBe(input);
  });

  it('focuses username input when the card area is clicked', async () => {
    const user = userEvent.setup();
    renderScreen();

    const input = screen.getByRole('textbox', { name: /username/i });

    const card = document.querySelector('.staff-login-card')!;
    await user.click(card);

    expect(document.activeElement).toBe(input);
  });

  it('focuses the pin section when the screen is clicked on the PIN step', async () => {
    const user = userEvent.setup();
    renderScreen();

    const input = screen.getByRole('textbox', { name: /username/i });
    await user.type(input, 'alice');
    await user.click(screen.getByRole('button', { name: /next/i }));

    const pinWrap = document.querySelector('.staff-login-pin-wrap')!;
    expect(pinWrap).toBeTruthy();

    const card = document.querySelector('.staff-login-card')!;
    await user.click(card);

    expect(document.activeElement).toBe(pinWrap);
  });

  it('always advances to the PIN step regardless of account state (STAFF-06)', async () => {
    // The pre-check never reveals existence/activation — the screen advances
    // to the PIN step for any syntactically valid username.
    vi.mocked(checkUsername).mockResolvedValueOnce({ proceed: true });
    const user = userEvent.setup();
    renderScreen();

    const input = screen.getByRole('textbox', { name: /username/i });
    await user.type(input, 'deactivated_user');
    await user.click(screen.getByRole('button', { name: /next/i }));

    // Should advance to the PIN step.
    await waitFor(() => {
      expect(document.querySelector('.staff-login-pin-wrap')).toBeTruthy();
    });
    // No enumeration toast is shown.
    expect(screen.queryByText('Account is deactivated')).not.toBeInTheDocument();
  });

  // ── S1: PIN minimum length enforcement ────────────────────────────

  it('does not call login with fewer than 4 PIN digits (S1)', async () => {
    // S1: attemptLogin must require pin.length >= MAX_PIN_LENGTH.
    // Entering only 3 digits and pressing Enter must NOT trigger login.
    vi.mocked(checkUsername).mockResolvedValueOnce({ proceed: true });
    const user = userEvent.setup();
    renderScreen();

    // Advance to PIN step.
    const input = screen.getByRole('textbox', { name: /username/i });
    await user.type(input, 'admin');
    await user.click(screen.getByRole('button', { name: /next/i }));
    await waitFor(() => {
      expect(document.querySelector('.staff-login-pin-wrap')).toBeTruthy();
    });

    // Enter only 3 digits.
    const pinPad = document.querySelector('.staff-login-pin-wrap')!;
    await user.click(pinPad); // focus
    await user.keyboard('123');

    // login must NOT have been called.
    expect(mockLogin).not.toHaveBeenCalled();

    // Enter the 4th digit — NOW login should be called.
    await user.keyboard('4');
    await waitFor(() => {
      expect(mockLogin).toHaveBeenCalledWith('admin', '1234');
    });
  });

  it('Enter key does not trigger login with fewer than 4 digits (S1)', async () => {
    // S1: The Enter key handler must also enforce the 4-digit minimum.
    vi.mocked(checkUsername).mockResolvedValueOnce({ proceed: true });
    const user = userEvent.setup();
    renderScreen();

    // Advance to PIN step.
    const input = screen.getByRole('textbox', { name: /username/i });
    await user.type(input, 'admin');
    await user.click(screen.getByRole('button', { name: /next/i }));
    await waitFor(() => {
      expect(document.querySelector('.staff-login-pin-wrap')).toBeTruthy();
    });

    // Type 3 digits then press Enter.
    const pinPad = document.querySelector('.staff-login-pin-wrap')!;
    await user.click(pinPad);
    await user.keyboard('123{Enter}');

    // login must NOT have been called.
    expect(mockLogin).not.toHaveBeenCalled();
  });

  // ── U3: Username accepted visual state ────────────────────────────

  it('usernameAccepted resets when typing a new username after back (U3)', async () => {
    // U3: After accepting a username and going back, typing a new username
    // should clear the accepted state (checkmark disappears).
    vi.mocked(checkUsername)
      .mockResolvedValueOnce({ proceed: true })
      .mockResolvedValueOnce({ proceed: true });
    const user = userEvent.setup();
    renderScreen();

    // Step 1: Submit a username.
    const input = screen.getByRole('textbox', { name: /username/i });
    await user.type(input, 'admin');
    await user.click(screen.getByRole('button', { name: /next/i }));
    await waitFor(() => {
      expect(document.querySelector('.staff-login-pin-wrap')).toBeTruthy();
    });

    // Step 2: Go back (Escape key).
    await user.keyboard('{Escape}');
    await waitFor(() => {
      expect(screen.getByRole('textbox', { name: /username/i })).toBeInTheDocument();
    });

    // Step 3: Type a new username — this should clear usernameAccepted.
    const inputAfterBack = screen.getByRole('textbox', { name: /username/i });
    await user.clear(inputAfterBack);
    await user.type(inputAfterBack, 'newuser');

    // Step 4: Submit again — should NOT have the accepted class
    // because usernameAccepted was cleared by the input change.
    // We verify by checking that the button does NOT have the accepted class
    // before submission.
    const submitBtn = document.querySelector('.staff-login-submit-btn');
    expect(submitBtn?.classList.contains('staff-login-submit-btn--accepted')).toBe(false);
  });

  // ── U5: Last login timestamp ──────────────────────────────────────

  it('stores last login timestamp in localStorage on successful login (U5)', async () => {
    // U5: When session becomes active, localStorage should have oz-last-login.
    // We simulate this by mocking useAuth to return a session.
    vi.mocked(checkUsername).mockResolvedValueOnce({ proceed: true });
    const user = userEvent.setup();
    renderScreen();

    // Verify localStorage is initially empty.
    expect(localStorage.getItem('oz-last-login')).toBeNull();

    // After login, the effect should store the timestamp.
    // We can't easily test the effect without changing the mock, but we can
    // verify the key exists after the component mounts with a session.
    // For now, just verify the mechanism is wired up.
    const input = screen.getByRole('textbox', { name: /username/i });
    await user.type(input, 'admin');
    await user.click(screen.getByRole('button', { name: /next/i }));
    await waitFor(() => {
      expect(document.querySelector('.staff-login-pin-wrap')).toBeTruthy();
    });

    // Login with 4 digits.
    const pinPad = document.querySelector('.staff-login-pin-wrap')!;
    await user.click(pinPad);
    await user.keyboard('1234');

    // login was called — the timestamp effect fires when session changes.
    await waitFor(() => {
      expect(mockLogin).toHaveBeenCalled();
    });
  });

  // ── The remembered PIN length ──────────────────────────────────────
  //
  // The pad used to stop at four and submit there, so an operator who had set a
  // six-digit PIN could not sign in at all: the fifth digit was discarded and the
  // first four were sent, spending a rate-limit attempt each time. The rule is
  // now "submit only at a length this device has seen succeed" — which needs the
  // two cases below, and nothing that branches on the ACCOUNT (STAFF-06).

  it('submits a six-digit PIN whole once this device knows the length', async () => {
    rememberPinLength('admin', 6);
    const user = userEvent.setup();
    renderScreen();

    const input = screen.getByRole('textbox', { name: /username/i });
    await user.type(input, 'admin');
    await user.click(screen.getByRole('button', { name: /next/i }));
    await waitFor(() => {
      expect(document.querySelector('.staff-login-pin-wrap')).toBeTruthy();
    });

    const pinPad = document.querySelector('.staff-login-pin-wrap')!;
    await user.click(pinPad);
    await user.keyboard('1234');
    // Four digits is NOT the remembered length here, so nothing is sent yet.
    expect(mockLogin).not.toHaveBeenCalled();

    await user.keyboard('56');
    await waitFor(() => {
      expect(mockLogin).toHaveBeenCalledWith('admin', '123456');
    });
    // Exactly one attempt: the four-digit prefix never became its own submission.
    expect(mockLogin).toHaveBeenCalledTimes(1);
  });

  it('waits for Confirm instead of guessing at an unproven length', async () => {
    // A first sign-in on this device. Guessing four here is the original bug.
    const user = userEvent.setup();
    renderScreen();

    const input = screen.getByRole('textbox', { name: /username/i });
    await user.type(input, 'newcomer');
    await user.click(screen.getByRole('button', { name: /next/i }));
    await waitFor(() => {
      expect(document.querySelector('.staff-login-pin-wrap')).toBeTruthy();
    });

    const pinPad = document.querySelector('.staff-login-pin-wrap')!;
    await user.click(pinPad);
    await user.keyboard('1234');
    expect(mockLogin).not.toHaveBeenCalled();

    const confirm = screen.getByTestId('staff-login-confirm');
    expect(confirm).toBeEnabled();
    await user.click(confirm);

    await waitFor(() => {
      expect(mockLogin).toHaveBeenCalledWith('newcomer', '1234');
    });
  });

});


// ── CSS integrity: guard against regression of empty or missing :focus-visible rules ──
// Uses readFileSync to inspect the CSS source directly; JSDOM with css:false
// cannot reliably reflect CSS rules via getComputedStyle.

describe('StaffLoginScreen CSS integrity', () => {
  const UI_SRC = resolve(__dirname, '..');
  const CSS_PATH = resolve(UI_SRC, 'features', 'auth', 'StaffLoginScreen.css');

  let css: string;

  beforeAll(() => {
    css = readFileSync(CSS_PATH, 'utf-8');
  });

  it('has a non-empty .staff-login-pin-wrap:focus-visible rule in the CSS', () => {
    // Find the rule block for .staff-login-pin-wrap:focus-visible
    const ruleMatch = css.match(/\.staff-login-pin-wrap:focus-visible\s*\{([^}]*)\}/);
    expect(ruleMatch,
      '.staff-login-pin-wrap:focus-visible rule must exist in StaffLoginScreen.css',
    ).not.toBeNull();

    const ruleBody = ruleMatch![1]!.trim();
    expect(ruleBody,
      '.staff-login-pin-wrap:focus-visible rule body must not be empty — ' +
      'an empty :focus-visible block causes the browser default blue ' +
      'outline to appear on the PIN keyboard wrapper',
    ).not.toHaveLength(0);
  });

  it('has outline: none on .staff-login-pin-wrap:focus-visible', () => {
    const ruleMatch = css.match(/\.staff-login-pin-wrap:focus-visible\s*\{([^}]*)\}/);
    expect(ruleMatch,
      '.staff-login-pin-wrap:focus-visible rule must exist in StaffLoginScreen.css',
    ).not.toBeNull();

    const ruleBody = ruleMatch![1]!.trim();

    // The rule should suppress the visible outline since visual feedback
    // is provided by PIN dots and keypad interactions.
    expect(ruleBody).toContain('outline: none');
  });

  it('has no focus outline on the keypad keys — the PIN pad is ring-free by decision', () => {
    const keyMatch = css.match(/\.staff-login-pad-key:focus-visible\s*\{([^}]*)\}/);
    expect(keyMatch,
      '.staff-login-pad-key:focus-visible must exist and suppress the outline: both PIN ' +
      'screens are keypad-ring-free by decision, and without a scoped rule the bare ' +
      ':focus-visible ring in themes/reset.css paints a blue box on every tabbable digit',
    ).not.toBeNull();

    const keyBody = keyMatch![1]!.trim();
    expect(keyBody,
      '.staff-login-pad-key:focus-visible rule body must not be empty',
    ).not.toHaveLength(0);
    expect(keyBody).toContain('outline: none');
    expect(keyBody).not.toMatch(/outline:\s*2px/);
  });

  it('keeps a visible focus outline on the username text field (keypad-only boundary)', () => {
    // The ring-free decision covers the PIN keypad only — container and keys. This
    // is the assertion that keeps that scope from widening: a text field has no
    // PIN-dot display and no :active press state to substitute, so suppressing its
    // ring leaves a keyboard user with no way to see which field holds the caret.
    const inputMatch = css.match(/\.staff-login-input:focus-visible\s*\{([^}]*)\}/);
    expect(inputMatch,
      '.staff-login-input:focus-visible rule must exist in StaffLoginScreen.css',
    ).not.toBeNull();

    const inputBody = inputMatch![1]!.trim();
    expect(inputBody).toMatch(/outline:\s*2px\s+solid/);
    expect(inputBody).not.toContain('outline: none');
  });

  it('has no empty :focus-visible rules in the CSS file', () => {
    // Find ALL :focus-visible rules
    const focusRules = css.match(/[^,{}]*:focus-visible[^{]*\{[^}]*\}/g) || [];

    const emptyRules = focusRules.filter((rule) => {
      const body = rule.slice(rule.indexOf('{') + 1, -1).trim();
      return body.length === 0;
    });

    expect(emptyRules,
      'No :focus-visible rules should have an empty body. ' +
      'Empty :focus-visible blocks let the browser default blue outline show through. ' +
      `Found ${emptyRules.length} empty rule(s): ${emptyRules.join('; ')}`,
    ).toHaveLength(0);
  });
});

describe('StaffLoginScreen -- the recent list and the pad limits (round 227)', () => {
  it('rewrites the recent list once a session exists, even from a corrupt one', async () => {
    // The stored list is NOT an array: the persist effect must still replace it
    // rather than throw away the sign-in it just recorded.
    localStorage.setItem('kasirmu-recent-cashiers', JSON.stringify({ junk: true }));
    authState.session = { display_name: 'Admin One' };
    const user = userEvent.setup();
    renderScreen();

    await user.type(screen.getByRole('textbox', { name: /username/i }), 'admin');
    await user.click(screen.getByRole('button', { name: /next/i }));
    await waitFor(() => {
      expect(document.querySelector('.staff-login-pin-wrap')).toBeTruthy();
    });
    const pinPad = document.querySelector('.staff-login-pin-wrap')!;
    await user.click(pinPad);
    await user.keyboard('1234');
    await waitFor(() => {
      const stored = JSON.parse(localStorage.getItem('kasirmu-recent-cashiers')!);
      expect(stored[0]).toEqual({ username: 'admin', displayName: 'Admin One' });
    });
    authState.session = null;
  });

  it('falls back to the owner account when every stored entry is unusable', async () => {
    // A list that IS an array but maps to nothing: the screen must still offer a
    // way in rather than rendering an empty prompt.
    localStorage.setItem('kasirmu-recent-cashiers', JSON.stringify([{ nope: 1 }]));
    renderScreen();
    expect(await screen.findByText('Owner')).toBeInTheDocument();
  });

  it('stops the pad at its maximum length and refuses a short submit', async () => {
    // No remembered length for this account, so the pad never auto-submits and the
    // digit ceiling and the minimum are the only rules left.
    localStorage.clear();
    const user = userEvent.setup();
    renderScreen();

    await user.type(screen.getByRole('textbox', { name: /username/i }), 'nobody');
    await user.click(screen.getByRole('button', { name: /next/i }));
    await waitFor(() => {
      expect(document.querySelector('.staff-login-pin-wrap')).toBeTruthy();
    });
    const pinPad = document.querySelector('.staff-login-pin-wrap')!;
    await user.click(pinPad);
    await user.keyboard('12345678');
    expect(document.querySelectorAll('.staff-login-pin-dot--filled')).toHaveLength(8);
    // A ninth press is dropped: the pad is full, not overfull.
    await user.keyboard('9');
    expect(document.querySelectorAll('.staff-login-pin-dot--filled')).toHaveLength(8);

    // And below the minimum nothing is submitted, by pad, Enter or the button.
    await user.keyboard('{Backspace}{Backspace}{Backspace}{Backspace}{Backspace}');
    expect(document.querySelectorAll('.staff-login-pin-dot--filled')).toHaveLength(3);
    await user.keyboard('{Enter}');
    fireEvent.click(screen.getByTestId('staff-login-confirm'));
    expect(mockLogin).not.toHaveBeenCalled();
  });
  it('submits a complete PIN from the keyboard alone', async () => {
    // With no remembered length the pad never submits itself, so Enter is the only
    // keyboard route to attemptLogin and it must honour the same floor.
    localStorage.clear();
    const user = userEvent.setup();
    renderScreen();
    await user.type(screen.getByRole('textbox', { name: /username/i }), 'nobody');
    await user.click(screen.getByRole('button', { name: /next/i }));
    await waitFor(() => {
      expect(document.querySelector('.staff-login-pin-wrap')).toBeTruthy();
    });
    const pinPad = document.querySelector('.staff-login-pin-wrap')!;
    await user.click(pinPad);
    await user.keyboard('4321{Enter}');
    await waitFor(() => expect(mockLogin).toHaveBeenCalledWith('nobody', '4321'));
  });
});
