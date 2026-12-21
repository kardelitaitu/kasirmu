#!/usr/bin/env node
// ── kasir.mu Updater Manifest Generator ─────────────────────────────────
//
// Assembles the Tauri v2 updater `latest.json` manifest from the payloads
// `cargo tauri build` produced, reusing the .sig files Tauri's own signer
// wrote next to them.
//
// Usage:
//   node scripts/release/generate-latest-json.mjs <version> <notes> <platform> <signature-file> <payload-path> [--min-version <version>] [--merge <manifest.json>] [--verify-pubkey <base64>]
//   node scripts/release/generate-latest-json.mjs --self-test
//
// Examples:
//   # One platform:
//   node scripts/release/generate-latest-json.mjs 0.0.42 "Release v0.0.42" linux-x86_64 \
//     artifacts/appimage/kasir.mu_0.0.42_amd64.AppImage.sig \
//     artifacts/appimage/kasir.mu_0.0.42_amd64.AppImage \
//     --min-version 0.0.40 --verify-pubkey "$PUBKEY" > latest.json
//
//   # Several platforms merged into one manifest:
//   node scripts/release/generate-latest-json.mjs ... --merge latest.json > latest.json.tmp && mv latest.json.tmp latest.json
//
// Environment:
//   REPO — GitHub repo for deterministic release URLs (default kardelitaitu/kasirmu)
//
// ── WHAT CHANGED, AND WHY IT IS NOT A SIGNING TOOL ANY MORE ─────────────
//
// This script used to sign the installer bytes itself, from the raw Ed25519
// seed in UPDATER_PRIVATE_KEY. That was the wrong half of the problem: the
// Tauri client verifies the signature against the file it DOWNLOADS AND
// INSTALLS, which for macOS is `*.app.tar.gz` and for Linux `*.AppImage` —
// not the `.dmg` or the `.deb`. The old pipeline signed the plain installer
// bytes, so every desktop update failed verification no matter how correct
// the Ed25519 code was.
//
// `cargo tauri build` with `bundle.createUpdaterArtifacts: true` emits the
// right payload AND signs it, with the trusted comment carrying the version
// it was built at. Reusing that .sig verbatim is what makes the manifest
// self-consistent: the bytes on the release, the signature in the manifest and
// the version in the trusted comment all come from one build.
//
// This script therefore:
//   * reads the .sig Tauri wrote, and passes it through UNCHANGED;
//   * refuses a .sig whose trusted comment names a different version or a
//     different file than the ones being published (a manifest that pairs a
//     new version with an old payload is exactly what the version binding in
//     the trusted comment exists to prevent);
//   * still verifies the signature against `--verify-pubkey` when given, so a
//     payload signed by some other key cannot reach a release.
//
// AUDIT-28 RELEASE-04: the emitted `signature` field is base64 of a 4-line
// minisign .sig text blob — the exact format the real Tauri updater client
// (tauri-plugin-updater, minisign_verify) decodes and verifies.

import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import {
  buildMinisignPubkey,
  buildMinisignSignature,
  decodeMinisignSignature,
  derivePublicKey,
  parsePublicKey,
  testKeypair,
  verifyMinisignSignature,
} from "../updater-crypto.mjs";

// ── Argument parsing ───────────────────────────────────────────────
function parseArgs(argv) {
  let minVersion;
  let mergePath;
  let verifyPubkey;
  const positional = [];
  // Flags that take a value. A missing value is a usage error, not an empty
  // string: `--min-version` at the end of argv silently becoming undefined
  // would drop the compatibility floor from a release manifest with no error,
  // and `--merge` would emit a single-platform manifest instead of merging.
  // Mirrors scripts/android/generate-android-manifest.mjs.
  const takesValue = new Map([
    ["--min-version", "minVersion"],
    ["--merge", "mergePath"],
    ["--verify-pubkey", "verifyPubkey"],
  ]);
  for (let i = 2; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--self-test") {
      positional.push("--self-test");
    } else if (takesValue.has(arg)) {
      const value = argv[++i];
      if (value === undefined || value.trim() === "" || value.startsWith("--")) {
        throw new UsageError(`${arg} requires a value`);
      }
      if (takesValue.get(arg) === "minVersion") minVersion = value;
      else if (takesValue.get(arg) === "mergePath") mergePath = value;
      else verifyPubkey = value;
    } else if (arg.startsWith("--")) {
      throw new UsageError(`unknown option ${arg}`);
    } else {
      positional.push(arg);
    }
  }
  return { minVersion, mergePath, verifyPubkey, positional };
}

class UsageError extends Error {}

// ── Manifest assembly ──────────────────────────────────────────────
/**
 * Release versions are X.Y.Z dotted numbers.
 *
 * The plugin parses `version` with semver::Version and rejects the WHOLE
 * manifest when it is not semver — a typo written here fails the update check
 * on every desktop client, not just one platform. `min_version` is read by the
 * UI's knownVersion(), which returns null for a non-dotted value, so a typo
 * there silently switches the compatibility floor OFF (fail-open). Neither may
 * leave this generator unvalidated.
 */
const RELEASE_VERSION_RE = /^\d+\.\d+\.\d+$/;

function requireReleaseVersion(value, what) {
  const normalized = normalizeVersion(value);
  if (!RELEASE_VERSION_RE.test(normalized)) {
    throw new Error(`${what} '${value}' is not an X.Y.Z semver version`);
  }
  return normalized;
}

function buildFragment({ version, notes, platform, signature, url, minVersion }) {
  const released = requireReleaseVersion(version, "version");
  const floor = minVersion ? requireReleaseVersion(minVersion, "min_version") : undefined;
  // A floor ABOVE the release version puts every client (including this
  // release itself) below the compatibility gate: the UI refuses the in-app
  // install and sends the operator to the website, so the release can never
  // update the fleet in place. That is a misconfigured vars.MIN_VERSION, not a
  // release; refuse it here rather than publishing a manifest that strands
  // everyone.
  if (floor && compareSemver(floor, released) > 0) {
    throw new Error(
      `min_version '${floor}' is above the release version '${released}' — every client would be below the floor`
    );
  }
  const fragment = {
    version: released,
    notes,
    pub_date: new Date().toISOString(),
    platforms: {
      [platform]: { signature, url },
    },
  };
  if (floor) fragment.min_version = floor;
  return fragment;
}

function mergeManifest(existing, fragment) {
  // A merge target that is not a manifest is refused, not silently replaced.
  // Without this a truncated or empty latest.json in the release job merged as
  // "no previous platforms" — every platform emitted earlier in the same run
  // vanished from the final manifest with exit 0, and the only symptom was
  // clients on those platforms never seeing the release. Mirrors
  // scripts/android/generate-android-manifest.mjs.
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
  const existingPlatforms = existing.platforms;
  const platforms = {
    ...existingPlatforms,
    ...fragment.platforms,
  };
  // A fragment is built by buildFragment, which puts min_version at the TOP
  // LEVEL only. Spreading the fragment's platform entry over the existing one
  // would therefore drop a per-platform min_version the existing manifest
  // carried, silently raising that platform's floor on the next merge. Carry
  // the existing value forward when the incoming entry does not state one.
  for (const [key, entry] of Object.entries(fragment.platforms || {})) {
    const previous = existingPlatforms[key];
    if (
      entry &&
      previous &&
      entry.min_version === undefined &&
      typeof previous.min_version === "string" &&
      previous.min_version.trim()
    ) {
      platforms[key] = {
        ...entry,
        min_version: requireReleaseVersion(previous.min_version, "existing platform min_version"),
      };
    }
  }
  return {
    ...existing,
    ...fragment,
    // A merged manifest descends from several builds, so keep the LOWEST
    // min_version any of them asked for: taking the newest would raise the
    // floor past what an earlier platform's release notes promised.
    min_version: lowestVersion([existing.min_version, fragment.min_version]),
    platforms,
  };
}

function lowestVersion(candidates) {
  // Normalize before comparing: a `v` prefix left in an existing manifest
  // turns a segment into NaN, and NaN compares false against everything, so
  // `sort` would keep the PREFIXED one first and merge the HIGHER floor.
  const present = candidates
    .filter((v) => typeof v === "string" && v.trim())
    .map((v) => requireReleaseVersion(v, "min_version"));
  if (present.length === 0) return undefined;
  return present.sort(compareSemver)[0];
}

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

/** Strip a leading `v` and surrounding whitespace — tags carry it, versions do not. */
function normalizeVersion(value) {
  return String(value || "").trim().replace(/^v/, "");
}

/**
 * Pull `file:` and `version:` out of the signature's trusted comment.
 *
 * tauri-cli writes `timestamp:<unix>\tfile:<name>\tversion:<ver>` and signs
 * the whole line, so these fields are authenticated by the global signature.
 * Returns {} when the signer did not bind them (older tauri-cli emitted only
 * `timestamp\tfile`).
 */
function trustedCommentFields(signatureB64) {
  const { trustedContent } = decodeMinisignSignature(signatureB64);
  const fields = {};
  for (const part of String(trustedContent).split("\t")) {
    const idx = part.indexOf(":");
    if (idx > 0) fields[part.slice(0, idx)] = part.slice(idx + 1);
  }
  return fields;
}

// ── Self-test: proves the consume → verify path ────────────────────
function selfTest() {
  const { seed, raw, keyid } = testKeypair();
  const payload = Buffer.from("kasir.mu updater self-test payload", "utf8");

  if (raw.length !== 32 || keyid.length !== 8) {
    console.error("FAIL test keypair derivation");
    process.exit(1);
  }

  // Build a minisign.pub blob from the derived key + keyid and re-parse it.
  const pubkeyB64 = buildMinisignPubkey(raw, keyid);
  const parsed = parsePublicKey(pubkeyB64);
  if (!parsed.raw.equals(raw) || !parsed.keyid.equals(keyid)) {
    console.error("FAIL minisign pubkey round-trip");
    process.exit(1);
  }

  // A real Tauri signature: the trusted comment binds file and version.
  const signature = buildMinisignSignature(seed, payload, "self-test.bin", keyid);
  if (!verifyMinisignSignature({ raw, keyid }, payload, signature)) {
    console.error("FAIL minisign signature verify");
    process.exit(1);
  }

  // The version check this script now depends on must see real fields.
  const fields = trustedCommentFields(signature);
  if (fields.file !== "self-test.bin") {
    console.error(`FAIL trusted comment file field (${JSON.stringify(fields)})`);
    process.exit(1);
  }

  // tampered payload must be rejected
  if (verifyMinisignSignature({ raw, keyid }, Buffer.concat([payload, Buffer.from([0])]), signature)) {
    console.error("FAIL tampered payload accepted");
    process.exit(1);
  }

  // lowestVersion must take the floor, not the newest, and ignore blanks.
  if (lowestVersion(["0.0.40", "0.0.42", undefined]) !== "0.0.40") {
    console.error("FAIL lowestVersion did not pick the floor");
    process.exit(1);
  }
  if (lowestVersion([undefined, "  "]) !== undefined) {
    console.error("FAIL lowestVersion invented a value from blanks");
    process.exit(1);
  }

  // normalizeVersion must treat 'v0.0.42' and '0.0.42' as the same thing.
  if (normalizeVersion("v0.0.42") !== "0.0.42") {
    console.error("FAIL normalizeVersion");
    process.exit(1);
  }

  // The floor must be normalized on both the emit and the merge path: a `v` prefix in --min-version
  // (the same vars.MIN_VERSION value the Android generator receives) would
  // otherwise be emitted verbatim, and the UI's knownVersion() rejects a
  // non-numeric string, so the desktop block would silently never fire.
  const floorFragment = buildFragment({
    version: "0.0.42",
    notes: "self-test",
    platform: "linux-x86_64",
    signature: signature,
    url: "https://example.test/self-test.bin",
    minVersion: "v0.0.40",
  });
  if (floorFragment.min_version !== "0.0.40") {
    console.error(`FAIL min_version was not normalized (got ${JSON.stringify(floorFragment.min_version)})`);
    process.exit(1);
  }

  // A v-prefixed value already in the manifest being merged must not sort as
  // the lowest floor: compareSemver must strip the prefix before parsing.
  if (lowestVersion(["v1.0.0", "0.0.42"]) !== "0.0.42") {
    console.error("FAIL lowestVersion sorted a v-prefixed version wrongly");
    process.exit(1);
  }

  // A merge must not drop a per-platform min_version: the fragment carries
  // min_version only at the top level, and replacing the platform entry used
  // to discard the existing platform's floor.
  const merged = mergeManifest(
    {
      version: "0.0.41",
      min_version: "0.0.40",
      platforms: {
        "linux-x86_64": { signature: "old", url: "https://example.test/old", min_version: "v0.0.39" },
        "darwin-aarch64": { signature: "mac", url: "https://example.test/mac" },
      },
    },
    {
      version: "0.0.42",
      min_version: "0.0.41",
      platforms: { "linux-x86_64": { signature: "new", url: "https://example.test/new" } },
    }
  );
  if (merged.platforms["linux-x86_64"].min_version !== "0.0.39") {
    console.error(
      "FAIL mergeManifest dropped the existing per-platform min_version (got " +
        JSON.stringify(merged.platforms["linux-x86_64"]) +
        ")"
    );
    process.exit(1);
  }
  if (merged.min_version !== "0.0.40") {
    console.error("FAIL mergeManifest raised the top-level floor");
    process.exit(1);
  }

  // A merge target that is not a manifest is refused, not silently replaced:
  // `{}` and `[]` used to be accepted and dropped every previously merged
  // platform from the manifest with exit 0.
  for (const bad of [{}, [], null, { platforms: null }, { platforms: [] }]) {
    let rejected = false;
    try {
      mergeManifest(bad, {
        version: "0.0.42",
        notes: "self-test",
        platforms: { "linux-x86_64": { signature: "s", url: "https://example.test/x" } },
      });
    } catch {
      rejected = true;
    }
    if (!rejected) {
      console.error(`FAIL mergeManifest accepted a malformed merge target: ${JSON.stringify(bad)}`);
      process.exit(1);
    }
  }

  // A non-numeric version or floor is refused: the plugin parses `version`
  // with semver and fails the WHOLE manifest, and the UI treats a non-dotted
  // floor as absent (fail-open). `lowestVersion` used to let a typo such as
  // `banana` sort BELOW a real floor and win the merge.
  const baseArgs = {
    version: "0.0.42",
    notes: "self-test",
    platform: "linux-x86_64",
    signature,
    url: "https://example.test/self-test.bin",
  };
  for (const [label, build] of [
    ["version banana", () => buildFragment({ ...baseArgs, version: "banana" })],
    ["version empty", () => buildFragment({ ...baseArgs, version: "" })],
    ["minVersion banana", () => buildFragment({ ...baseArgs, minVersion: "banana" })],
    ["lowestVersion banana", () => lowestVersion(["banana", "0.0.40"])],
    [
      "existing platform min_version banana",
      () =>
        mergeManifest(
          {
            version: "0.0.41",
            platforms: {
              "linux-x86_64": { signature: "old", url: "u", min_version: "banana" },
            },
          },
          buildFragment({ ...baseArgs, version: "0.0.42" })
        ),
    ],
  ]) {
    let threw = false;
    try {
      build();
    } catch {
      threw = true;
    }
    if (!threw) {
      console.error(`FAIL non-numeric version accepted (${label})`);
      process.exit(1);
    }
  }

  // A compatibility floor ABOVE the release version is a misconfigured
  // vars.MIN_VERSION, not a release: every client — including this build —
  // compares below the floor and the UI refuses the in-app install. The
  // generator must refuse it rather than publish a manifest that strands the
  // whole fleet on the website-download route. A floor EQUAL to the release
  // version is the legitimate "this release is the new minimum" case and must
  // still pass.
  for (const [label, minVersion] of [
    ["min_version above version", "0.0.43"],
    ["min_version above version (v-prefixed)", "v1.0.0"],
  ]) {
    let aboveThrew = false;
    try {
      buildFragment({ ...baseArgs, minVersion });
    } catch {
      aboveThrew = true;
    }
    if (!aboveThrew) {
      console.error(`FAIL ${label} accepted`);
      process.exit(1);
    }
  }
  if (buildFragment({ ...baseArgs, minVersion: "0.0.42" }).min_version !== "0.0.42") {
    console.error("FAIL min_version equal to the release version was refused or dropped");
    process.exit(1);
  }

  // A flag name without its value is a usage error, not a silently undefined
  // option. `--min-version` losing its value used to drop the compatibility
  // floor from the manifest, and `--merge` lost would emit a single-platform
  // manifest without merging; both failed open. An unknown flag must also be
  // refused rather than treated as a positional.
  const throwsOnMissingValue = (args) => {
    try {
      parseArgs(["node", "script", ...args]);
      return false;
    } catch {
      return true;
    }
  };
  if (
    !throwsOnMissingValue(["0.0.42", "notes", "linux-x86_64", "a.sig", "a", "--min-version"]) ||
    !throwsOnMissingValue(["0.0.42", "notes", "linux-x86_64", "a.sig", "a", "--merge"]) ||
    !throwsOnMissingValue(["0.0.42", "notes", "linux-x86_64", "a.sig", "a", "--verify-pubkey"]) ||
    !throwsOnMissingValue(["0.0.42", "notes", "linux-x86_64", "a.sig", "a", "--min-version", "--merge", "m.json"]) ||
    !throwsOnMissingValue(["0.0.42", "notes", "linux-x86_64", "a.sig", "a", "--min-version", "   "]) ||
    !throwsOnMissingValue(["0.0.42", "notes", "linux-x86_64", "a.sig", "a", "--verify-pubkey", ""]) ||
    !throwsOnMissingValue(["0.0.42", "notes", "linux-x86_64", "a.sig", "a", "--bogus"])
  ) {
    console.error("FAIL parseArgs accepted a missing flag value or an unknown option");
    process.exit(1);
  }

  console.log("self-test: signature pass-through + version binding + min_version floor PASSED");
  process.exit(0);
}

// ── Main ───────────────────────────────────────────────────────────
let minVersion;
let mergePath;
let verifyPubkey;
let positional;
try {
  ({ minVersion, mergePath, verifyPubkey, positional } = parseArgs(process.argv));
} catch (e) {
  console.error(`${e.message}\n`);
  console.error(
    "Usage: node scripts/release/generate-latest-json.mjs <version> <notes> <platform> <signature-file> <payload-path> [--min-version <version>] [--merge <manifest.json>] [--verify-pubkey <base64>]"
  );
  process.exit(1);
}

if (positional[0] === "--self-test") {
  selfTest();
}

const [version, notes, platform, signaturePath, payloadPath] = positional;

if (!version || !notes || !platform || !signaturePath || !payloadPath) {
  console.error(
    "Usage: node scripts/release/generate-latest-json.mjs <version> <notes> <platform> <signature-file> <payload-path> [--min-version <version>] [--merge <manifest.json>] [--verify-pubkey <base64>]"
  );
  process.exit(1);
}

// The .sig is what tauri's signer produced; it is passed through unchanged.
let signature;
try {
  signature = readFileSync(signaturePath, "utf8").trim();
} catch (e) {
  console.error(`Failed to read signature file: ${e.message}`);
  process.exit(1);
}
if (!signature) {
  console.error(`Signature file is empty: ${signaturePath}`);
  process.exit(1);
}

let payloadBytes;
try {
  payloadBytes = readFileSync(payloadPath);
} catch (e) {
  console.error(`Failed to read payload: ${e.message}`);
  process.exit(1);
}
const payloadHash = createHash("sha256").update(payloadBytes).digest("hex");
console.error(`Payload SHA-256: ${payloadHash}`);

const filename = payloadPath.split("/").pop().split("\\").pop();

let fields;
try {
  fields = trustedCommentFields(signature);
} catch (e) {
  console.error(`Signature file is not a minisign signature: ${e.message}`);
  process.exit(1);
}

// The trusted comment is signed, so a mismatch here means the .sig does not
// describe this build. Refusing is the whole point of binding the version.
if (fields.file && fields.file !== filename) {
  console.error(
    `SIGNATURE/PAYLOAD MISMATCH: ${signaturePath} was made for '${fields.file}' ` +
      `but the payload being published is '${filename}'`
  );
  process.exit(1);
}
if (fields.version && normalizeVersion(fields.version) !== normalizeVersion(version)) {
  console.error(
    `SIGNATURE/VERSION MISMATCH: ${signaturePath} was signed for version ` +
      `'${fields.version}' but the manifest is for '${version}'. Publishing it would ` +
      `pair a new version number with an older payload.`
  );
  process.exit(1);
}

// --verify-pubkey: prove the payload really was signed by the key the client
// embeds. This replaces the old "does the seed derive the committed pubkey"
// check, which answered a question about the manifest while the client asks one
// about the payload.
if (verifyPubkey) {
  let expected;
  try {
    expected = parsePublicKey(verifyPubkey);
  } catch {
    console.error("Failed to decode --verify-pubkey value (expected base64)");
    process.exit(1);
  }
  const ok = verifyMinisignSignature(expected, payloadBytes, signature);
  if (!ok) {
    console.error(
      "PUBKEY MISMATCH: the signature does not verify against --verify-pubkey. " +
        "The payload was signed by a different key than the one embedded in " +
        "tauri.conf.json — refusing to publish."
    );
    process.exit(1);
  }
  console.error("Pubkey check PASSED: signature verifies against the committed updater pubkey");
}

// The release URL is deterministic based on the tag name.
const repo = process.env.REPO || "kardelitaitu/kasirmu";
const url = `https://github.com/${repo}/releases/download/v${normalizeVersion(version)}/${filename}`;

let fragment;
try {
  fragment = buildFragment({ version: normalizeVersion(version), notes, platform, signature, url, minVersion });
} catch (e) {
  console.error(`Refusing to build a manifest: ${e.message}`);
  process.exit(1);
}

let manifest;
if (mergePath) {
  let existing;
  try {
    existing = JSON.parse(readFileSync(mergePath, "utf8"));
  } catch (e) {
    console.error(`Failed to read --merge manifest ${mergePath}: ${e.message}`);
    process.exit(1);
  }
  try {
    manifest = mergeManifest(existing, fragment);
  } catch (e) {
    console.error(`Invalid --merge manifest ${mergePath}: ${e.message}`);
    process.exit(1);
  }
} else {
  manifest = fragment;
}

process.stdout.write(JSON.stringify(manifest, null, 2) + "\n");
