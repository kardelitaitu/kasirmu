/**
 * The latest PUBLISHED release, which is not always the version under
 * development: package.json tracks the app manifests and bumps at the
 * start of a cycle, while the download page must link assets that
 * actually exist on GitHub. Pointing the CTAs at the in-development
 * version 404s every download until the release is cut (check:links
 * grades the external release URLs and caught exactly that).
 *
 * Flip this in the release commit, once the tag and its assets are
 * published. v0.0.43 publishes exactly two assets: the unsigned macOS
 * arm64 disk image and its .sha256 checksum.
 */
export const PUBLISHED_VERSION = '0.0.43';

export const RELEASE_URL = `https://github.com/kardelitaitu/kasirmu/releases/tag/v${PUBLISHED_VERSION}`;

export const MACOS_DOWNLOAD_URL = `https://github.com/kardelitaitu/kasirmu/releases/download/v${PUBLISHED_VERSION}/kasir.mu_${PUBLISHED_VERSION}_aarch64.dmg`;

export const MACOS_CHECKSUM_URL = `${MACOS_DOWNLOAD_URL}.sha256`;
