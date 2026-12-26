/// Gift card barcode format: GC-XXXXXXXXXXXX
/// Where X is an alphanumeric character (uppercase hex or digits).
const GIFT_CARD_RE = /^GC-[A-Z0-9]{8,16}$/i;

/**
 * Check whether a scanned/typed code matches the gift card barcode format.
 */
export function isGiftCardBarcode(code: string): boolean {
  return GIFT_CARD_RE.test(code.trim());
}

/**
 * Generate a random gift card number in the format GC-XXXXXXXX.
 */
export function generateGiftCardNumber(): string {
  // Bearer instrument: CSPRNG only. Math.random state is recoverable from
  // observed outputs, which would make issued card numbers predictable.
  // Rejection sampling (252 = 7*36) avoids modulo bias.
  const chars = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789';
  let result = 'GC-';
  const buf = new Uint8Array(24);
  while (result.length < 15) {
    crypto.getRandomValues(buf);
    for (const b of buf) {
      if (b < 252 && result.length < 15) result += chars.charAt(b % chars.length);
    }
  }
  return result;
}
