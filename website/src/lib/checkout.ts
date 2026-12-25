/**
 * Single-flight gate for checkout creation (H1 lane B).
 *
 * CheckoutButton's busyRef guards one button, but a buyer intent can
 * reach the provider helpers through a second tier's button or the
 * account page while the first creation is still in flight — or while
 * its overlay is open and the first button has re-enabled behind it.
 * Each provider module owns one gate: concurrent calls join the
 * in-flight promise instead of creating a second snap token / Paddle
 * overlay. The gate releases when that promise settles; the helpers
 * settle it on overlay close (or creation failure), so a genuine retry
 * after close/failure creates fresh. Cross-tab duplication cannot be
 * gated here — that is licence-server idempotency's job.
 */
export interface SingleFlight {
  run: (fn: () => Promise<void>) => Promise<void>;
}

export function createSingleFlight(): SingleFlight {
  let inFlight: Promise<void> | null = null;
  return {
    run(fn) {
      if (inFlight) return inFlight;
      const pending = (async () => fn())();
      inFlight = pending;
      const clear = () => {
        if (inFlight === pending) inFlight = null;
      };
      pending.then(clear, clear);
      return pending;
    },
  };
}
