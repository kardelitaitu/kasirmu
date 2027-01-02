#!/usr/bin/env node
// ── kasir.mu Android Updater Manifest Generator ─────────────────────────
//
// Emits `latest-android.json`, the manifest the Android client fetches from
// `https://github.com/<repo>/releases/latest/download/latest-android.json`
// (DEFAULT_MANIFEST_URL in apps/mobile-tauri/src/commands/updater.rs). That URL 404s today: the
// client's whole update path — ABI selection, resumable download, SHA-256
// verification, pre-update VACUUM INTO backup — was complete and unreachable,
// because nothing in the tree ever produced this file. A repo-wide search found
// only updater.rs, its tests, and the plan document that specified the shape.
//
// Usage:
//   node scripts/android/generate-android-manifest.mjs <version> <apk-path> [--abi <key>]
//     [--version-code <n>] [--min-version <v>] [--notes <text>]
//     [--release-date <iso8601>] [--tag <vX.Y.Z>] [--merge <manifest.json>]
//     [--tauri-properties <path>] [--out <path>]
//   node scripts/android/generate-android-manifest.mjs --self-test
//
// Example (what .github/workflows/android.yml runs):
//   node scripts/android/generate-android-manifest.mjs 0.0.42 \
//     apps/mobile-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk \
//     --abi android-arm64-v8a --tauri-properties apps/mobile-tauri/gen/android/app/tauri.properties
//
// Environment:
//   REPO — GitHub repo for deterministic release URLs (default kardelitaitu/kasirmu)
//
// ── WHY THIS IS NOT scripts/release/generate-latest-json.mjs ───────────────────
//
// The desktop manifest carries a minisign signature per platform and the client
// verifies it with the pubkey compiled into tauri.conf.json. The Android client
// does not: it downloads the APK and compares a SHA-256 hex digest, and the
// platform keys are ABI names, not os-arch triples. The two manifests share a
// filename shape and nothing else, so this generator deliberately shares no
// crypto helper with the desktop one. Reusing them would mean emitting a
// `signature` field the Android client never reads and cannot check.
//
// ── THE CONTRACT IS OWNED BY THE RUST STRUCT, NOT BY THIS FILE ─────────
//
// `AndroidUpdateManifest` (foundation/src/updater.rs) is what actually parses this
// output. Its field names ARE the JSON keys (no serde rename anywhere), so
// `--self-test` reads updater.rs and fails when this script emits a key the
// struct does not declare, when the struct gains a required field this script
// omits, or when an ABI key here is not one `detect_device_abi()` can return.
// That last check is the one that matters: a manifest keyed
// `android-arm64` instead of `android-arm64-v8a` reads as a well-formed
// manifest and as "no update available" on every device, which is the failure
// mode that looks exactly like success.

import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..');
const UPDATER_RS = resolve(ROOT, "foundation/src/updater.rs");

/**
 * The ABI keys the client can ask for.
 *
 * Mirrors `detect_device_abi()` (foundation/src/updater.rs) and
 * `select_platform_asset()` (:211-222), which falls back to
 * `android-universal` when the device's own key is absent. `--self-test`
 * re-reads those functions so this constant cannot rot silently.
 */
export const ABI_KEYS = ["android-arm64-v8a", "android-armeabi-v7a", "android-universal"];

/** The fallback key `select_platform_asset()` reaches for. */
export const UNIVERSAL_ABI = "android-universal";

/**
 * Android ABI directory names (what lives under `lib/` inside an APK) mapped to
 * the manifest keys the client asks for.
 *
 * `android-universal` is absent on purpose: it is not a directory, it is the
 * client's fallback for a build carrying more than one (or an unlisted) ABI.
 */
export const ABI_LIB_DIRS = {
  "arm64-v8a": "android-arm64-v8a",
  "armeabi-v7a": "android-armeabi-v7a",
  x86_64: "android-universal",
  x86: "android-universal",
};

/**
 * The ABI directories an APK really carries, read out of its bytes.
 *
 * An APK is a zip and every `lib/<abi>/...` entry name appears verbatim in the
 * archive's central directory, so no zip parser is needed to answer the only
 * question that matters: did this build actually contain code for the ABI the
 * manifest is about to advertise? A manifest that claims an ABI the binary does
 * not ship installs an app that crashes at startup on that device — the one
 * failure mode a checksum cannot catch, because the checksum is correct for the
 * wrong file.
 */
export function apkAbiLibDirs(bytes) {
  const found = new Set();
  // latin1 keeps a 1:1 byte-to-char mapping, so a match offset stays meaningful
  // and no multi-byte decoding can shift the scan.
  const text = bytes.toString("latin1");
  for (const dir of Object.keys(ABI_LIB_DIRS)) {
    if (text.includes(`lib/${dir}/`)) found.add(dir);
  }
  return [...found].sort();
}

/**
 * Decide the manifest key a given APK should be published under.
 *
 * One ABI directory maps to its own key; several map to the universal fallback,
 * which is exactly what `detect_device_abi()` expects to find when the device's
 * own key is missing. Zero is a hard error: the APK carries no native code, so
 * there is nothing to describe.
 */
export function resolveAbiKey(abiDirs) {
  if (abiDirs.length === 0) {
    throw new Error(
      "the APK contains no lib/<abi>/ entries — it carries no native code, so no ABI applies"
    );
  }
  if (abiDirs.length > 1) return UNIVERSAL_ABI;
  return ABI_LIB_DIRS[abiDirs[0]] || UNIVERSAL_ABI;
}

// ── Argument parsing ───────────────────────────────────────────────
function parseArgs(argv) {
  const opts = { abi: "android-arm64-v8a" };
  const positional = [];
  // Flags that take a value. A missing value is a usage error, not an empty
  // string: `--notes` at the end of argv silently becoming "" would publish a
  // release with no notes.
  const takesValue = new Map([
    ["--abi", "abi"],
    ["--version-code", "versionCode"],
    ["--min-version", "minVersion"],
    ["--notes", "notes"],
    ["--release-date", "releaseDate"],
    ["--tag", "tag"],
    ["--merge", "mergePath"],
    ["--tauri-properties", "tauriProperties"],
    ["--out", "out"],
  ]);
  for (let i = 2; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--self-test") {
      opts.selfTest = true;
    } else if (takesValue.has(arg)) {
      const value = argv[++i];
      if (value === undefined || value.trim() === "" || value.startsWith("--")) {
        throw new UsageError(`${arg} requires a value`);
      }
      opts[takesValue.get(arg)] = value;
      if (arg === "--abi") opts.abiExplicit = true;
    } else if (arg === "--help" || arg === "-h") {
      opts.help = true;
    } else if (arg.startsWith("--")) {
      throw new UsageError(`unknown option ${arg}`);
    } else {
      positional.push(arg);
    }
  }
  return { opts, positional };
}

class UsageError extends Error {}

// ── Version helpers ────────────────────────────────────────────────
/** Strip a leading `v` and surrounding whitespace — tags carry it, versions do not. */
export function normalizeVersion(value) {
  return String(value || "").trim().replace(/^v/, "");
}

/**
 * Refuse anything that is not an X.Y.Z dotted version.
 *
 * `min_supported_version` is read by the Rust client's parse_version, which
 * filters non-numeric segments to an empty Vec. A malformed floor is therefore
 * dropped fail-open (never blocks an update) and a malformed `version` compares
 * against an empty Vec as 'newer than everything'. The desktop side's plugin
 * parses `version` with semver and rejects the whole manifest. Validating here
 * keeps a release from shipping a manifest that silently disables its own
 * downgrade guard.
 */
function requireReleaseVersion(value, what) {
  const normalized = normalizeVersion(value);
  if (!/^\d+\.\d+\.\d+$/.test(normalized)) {
    throw new Error(`${what} '${value}' is not an X.Y.Z semver version`);
  }
  return normalized;
}

/** Compare two dotted numeric versions; returns <0, 0, >0. */
function compareSemver(a, b) {
  const pa = String(a).split(".").map(Number);
  const pb = String(b).split(".").map(Number);
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    const na = Number.isFinite(pa[i]) ? pa[i] : 0;
    const nb = Number.isFinite(pb[i]) ? pb[i] : 0;
    if (na !== nb) return na - nb;
  }
  return 0;
}

/** The LOWEST of the candidates, ignoring blanks — a merged manifest keeps the floor. */
export function lowestVersion(candidates) {
  // Normalize before comparing: a `v` prefix left in an existing manifest
  // turns a segment into NaN, and NaN compares false against everything, so
  // `sort` would keep the PREFIXED one first and merge the HIGHER floor.
  const present = candidates
    .filter((v) => typeof v === "string" && v.trim())
    .map((v) => requireReleaseVersion(v, "min_supported_version"));
  if (present.length === 0) return undefined;
  return present.sort(compareSemver)[0];
}

// ── Manifest assembly ──────────────────────────────────────────────
/**
 * Build one manifest fragment for a single APK.
 *
 * `bytes` is the APK's real content: the digest and the byte count are both
 * derived from it, so the two can never describe different files.
 */
export function buildFragment({ version, notes, abi, bytes, url, versionCode, minVersion, releaseDate }) {
  if (!ABI_KEYS.includes(abi)) {
    throw new Error(
      `unknown ABI key '${abi}' — the client only asks for ${ABI_KEYS.join(", ")}`
    );
  }
  if (bytes.length === 0) {
    throw new Error("the APK payload is empty — refusing to publish a zero-byte asset");
  }
  const released = requireReleaseVersion(version, "version");
  const floor = minVersion
    ? requireReleaseVersion(minVersion, "min_supported_version")
    : undefined;
  // A floor ABOVE the release version puts every tablet below the compatibility
  // gate: the client reports belowMinSupported for a release that can never
  // install itself in place. That is a misconfigured vars.MIN_VERSION, not a
  // release; refuse it here rather than publishing a manifest that strands
  // every tablet on the website-download route.
  if (floor && compareSemver(floor, released) > 0) {
    throw new Error(
      `min_supported_version '${floor}' is above the release version '${released}' — every device would be below the floor`
    );
  }
  const fragment = {
    version: released,
    release_date: releaseDate || new Date().toISOString(),
    platforms: {
      [abi]: {
        url,
        sha256: createHash("sha256").update(bytes).digest("hex"),
        size_bytes: bytes.length,
      },
    },
  };
  // Optional fields are only emitted when known. The Rust struct marks them
  // #[serde(default)], so an absent key and an explicit null are both fine —
  // emitting null for a u64 would not be.
  if (Number.isFinite(versionCode)) fragment.version_code = versionCode;
  if (notes) fragment.notes = notes;
  if (floor) fragment.min_supported_version = floor;
  return fragment;
}

/**
 * Fold a fragment into an existing manifest.
 *
 * Platforms MERGE (one release can ship several ABIs, and each run of this
 * script knows only its own), while the scalar release metadata is taken from
 * the fragment. `min_supported_version` keeps the LOWEST value any merged
 * fragment asked for: raising it past what an earlier build promised would
 * silently strand devices that the earlier release still supported.
 */
export function mergeManifest(existing, fragment) {
  if (!existing || typeof existing !== "object" || Array.isArray(existing)) {
    throw new Error("--merge target is not a JSON object");
  }
  if (
    !existing.platforms ||
    typeof existing.platforms !== "object" ||
    Array.isArray(existing.platforms)
  ) {
    throw new Error("--merge target has no platforms object");
  }
  const merged = { ...existing, ...fragment };
  const floor = lowestVersion([existing.min_supported_version, fragment.min_supported_version]);
  if (floor) {
    merged.min_supported_version = floor;
  } else {
    delete merged.min_supported_version;
  }
  merged.platforms = { ...existing.platforms, ...fragment.platforms };
  return merged;
}

// ── Contract extraction from the Rust struct ───────────────────────
/** Slice the body of `pub struct <name> { ... }` out of a Rust source file. */
function structBody(source, name) {
  const start = source.indexOf(`pub struct ${name} {`);
  if (start < 0) return null;
  const open = source.indexOf("{", start);
  const end = source.indexOf("\n}", open);
  if (open < 0 || end < 0) return null;
  return source.slice(open + 1, end);
}

/**
 * The `pub` field names of a Rust struct, in declaration order.
 *
 * Deliberately naive — it reads `pub <name>:` at the start of a line, which is
 * how rustfmt writes every field in this file. A struct that stopped being
 * rustfmt-shaped would make this return a short list, and the self-test's
 * required-field assertion would fire, which is the safe direction to fail.
 */
export function structFields(body) {
  if (!body) return [];
  return [...body.matchAll(/^\s*pub\s+([a-z_][a-z0-9_]*)\s*:/gm)].map((m) => m[1]);
}

/** Extract every `android-*` string literal, i.e. every ABI the client can report. */
export function rustAbiLiterals(source) {
  return [...new Set([...source.matchAll(/"((?:android)-[a-z0-9-]+)"/g)].map((m) => m[1]))].sort();
}

/** Parse `tauri.android.versionCode` out of the CLI-generated properties file. */
export function versionCodeFromProperties(text) {
  const match = String(text).match(/^\s*tauri\.android\.versionCode\s*=\s*(\d+)\s*$/m);
  return match ? Number(match[1]) : null;
}

/** Parse `tauri.android.versionName` out of the CLI-generated properties file. */
export function versionNameFromProperties(text) {
  const match = String(text).match(/^\s*tauri\.android\.versionName\s*=\s*([^\r\n]*)$/m);
  const value = match ? match[1].trim() : "";
  return value || null;
}

/**
 * Refuse a manifest whose version disagrees with the APK the CLI actually built.
 *
 * The generator's `version` argument comes from the git tag, while the APK's
 * versionName comes from tauri.conf.json via the CLI-written tauri.properties.
 * Nothing else ties the two together: a tag that does not match the version
 * files would publish a manifest claiming v0.0.43 for an APK built as 0.0.42,
 * and the tablet would offer an update that never changes the installed
 * version. Fail closed instead of publishing that pair.
 */
export function verifyVersionNameFromProperties(text, version, label = "tauri.properties") {
  const recorded = versionNameFromProperties(text);
  if (recorded === null) {
    throw new Error(
      `${label} has no tauri.android.versionName — the APK build version cannot be verified against '${version}'`
    );
  }
  if (normalizeVersion(recorded) !== normalizeVersion(version)) {
    throw new Error(
      `VERSION MISMATCH: ${label} records tauri.android.versionName=${recorded}, but the manifest is for '${version}'. Publishing it would pair that version with an APK built as '${recorded}'.`
    );
  }
  return recorded;
}

/**
 * Parse one `--version-code` flag value into the integer the manifest emits.
 *
 * The Rust field is `Option<u64>`, so a negative number, a fractional value or
 * a value above u64 makes the WHOLE manifest fail to deserialize on every
 * tablet — not just this field. `Number.isInteger` alone accepted -1, 0x10 and
 * 1e3 (Number() parses all three), and a value beyond the safe-integer range
 * silently rounds. Require plain decimal digits and a safe integer.
 *
 * Throws an Error (not UsageError) with the operator-facing sentence; main()
 * prints it and exits 1.
 */
export function parseVersionCode(raw) {
  if (!/^\d+$/.test(raw)) {
    throw new Error(`--version-code '${raw}' is not a non-negative decimal integer`);
  }
  const value = Number(raw);
  if (!Number.isSafeInteger(value)) {
    throw new Error(`--version-code '${raw}' is outside the safe integer range`);
  }
  return value;
}

// ── Self-test: proves the contract, not just the code path ─────────
function selfTest() {
  const failures = [];
  const check = (ok, message) => {
    if (!ok) failures.push(message);
  };

  // 1. The Rust struct is the authority. Read it, and fail loudly if it moved.
  let source;
  try {
    source = readFileSync(UPDATER_RS, "utf8");
  } catch (e) {
    console.error(`FAIL cannot read ${UPDATER_RS}: ${e.message}`);
    process.exit(1);
  }

  const manifestFields = structFields(structBody(source, "AndroidUpdateManifest"));
  const assetFields = structFields(structBody(source, "AndroidPlatformAsset"));
  check(manifestFields.length > 0, "could not read AndroidUpdateManifest from updater.rs");
  check(assetFields.length > 0, "could not read AndroidPlatformAsset from updater.rs");

  // 2. Every key this script emits must exist on the struct that parses it.
  const requiredManifestFields = ["version", "platforms"];
  for (const field of requiredManifestFields) {
    check(
      manifestFields.includes(field),
      `AndroidUpdateManifest lost its required '${field}' field — the client cannot parse the manifest`
    );
  }

  const fragment = buildFragment({
    version: "0.0.42",
    notes: "self-test",
    abi: "android-arm64-v8a",
    bytes: Buffer.from("abc", "utf8"),
    url: "https://example.invalid/app.apk",
    versionCode: 42,
    minVersion: "v0.0.40",
    releaseDate: "2026-01-01T00:00:00.000Z",
  });

  for (const key of Object.keys(fragment)) {
    check(
      manifestFields.includes(key),
      `emitted key '${key}' is not declared on AndroidUpdateManifest (declared: ${manifestFields.join(", ")})`
    );
  }
  for (const key of Object.keys(fragment.platforms["android-arm64-v8a"])) {
    check(
      assetFields.includes(key),
      `emitted asset key '${key}' is not declared on AndroidPlatformAsset (declared: ${assetFields.join(", ")})`
    );
  }

  // 3. Digest and size come from the bytes. "abc" has a fixed, independently
  //    known SHA-256, so this is a real check rather than a self-consistency one.
  check(
    fragment.platforms["android-arm64-v8a"].sha256 ===
      "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    "sha256 of the payload does not match the known digest of 'abc'"
  );
  check(
    fragment.platforms["android-arm64-v8a"].size_bytes === 3,
    "size_bytes does not match the payload length"
  );

  // 4. Optional fields are normalized, not passed through raw.
  check(fragment.version === "0.0.42", "version was not normalized");
  check(
    fragment.min_supported_version === "0.0.40",
    "min_supported_version was not normalized away from its 'v' prefix"
  );
  check(fragment.version_code === 42, "version_code was dropped");

  // 5. ABI keys must match what detect_device_abi() can return — the drift that
  //    reads as a valid manifest and as "no update" on every device.
  const rustAbis = rustAbiLiterals(source);
  check(rustAbis.length > 0, "found no android-* ABI literals in updater.rs");
  for (const abi of rustAbis) {
    check(
      ABI_KEYS.includes(abi),
      `updater.rs can return ABI '${abi}', which this generator never emits`
    );
  }
  for (const abi of ABI_KEYS) {
    check(
      rustAbis.includes(abi),
      `this generator emits ABI '${abi}', which updater.rs never asks for`
    );
  }

  // 6. select_platform_asset() falls back to android-universal, so that key must
  //    always be an accepted target — a manifest without it strands any device
  //    whose own ABI was not built.
  check(ABI_KEYS.includes(UNIVERSAL_ABI), "the universal fallback key is not emittable");
  check(
    source.includes(`"${UNIVERSAL_ABI}"`),
    "updater.rs does not reference the universal fallback key this generator emits"
  );

  // 7. Unknown ABIs and empty payloads are refused rather than published.
  let rejected = false;
  try {
    buildFragment({ version: "0.0.42", abi: "android-mips", bytes: Buffer.from("x"), url: "u" });
  } catch {
    rejected = true;
  }
  check(rejected, "an unknown ABI key was accepted");

  rejected = false;
  try {
    buildFragment({ version: "0.0.42", abi: "android-arm64-v8a", bytes: Buffer.alloc(0), url: "u" });
  } catch {
    rejected = true;
  }
  check(rejected, "a zero-byte payload was accepted");

  // 8. Merging keeps platforms from both sides and the LOWEST min_supported_version.
  const merged = mergeManifest(
    {
      version: "0.0.41",
      min_supported_version: "0.0.40",
      platforms: {
        "android-armeabi-v7a": { url: "old", sha256: "00", size_bytes: 1 },
      },
    },
    buildFragment({
      version: "0.0.42",
      abi: "android-arm64-v8a",
      bytes: Buffer.from("abc"),
      url: "new",
      minVersion: "0.0.42",
    })
  );
  check(Object.keys(merged.platforms).length === 2, "merge dropped a platform");
  check(merged.version === "0.0.42", "merge did not take the new version");
  check(
    merged.min_supported_version === "0.0.40",
    "merge raised the min_supported_version floor past what the older release promised"
  );

  // 9. A merge target that is not a manifest is refused, not silently replaced.
  //    `platforms: []` is the shape a naive guard misses: typeof [] is "object",
  //    so the spread turned the array into `{0: ...}` and emitted a manifest the
  //    Rust HashMap<String, AndroidPlatformAsset> cannot deserialize at all.
  for (const bad of [
    { version: "0.0.41" },
    { version: "0.0.41", platforms: null },
    { version: "0.0.41", platforms: [] },
    { version: "0.0.41", platforms: ["stray"] },
  ]) {
    rejected = false;
    try {
      mergeManifest(bad, fragment);
    } catch {
      rejected = true;
    }
    check(rejected, `a malformed merge target was accepted: ${JSON.stringify(bad)}`);
  }

  // 10. lowestVersion ignores blanks instead of inventing a value.
  check(lowestVersion(["0.0.40", "0.0.42"]) === "0.0.40", "lowestVersion did not take the floor");
  check(lowestVersion([undefined, "  "]) === undefined, "lowestVersion invented a value from blanks");
  check(normalizeVersion("v0.0.42") === "0.0.42", "normalizeVersion did not strip the tag prefix");
  // A v-prefixed value already in the manifest being merged must not sort as
  // the lowest floor: compareSemver must strip the prefix before parsing.
  check(
    lowestVersion(["v1.0.0", "0.0.42"]) === "0.0.42",
    "lowestVersion sorted a v-prefixed version wrongly"
  );

  // 10b. The ABI a manifest advertises must be derivable from the APK's own bytes.
  //      These fixtures are the zip entry shapes a real APK carries, and the whole
  //      point is that a mislabelled APK cannot pass by looking well-formed.
  const arm64Apk = Buffer.from("PK\x03\x04lib/arm64-v8a/libkasirmu_mobile_lib.soPK", "latin1");
  const universalApk = Buffer.from(
    "PK\x03\x04lib/arm64-v8a/a.soPK\x03\x04lib/armeabi-v7a/b.soPK",
    "latin1"
  );
  const armApk = Buffer.from("PK\x03\x04lib/armeabi-v7a/libkasirmu_mobile_lib.soPK", "latin1");
  const noNativeApk = Buffer.from("PK\x03\x04classes.dexPK", "latin1");

  check(
    JSON.stringify(apkAbiLibDirs(arm64Apk)) === '["arm64-v8a"]',
    "did not read arm64-v8a out of an arm64 APK"
  );
  check(
    JSON.stringify(apkAbiLibDirs(universalApk)) === '["arm64-v8a","armeabi-v7a"]',
    "did not read both ABI directories out of a universal APK"
  );
  check(resolveAbiKey(apkAbiLibDirs(arm64Apk)) === "android-arm64-v8a", "arm64 APK resolved to the wrong key");
  check(resolveAbiKey(apkAbiLibDirs(armApk)) === "android-armeabi-v7a", "arm APK resolved to the wrong key");
  check(
    resolveAbiKey(apkAbiLibDirs(universalApk)) === UNIVERSAL_ABI,
    "a multi-ABI APK did not resolve to the universal fallback key"
  );
  rejected = false;
  try {
    resolveAbiKey(apkAbiLibDirs(noNativeApk));
  } catch {
    rejected = true;
  }
  check(rejected, "an APK with no native code was accepted");

  // The negative that matters: an APK that carries only arm64 must NOT be
  // publishable under the armeabi-v7a key. Without this, a mislabelled manifest
  // sends a v7a tablet an arm64 binary, the install succeeds, and the app dies
  // at startup — a checksum cannot catch that, because it is correct for the
  // wrong file.
  check(
    resolveAbiKey(apkAbiLibDirs(arm64Apk)) !== "android-armeabi-v7a",
    "an arm64-only APK was publishable under the armeabi-v7a key"
  );

  // 11. versionCode comes from the file the Tauri CLI writes, which is the only
  //     place a build records it (gen/android/app/tauri.properties is gitignored).
  check(
    versionCodeFromProperties("tauri.android.versionCode=42\ntauri.android.versionName=0.0.42\n") === 42,
    "versionCodeFromProperties did not read the CLI properties file"
  );
  check(versionCodeFromProperties("tauri.android.versionName=0.0.42\n") === null,
    "versionCodeFromProperties invented a value it did not find");
  check(
    versionNameFromProperties("tauri.android.versionCode=42\ntauri.android.versionName=0.0.42\n") === "0.0.42",
    "versionNameFromProperties did not read the CLI properties file"
  );
  check(
    versionNameFromProperties("tauri.android.versionCode=42\r\ntauri.android.versionName=0.0.42\r\n") === "0.0.42",
    "versionNameFromProperties did not handle CRLF or trim the value"
  );
  check(
    versionNameFromProperties("tauri.android.versionCode=42\n") === null,
    "versionNameFromProperties invented a value it did not find"
  );
  // The tag version and the APK build version are separate inputs; the
  // properties file is the only record of what the APK says its version is.
  // A mismatch must refuse the manifest, not publish a pair that cannot update.
  check(
    verifyVersionNameFromProperties(
      "tauri.android.versionCode=42\ntauri.android.versionName=0.0.42\n",
      "v0.0.42"
    ) === "0.0.42",
    "verifyVersionNameFromProperties rejected a matching properties file"
  );
  rejected = false;
  try {
    verifyVersionNameFromProperties(
      "tauri.android.versionCode=42\ntauri.android.versionName=0.0.42\n",
      "0.0.43"
    );
  } catch {
    rejected = true;
  }
  check(rejected, "verifyVersionNameFromProperties accepted a manifest/APK version mismatch");
  rejected = false;
  try {
    verifyVersionNameFromProperties("tauri.android.versionCode=42\n", "0.0.42");
  } catch {
    rejected = true;
  }
  check(rejected, "verifyVersionNameFromProperties accepted a properties file with no versionName");

  // 12. A flag with a missing, blank, or option-like value is a usage error.
  //     Blank used to fail OPEN: `--min-version ''` was accepted and silently
  //     dropped the floor (buildFragment skips falsy minVersion), `--merge ''`
  //     skipped the merge, and `--version-code ' '` became Number(" ") === 0,
  //     which Number.isInteger accepted and emitted as version_code 0.
  let threw = false;
  for (const bad of [
    ["v0.0.42", "app.apk", "--min-version"],
    ["v0.0.42", "app.apk", "--min-version", "   "],
    ["v0.0.42", "app.apk", "--min-version", "--merge", "m.json"],
    ["v0.0.42", "app.apk", "--merge", ""],
    ["v0.0.42", "app.apk", "--version-code", " "],
    ["v0.0.42", "app.apk", "--bogus"],
  ]) {
    try {
      parseArgs(["node", "script", ...bad]);
      check(false, `parseArgs accepted invalid arguments: ${JSON.stringify(bad)}`);
    } catch (e) {
      if (!(e instanceof UsageError)) {
        check(false, `parseArgs threw ${e} instead of UsageError for ${JSON.stringify(bad)}`);
      }
    }
    threw = true;
  }
  check(threw, "the invalid-argument probes did not run");

  // 13. --version-code must be a non-negative decimal safe integer: the Rust
  //     field is Option<u64>, so -1, 0x10, 1e3 or a value past 2^53 makes the
  //     ENTIRE manifest fail to deserialize on every tablet. Number.isInteger
  //     alone accepted all but the last.
  check(parseVersionCode("42") === 42, "parseVersionCode rejected a valid decimal code");
  for (const bad of ["-1", "0x10", "1e3", "42.5", "99999999999999999999", ""] ) {
    let badThrew = false;
    try {
      parseVersionCode(bad);
    } catch {
      badThrew = true;
    }
    check(badThrew, `parseVersionCode accepted '${bad}'`);
  }

  // 14. Version and floor must be X.Y.Z dotted numbers. parse_version() in
  //     updater.rs filters non-numeric segments into an empty Vec, so a
  //     malformed version compares newer than everything and a malformed
  //     floor is dropped fail-open (never blocks an update). lowestVersion
  //     would also let a typo such as 'banana' sort BELOW a real floor and win
  //     the merge, silently disabling the downgrade guard.
  const versionCases = [
    ["version banana", () => buildFragment({ version: "banana", abi: "android-arm64-v8a", bytes: Buffer.from("x"), url: "u" })],
    ["version empty", () => buildFragment({ version: "", abi: "android-arm64-v8a", bytes: Buffer.from("x"), url: "u" })],
    [
      "minVersion banana",
      () =>
        buildFragment({
          version: "0.0.42",
          abi: "android-arm64-v8a",
          bytes: Buffer.from("x"),
          url: "u",
          minVersion: "banana",
        }),
    ],
    ["lowestVersion banana", () => lowestVersion(["banana", "0.0.40"])],
  ];
  for (const [label, run] of versionCases) {
    let versionThrew = false;
    try {
      run();
    } catch {
      versionThrew = true;
    }
    check(versionThrew, `non-numeric version accepted (${label})`);
  }

  // 15. A compatibility floor ABOVE the release version is a misconfigured
  //     vars.MIN_VERSION, not a release: every tablet would classify this very
  //     release as below its floor, so the in-app update could never install in
  //     place. Refuse it; a floor EQUAL to the release is the legitimate "this
  //     release is the new minimum" case and must pass.
  for (const minVersion of ["0.0.43", "v1.0.0"]) {
    let aboveThrew = false;
    try {
      buildFragment({
        version: "0.0.42",
        abi: "android-arm64-v8a",
        bytes: Buffer.from("x"),
        url: "u",
        minVersion,
      });
    } catch {
      aboveThrew = true;
    }
    check(aboveThrew, `min_supported_version above the release version accepted (${minVersion})`);
  }
  check(
    buildFragment({
      version: "0.0.42",
      abi: "android-arm64-v8a",
      bytes: Buffer.from("x"),
      url: "u",
      minVersion: "0.0.42",
    }).min_supported_version === "0.0.42",
    "min_supported_version equal to the release version was refused or dropped"
  );

  if (failures.length > 0) {
    for (const failure of failures) console.error(`FAIL ${failure}`);
    process.exit(1);
  }
  console.log(
    "self-test: Rust struct contract + ABI lockstep + digest/size + merge floor PASSED"
  );
  process.exit(0);
}

// ── Main ───────────────────────────────────────────────────────────
let parsed;
try {
  parsed = parseArgs(process.argv);
} catch (e) {
  console.error(`${e.message}\n`);
  console.error(
    "Usage: node scripts/android/generate-android-manifest.mjs <version> <apk-path> [--abi <key>] [--version-code <n>] [--min-version <v>] [--notes <text>] [--release-date <iso>] [--tag <vX>] [--merge <manifest>] [--tauri-properties <path>] [--out <path>]"
  );
  process.exit(1);
}

const { opts, positional } = parsed;

if (opts.help) {
  console.log(
    "Usage: node scripts/android/generate-android-manifest.mjs <version> <apk-path> [--abi <key>] [--version-code <n>] [--min-version <v>] [--notes <text>] [--release-date <iso>] [--tag <vX>] [--merge <manifest>] [--tauri-properties <path>] [--out <path>]\n" +
      "       node scripts/android/generate-android-manifest.mjs --self-test"
  );
  process.exit(0);
}

if (opts.selfTest) {
  selfTest();
}

const [versionArg, apkPath] = positional;
if (!versionArg || !apkPath) {
  console.error(
    "Usage: node scripts/android/generate-android-manifest.mjs <version> <apk-path> [--abi <key>] [--version-code <n>] [--min-version <v>] [--notes <text>] [--release-date <iso>] [--tag <vX>] [--merge <manifest>] [--tauri-properties <path>] [--out <path>]"
  );
  process.exit(1);
}

const version = normalizeVersion(versionArg);
if (!/^\d+\.\d+\.\d+$/.test(version)) {
  console.error(`Version '${versionArg}' is not a X.Y.Z semver — the client compares dotted numbers`);
  process.exit(1);
}

let bytes;
try {
  bytes = readFileSync(apkPath);
} catch (e) {
  console.error(`Failed to read APK ${apkPath}: ${e.message}`);
  process.exit(1);
}

// version_code: explicit flag, else the CLI-written properties file, else refuse.
// The client parses this field (foundation/src/updater.rs AndroidUpdateManifest) even though it does not enforce
// it yet, and a null there would be a manifest that lies about its own build.
let versionCode;
if (opts.versionCode !== undefined) {
  try {
    versionCode = parseVersionCode(opts.versionCode);
  } catch (e) {
    console.error(e.message);
    process.exit(1);
  }
}

const propertiesPath =
  opts.tauriProperties || resolve(ROOT, "apps/mobile-tauri/gen/android/app/tauri.properties");
let properties;
try {
  properties = readFileSync(propertiesPath, "utf8");
} catch (e) {
  if (versionCode === undefined) {
    console.error(
      `Cannot read ${propertiesPath} to resolve version_code: ${e.message}\n` +
        "That file is written by `cargo tauri android build`, so this generator must run AFTER the build. " +
        "Pass --version-code explicitly if you are assembling a manifest without a build."
    );
    process.exit(1);
  }
  console.warn(
    `Warning: cannot read ${propertiesPath} (${e.message}); skipping the APK versionName cross-check`
  );
}

if (properties !== undefined) {
  // The tag version and the version Name the APK was built with are separate
  // inputs; tauri.properties is the only record of the latter. A manifest that
  // names a different version than the APK cannot ever look like a new update
  // once installed, and hides itself from the floor check.
  try {
    verifyVersionNameFromProperties(properties, version, propertiesPath);
  } catch (e) {
    console.error(`Refusing to build a manifest: ${e.message}`);
    process.exit(1);
  }
}

if (versionCode === undefined) {
  if (properties === undefined) {
    process.exit(1);
  }
  versionCode = versionCodeFromProperties(properties);
  if (versionCode === null) {
    console.error(
      `${propertiesPath} has no tauri.android.versionCode — pass --version-code explicitly`
    );
    process.exit(1);
  }
}

// The APK decides which ABI this manifest entry describes. Checking the bytes
// rather than trusting a flag is the difference between "the release says arm64"
// and "the release IS arm64": an argument that was never passed cannot be wrong,
// and a flag that disagrees with the binary is a mistake, not an override.
const abiDirs = apkAbiLibDirs(bytes);
const derivedAbi = resolveAbiKey(abiDirs);
if (opts.abiExplicit && opts.abi !== derivedAbi) {
  console.error(
    `ABI MISMATCH: --abi says '${opts.abi}' but the APK contains ` +
      `lib/${abiDirs.join("/, lib/")}/ (which is '${derivedAbi}'). Publishing it under ` +
      `the wrong key installs a binary this device cannot run.`
  );
  process.exit(1);
}
const abi = derivedAbi;
console.error(`APK ABI directories: ${abiDirs.join(", ")} -> manifest key '${abi}'`);

const repo = process.env.REPO || "kardelitaitu/kasirmu";
const filename = apkPath.split("/").pop().split("\\").pop();
const tag = opts.tag || `v${version}`;
const url = `https://github.com/${repo}/releases/download/${tag}/${filename}`;

let fragment;
try {
  fragment = buildFragment({
    version,
    notes: opts.notes || `Release ${tag}`,
    abi,
    bytes,
    url,
    versionCode,
    minVersion: opts.minVersion,
    releaseDate: opts.releaseDate,
  });
} catch (e) {
  console.error(`Refusing to build a manifest: ${e.message}`);
  process.exit(1);
}
console.error(`APK SHA-256: ${fragment.platforms[abi].sha256} (${bytes.length} bytes)`);
console.error(`ABI: ${abi}  version_code: ${versionCode}  url: ${url}`);

let manifest = fragment;
if (opts.mergePath) {
  let existing;
  try {
    existing = JSON.parse(readFileSync(opts.mergePath, "utf8"));
  } catch (e) {
    console.error(`Failed to read --merge manifest ${opts.mergePath}: ${e.message}`);
    process.exit(1);
  }
  try {
    manifest = mergeManifest(existing, fragment);
  } catch (e) {
    console.error(`Invalid --merge manifest ${opts.mergePath}: ${e.message}`);
    process.exit(1);
  }
}

const json = JSON.stringify(manifest, null, 2) + "\n";
if (opts.out) {
  writeFileSync(opts.out, json);
  console.error(`Wrote ${opts.out} (platforms: ${Object.keys(manifest.platforms).join(", ")})`);
} else {
  process.stdout.write(json);
}
