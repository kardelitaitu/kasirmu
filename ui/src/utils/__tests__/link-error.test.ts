import { describe, expect, it } from 'vitest';
import { GENERIC_LINK_FAILURE, linkFailedMessageKey } from '../link-error';

/**
 * The browser page and the app screen must agree about a refusal.
 *
 * The licence server refuses some sign-ins deliberately — the deployment admin address is
 * refused for every shop (`apps/license-server/identities.go`), and an address Google has not
 * confirmed cannot be linked either. The screen used to say "Could not sign in with Google.
 * Please try again." for all of them, which sends the merchant round a loop that cannot work.
 * The token is what tells the two kinds apart, so these cases pin the mapping — and pin that
 * the token itself never becomes the sentence.
 */
describe('linkFailedMessageKey', () => {
  /** The shape the bridge produces: `BridgeError::Invalid` wrapped by AppError. */
  const refused = (reason: string) => ({
    kind: 'invalid',
    message: `the sign-in was not completed (${reason})`,
  });

  it('names each reason the server can send', () => {
    expect(linkFailedMessageKey(refused('refused_reserved'))).toBe(
      'auth-setup-google-failed-reserved',
    );
    expect(linkFailedMessageKey(refused('refused_unverified'))).toBe(
      'auth-setup-google-failed-unverified',
    );
    expect(linkFailedMessageKey(refused('refused_mismatch'))).toBe(
      'auth-setup-google-failed-org-mismatch',
    );
    expect(linkFailedMessageKey(refused('conflict'))).toBe(
      'auth-setup-google-failed-org-conflict',
    );
    expect(linkFailedMessageKey(refused('access_denied'))).toBe(
      'auth-setup-google-failed-cancelled',
    );
    expect(linkFailedMessageKey(refused('busy'))).toBe('auth-setup-google-failed-busy');
  });

  it('reads the bridge sentence out of a Tauri-wrapped error string', () => {
    // Tauri v2 prefixes the serialized payload, so the same refusal arrives as one string.
    expect(
      linkFailedMessageKey(
        new Error(
          'Error invoking remote method \'link_device_google\': {"kind":"invalid","message":"the sign-in was not completed (refused_reserved)"}',
        ),
      ),
    ).toBe('auth-setup-google-failed-reserved');
  });

  it('separates a browser that never returned from a refusal', () => {
    expect(
      linkFailedMessageKey({
        kind: 'internal',
        message: 'core error: timed out waiting for the browser to return',
      }),
    ).toBe('auth-setup-google-failed-no-return');
  });

  it('falls back to the generic sentence and never echoes the text', () => {
    const key = linkFailedMessageKey({
      kind: 'internal',
      message: 'loopback accept failed: connection reset',
    });
    expect(key).toBe(GENERIC_LINK_FAILURE);

    // An unrecognized reason, and a payload that tries to look like one, both stay generic:
    // the vocabulary is a fixed list, not whatever the message happens to contain.
    expect(linkFailedMessageKey(refused('something_new'))).toBe(GENERIC_LINK_FAILURE);
    expect(
      linkFailedMessageKey({ kind: 'invalid', message: '<script>alert(1)</script>' }),
    ).toBe(GENERIC_LINK_FAILURE);
  });

  it('handles values that are not errors at all', () => {
    expect(linkFailedMessageKey(undefined)).toBe(GENERIC_LINK_FAILURE);
    expect(linkFailedMessageKey(null)).toBe(GENERIC_LINK_FAILURE);
    expect(linkFailedMessageKey({})).toBe(GENERIC_LINK_FAILURE);
  });
});
