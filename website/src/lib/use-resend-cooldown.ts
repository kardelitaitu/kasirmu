import { useCallback, useEffect, useState } from 'react';

/**
 * The OTP resend cooldown, shared by the sign-in and signup forms.
 *
 * Both forms used to carry their own copy of this state/timer pair, so the
 * window length and tick behaviour could drift between the two code steps
 * a user moves between. The contract is the one they already shared:
 * `resendCooldown` is whole seconds remaining (0 = resend allowed), a send
 * starts a 120-second window, and the countdown ticks once a second from
 * the send timestamp rather than decrementing, so a throttled background
 * tab still lands on the right remaining time when it wakes.
 */
export function useResendCooldown(durationSeconds = 120): {
  resendCooldown: number;
  startResendCooldown: () => void;
} {
  const [otpSentAt, setOtpSentAt] = useState<number | null>(null);
  const [resendCooldown, setResendCooldown] = useState(0);

  useEffect(() => {
    if (!otpSentAt) return;
    const tick = () => {
      const elapsed = Math.floor((Date.now() - otpSentAt) / 1000);
      const remaining = Math.max(0, durationSeconds - elapsed);
      setResendCooldown(remaining);
      if (remaining <= 0) clearInterval(id);
    };
    tick();
    const id = setInterval(tick, 1000);
    return () => clearInterval(id);
  }, [otpSentAt, durationSeconds]);

  const startResendCooldown = useCallback(() => setOtpSentAt(Date.now()), []);

  return { resendCooldown, startResendCooldown };
}
