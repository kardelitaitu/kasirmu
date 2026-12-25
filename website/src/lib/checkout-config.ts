/**
 * Build-time checkout availability checks, split from components/paddle.ts
 * so islands that only need to know whether checkout CAN open (the account
 * dashboard's render-time plan filter) do not statically import the whole
 * checkout SDK wrapper into their initial JS closure. The overlay itself
 * is dynamic-imported on subscribe click. paddle.ts re-exports these for
 * existing callers/tests.
 */

export const PADDLE_CLIENT_TOKEN = import.meta.env.PUBLIC_PADDLE_CLIENT_TOKEN as string | undefined;

/**
 * Only a real Paddle price id (`pri_` + 26 lowercase alphanumerics) can open
 * checkout. Everything else — `pri_placeholder_…`, a product id (`pro_…`)
 * pasted into the price field, a made-up variant id — is "no checkout": a
 * real client token + a non-price id would open the overlay and fail with a
 * Paddle error instead of the graceful unavailable/mailto path. Paddle is
 * not enabled yet (design phase), so today every pricing id lands here.
 */
export function isPlaceholderPriceId(priceId: string | undefined): boolean {
  return Boolean(priceId && !/^pri_[a-z0-9]{26}$/.test(priceId));
}

/** True when a client token is configured at build time (checkout can open). */
export function isPaddleConfigured(): boolean {
  return Boolean(PADDLE_CLIENT_TOKEN);
}
