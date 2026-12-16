import { Localized } from '@/components/Localized';
import { PIN_MIN_LENGTH, pinOutgrewExpectation } from '@/utils/pin-length';

/**
 * Props for {@link PinConfirmButton}.
 */
export interface PinConfirmButtonProps {
  /** Digits currently typed. */
  entered: number;
  /** Length this device last saw succeed for this user, or null if unknown. */
  expected: number | null;
  /** Submit the typed PIN. Called only when the button is enabled. */
  onSubmit: () => void;
  /** Surface-specific class so each pad keeps its own visual language. */
  className: string;
  /** Stable hook for tests; each surface has its own. */
  testId: string;
  /** Surface-specific busy/lock state. */
  disabled?: boolean;
}

/**
 * The explicit submit affordance for a PIN pad.
 *
 * Why this exists at all: a pad that only auto-submits has to guess when the PIN
 * is finished, and the guess is the bug this change fixes. Every pad therefore
 * keeps the button, and uses it as the path whenever the length is unknown —
 * the first sign-in for a user on this device, or after a PIN change.
 *
 * It goes inert in exactly two cases, both deliberate:
 * - fewer than `PIN_MIN_LENGTH` digits, so a trivially short PIN is never sent;
 * - more digits than the remembered length, which means the PIN was changed and
 *   the memo is stale. Refusing beats sending a length no success has validated.
 *   The button stays visible and disabled — a disappearing button reads as a bug.
 *   A rejection clears the remembered length, so this state is transient.
 *
 * Renders nothing when the field is empty: on every one of these surfaces an
 * empty PIN has no submit action, and an always-present disabled button is
 * noise on a touchscreen.
 */
export default function PinConfirmButton({
  entered,
  expected,
  onSubmit,
  className,
  testId,
  disabled = false,
}: PinConfirmButtonProps) {
  if (entered === 0) return null;
  const staleHint = pinOutgrewExpectation(entered, expected);
  const ready = entered >= PIN_MIN_LENGTH && !staleHint && !disabled;

  return (
    <button
      type="button"
      className={className}
      data-testid={testId}
      onClick={onSubmit}
      disabled={!ready}
    >
      <Localized id="pin-confirm">
        <span>Confirm</span>
      </Localized>
    </button>
  );
}
