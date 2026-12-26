import { describe, expect, it } from 'vitest';
import {
  PUBLISHED_VERSION,
  RELEASE_URL,
  MACOS_DOWNLOAD_URL,
  MACOS_CHECKSUM_URL,
} from '../release';

describe('published release targets', () => {
  it('names a plain semver version', () => {
    expect(PUBLISHED_VERSION).toMatch(/^\d+\.\d+\.\d+$/);
  });

  it('release, asset and checksum URLs all carry the published version', () => {
    expect(RELEASE_URL).toBe(
      `https://github.com/kardelitaitu/kasirmu/releases/tag/v${PUBLISHED_VERSION}`,
    );
    expect(MACOS_DOWNLOAD_URL).toBe(
      `https://github.com/kardelitaitu/kasirmu/releases/download/v${PUBLISHED_VERSION}/kasir.mu_${PUBLISHED_VERSION}_aarch64.dmg`,
    );
    expect(MACOS_CHECKSUM_URL).toBe(`${MACOS_DOWNLOAD_URL}.sha256`);
  });
});
