// ── FastPINOverlay — the pad's guards, its rate limiters, and its lockout ─────
//
// The two sibling suites cover the happy path (username step, dots, backspace,
// clear, keyboard digits). What they never drive is everything that happens
// AFTER a refusal: the backend retry window, the page-session limiter that sits
// above it, the pad's own behaviour while a lockout runs, and the close button
// that must not dismiss the overlay mid-verification.
//
// It also pins the fix that made the first of those reachable at all: the
// lockout hint used to be parsed out of the DISPLAY string, which
// plainErrorMessage had already replaced with a static fallback, so the client
// could never follow the server's cooldown.

import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { act } from "react";
import { render, screen, fireEvent, waitFor } from "@testing-library/react";
import FastPINOverlay from "@/components/FastPINOverlay";

// ── Mocks ───────────────────────────────────────────────────────────

const mockStaffLogin = vi.fn();
vi.mock("@/api/staff", () => ({
  staffLogin: (...args: unknown[]) => mockStaffLogin(...args),
}));

const mockSwapSession = vi.fn();
const mockSwapSessionToken = vi.fn();

const authValue = {
  session: {
    user_id: "user-current",
    display_name: "Alice",
    role_name: "cashier",
    role_id: "role-cashier",
  },
  loading: false,
  error: null,
  login: vi.fn(),
  logout: vi.fn(),
  clearError: vi.fn(),
  isManager: false,
  isOwner: false,
  swapSession: (...args: unknown[]) => mockSwapSession(...args),
};

vi.mock("@/contexts/AuthContext", () => ({
  useAuth: () => authValue,
  AuthProvider: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));

vi.mock("@/contexts/WorkspaceContext", () => ({
  useWorkspace: () => ({
    swapSessionToken: (...args: unknown[]) => mockSwapSessionToken(...args),
  }),
  useWorkspaceScope: () => ({
    storeId: "default",
    instanceId: "default-store-pos",
    typeKey: "store-pos",
  }),
  WorkspaceProvider: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));

vi.mock("@fluent/react", () => ({
  useLocalization: () => ({ l10n: { getString: (id: string) => id } }),
  Localized: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));

// ── Fixtures and helpers ────────────────────────────────────────────

const SUCCESS = {
  session: {
    user_id: "user-new",
    display_name: "Bob",
    role_name: "cashier",
    role_id: "role-cashier",
  },
  picker_ticket: null,
};

function dialog(): HTMLElement {
  return screen.getByRole("dialog");
}

function typeDigits(digits: string) {
  for (const digit of digits) fireEvent.click(screen.getByLabelText(digit));
}

function filled(): number {
  return document.querySelectorAll(".fastpin-pin-dot--filled").length;
}

function confirm(): void {
  fireEvent.click(screen.getByTestId("fastpin-confirm"));
}

// A refusal is settled only once the pad is usable again. Waiting for the
// mock to have been CALLED is not enough: that passes the moment staffLogin
// is invoked, while the overlay is still verifying -- the confirm button is
// replaced by the spinner and the typed PIN has not been cleared yet. Typing
// the next attempt in that window races the rejection (CI run 52041034064:
// getByTestId("fastpin-confirm") found only the Verifying spinner).
async function waitForPadReady(): Promise<void> {
  await waitFor(() => {
    expect(filled()).toBe(0);
    expect(screen.getByLabelText("1")).not.toBeDisabled();
  });
}

function lockoutBanner(): Element | null {
  return document.querySelector(".fastpin-rate-limit--lockout");
}

async function toPinStep(name = "cashier1") {
  fireEvent.change(screen.getByPlaceholderText("Username"), { target: { value: name } });
  fireEvent.click(screen.getByRole("button", { name: "Next" }));
  await waitFor(() => expect(document.querySelector(".fastpin-pin-dots")).not.toBeNull());
}

async function renderAtPin() {
  const onClose = vi.fn();
  render(<FastPINOverlay open onClose={onClose} />);
  await toPinStep();
  return onClose;
}

describe("FastPINOverlay — the pad after a refusal", () => {
  beforeEach(() => {
    mockStaffLogin.mockReset();
    mockSwapSession.mockClear();
    mockSwapSessionToken.mockClear();
    localStorage.clear();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("sends the typed PIN from the Confirm button and swaps the session", async () => {
    mockStaffLogin.mockResolvedValue(SUCCESS);
    const onClose = await renderAtPin();

    typeDigits("1234");
    expect(filled()).toBe(4);
    confirm();

    await waitFor(() =>
      expect(mockStaffLogin).toHaveBeenCalledWith({ username: "cashier1", pin: "1234" }),
    );
    await waitFor(() => expect(mockSwapSession).toHaveBeenCalled());
    await waitFor(() => expect(mockSwapSessionToken).toHaveBeenCalledWith("user-new", "role-cashier"));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
  });

  it("submits on Enter only once the PIN is long enough", async () => {
    mockStaffLogin.mockResolvedValue(SUCCESS);
    await renderAtPin();

    typeDigits("12");
    fireEvent.keyDown(dialog(), { key: "Enter" });
    expect(mockStaffLogin).not.toHaveBeenCalled();

    typeDigits("34");
    fireEvent.keyDown(dialog(), { key: "Enter" });
    await waitFor(() => expect(mockStaffLogin).toHaveBeenCalledTimes(1));
    expect(mockStaffLogin.mock.calls[0]?.[0]).toEqual({ username: "cashier1", pin: "1234" });
  });

  it("types a zero as the first digit", async () => {
    mockStaffLogin.mockResolvedValue(SUCCESS);
    await renderAtPin();

    typeDigits("0123");
    expect(filled()).toBe(4);
    confirm();

    await waitFor(() => expect(mockStaffLogin).toHaveBeenCalledTimes(1));
    expect(mockStaffLogin.mock.calls[0]?.[0]).toEqual({ username: "cashier1", pin: "0123" });
  });

  it("follows the server's retry window and freezes the pad while it runs", async () => {
    mockStaffLogin.mockRejectedValue(new Error("Too many attempts. Try again in 30s"));
    await renderAtPin();

    typeDigits("1111");
    confirm();

    await waitFor(() => expect(lockoutBanner()).not.toBeNull());
    // The operator sees the sanitized sentence, never the server's raw text.
    expect(document.body.textContent).not.toContain("Try again in 30s");
    expect(screen.getByLabelText("1")).toBeDisabled();

    // The pad also refuses the hardware keyboard while the window runs: the
    // keydown handler is not gated on the lock, the digit handlers are.
    fireEvent.keyDown(dialog(), { key: "5" });
    fireEvent.keyDown(dialog(), { key: "Backspace" });
    expect(filled()).toBe(0);
    expect(mockStaffLogin).toHaveBeenCalledTimes(1);
  });


  it("arms the same window from a plain-object rejection, not just an Error", async () => {
    // The bridge rejects with whatever the IPC layer serialised, and a plain object
    // carrying `message` is a shape the previous `err instanceof Error ? err.message : ''`
    // read dropped silently -- so a server-imposed window went unenforced. The read now
    // goes through rejectionText(), the shared normalizer ERR-10 points at.
    mockStaffLogin.mockRejectedValue({ message: "Too many attempts. Try again in 20s" });
    await renderAtPin();

    typeDigits("2222");
    confirm();

    await waitFor(() => expect(lockoutBanner()).not.toBeNull());
    expect(screen.getByLabelText("1")).toBeDisabled();
    expect(document.body.textContent).not.toContain("Try again in 20s");
  });
  it("releases the lockout when its window elapses", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    mockStaffLogin.mockRejectedValue(new Error("Too many attempts. Try again in 30s"));
    await renderAtPin();

    typeDigits("1111");
    confirm();
    await waitFor(() => expect(lockoutBanner()).not.toBeNull());

    await act(async () => {
      vi.advanceTimersByTime(30_000);
    });

    await waitFor(() => expect(lockoutBanner()).toBeNull());
    expect(screen.getByLabelText("1")).not.toBeDisabled();
  });

  it("clears a window that has already elapsed", async () => {
    mockStaffLogin.mockRejectedValue(new Error("Too many attempts. Try again in 0s"));
    await renderAtPin();

    typeDigits("1111");
    confirm();
    await waitFor(() => expect(mockStaffLogin).toHaveBeenCalledTimes(1));

    await act(async () => {});
    // A zero-second window must leave the pad usable rather than parked on a
    // timer that can never fire.
    expect(lockoutBanner()).toBeNull();
    expect(screen.getByLabelText("1")).not.toBeDisabled();
  });

  it("cannot be dismissed by its backdrop while a verification is in flight", async () => {
    const held: { release: ((value: unknown) => void) | null } = { release: null };
    mockStaffLogin.mockReturnValue(
      new Promise((resolve) => {
        held.release = resolve;
      }),
    );
    const onClose = await renderAtPin();

    typeDigits("1234");
    confirm();
    await waitFor(() => expect(mockStaffLogin).toHaveBeenCalledTimes(1));

    fireEvent.click(document.querySelector(".fastpin-overlay") as HTMLElement);
    // The exit animation is 300ms: long enough that a wrongly accepted close
    // would have landed by now.
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 400));
    });
    expect(onClose).not.toHaveBeenCalled();

    await act(async () => {
      held.release?.(SUCCESS);
    });
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });

  it("caps the pad at eight digits", async () => {
    mockStaffLogin.mockResolvedValue(SUCCESS);
    await renderAtPin();

    typeDigits("123456789");
    // The ninth digit is refused rather than growing a PIN the backend would
    // never accept; the pad stays at the documented maximum.
    expect(filled()).toBe(8);
    confirm();
    await waitFor(() => expect(mockStaffLogin).toHaveBeenCalledTimes(1));
    expect(mockStaffLogin.mock.calls[0]?.[0]).toEqual({ username: "cashier1", pin: "12345678" });
  });

  it("waits out the minimum interval between two attempts", async () => {
    mockStaffLogin
      .mockRejectedValueOnce(new Error("PIN verification failed"))
      .mockResolvedValue(SUCCESS);
    await renderAtPin();

    typeDigits("1111");
    confirm();
    await waitFor(() => expect(mockStaffLogin).toHaveBeenCalledTimes(1));
    await waitForPadReady();

    // Typed again immediately: the second call is delayed to 500ms after the
    // first rather than opening a second round trip straight away.
    typeDigits("1234");
    confirm();
    await waitFor(() => expect(mockStaffLogin).toHaveBeenCalledTimes(2), { timeout: 4000 });
    expect(mockStaffLogin.mock.calls[1]?.[0]).toEqual({ username: "cashier1", pin: "1234" });
  });

  // Last on purpose: the page-session limiter is MODULE state, so this case
  // must own the ledger it spends. It first jumps past the window to drop
  // whatever earlier cases recorded.
  it("refuses once the page session has spent its attempt budget, and forgets old attempts", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    mockStaffLogin.mockRejectedValue(new Error("PIN verification failed"));
    await renderAtPin();

    // Drop the timestamps earlier cases recorded in this module.
    await act(async () => {
      vi.advanceTimersByTime(6 * 60 * 1000);
    });

    for (let attempt = 1; attempt <= 15; attempt += 1) {
      await act(async () => {
        vi.advanceTimersByTime(1000);
      });
      typeDigits("1111");
      confirm();
      await waitFor(() => expect(mockStaffLogin).toHaveBeenCalledTimes(attempt));
      await waitForPadReady();
    }

    // The sixteenth attempt of the window never reaches the bridge.
    typeDigits("1111");
    confirm();
    await waitFor(() => expect(document.body.textContent).toContain("staff-login-lockout"));
    expect(mockStaffLogin).toHaveBeenCalledTimes(15);

    // Five minutes on, the ledger has forgotten the burst and the pad may ask
    // again: a limiter that never expires would strand the terminal.
    await act(async () => {
      vi.advanceTimersByTime(6 * 60 * 1000);
    });
    typeDigits("1111");
    confirm();
    await waitFor(() => expect(mockStaffLogin).toHaveBeenCalledTimes(16));
  });
});
