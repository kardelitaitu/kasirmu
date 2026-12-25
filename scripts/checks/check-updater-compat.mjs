#!/usr/bin/env node
// ── kasir.mu Updater Client Compatibility Check (AUDIT-28 RELEASE-04) ─────
//
// End-to-end proof that signatures produced by `scripts/release/generate-latest-json.mjs`
// are accepted by the REAL Tauri updater client verification code path:
//
//   1. BUILD — compiles `scripts/updater-compat-check`, a Rust harness that
//      replicates tauri-plugin-updater 2.10.1 `verify_signature` line-for-line
//      using the SAME pinned crates the client resolves (minisign-verify
//      =0.2.5, base64 0.22 — both pinned in the harness Cargo.toml).
//   2. FIDELITY — a signature + pubkey produced by the REAL tauri-cli 2.11.1
//      (committed fixture) must VERIFY through the harness. This proves the
//      harness is faithful to the real toolchain (not just self-consistent).
//   3. GENERATE SCRIPTS — a fresh test keypair signs a dummy installer via
//      `generate-latest-json.mjs`; the harness must accept that signature.
//      If it is accepted here — by the exact crate the real client runs — it
//      will be accepted by the real updater client.
//   4. TAMPER REJECTION — a single flipped byte must be REJECTED.
//
// This closes the RELEASE-04 key-format compatibility loop end to end.
//
// Usage:
//   node scripts/checks/check-updater-compat.mjs
//   node scripts/checks/check-updater-compat.mjs --no-build   (use prebuilt harness)
//   node scripts/checks/check-updater-compat.mjs --keep-temp  (inspect temp workdir)
//   node scripts/checks/check-updater-compat.mjs --self-test  (wiring subset, honest skips)
//
// Exit codes:
//   0 — all checks passed (under --self-test: every check that could run passed)
//   1 — a check failed
//   2 — usage/environment error (e.g. no cargo) — the BARE run's refusal. --self-test
//       never exits 2: a dead toolchain there is a PRINTED skip, not a crash, because
//       the mutation survey runs --self-test from a copy whose only defect may be a
//       missing linker (measured 2026-11-07: rust-lld could not open kernel32.lib,
//       mid-morning, with no commit between a green and a red survey).

import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import {
  buildMinisignPubkey,
  buildMinisignSignature,
  decodeMinisignSignature,
  parsePublicKey,
  testKeypair,
  verifyMinisignSignature,
} from "../updater-crypto.mjs";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..');
const HARNESS_DIR = join(ROOT, "scripts", "updater-compat-check");
const EXE = join(HARNESS_DIR, "target", "release", process.platform === "win32" ? "oz-updater-compat-check.exe" : "oz-updater-compat-check");
const FIXTURES = join(HARNESS_DIR, "fixtures");

let failures = 0;
let checksRun = 0; // census floor: gutted assertions must UNRUN, not pass vacuously
function check(name, cond, detail = "") {
  checksRun += 1;
  if (cond) {
    console.log(`  PASS  ${name}${detail ? ` — ${detail}` : ""}`);
  } else {
    failures += 1;
    console.error(`  FAIL  ${name}${detail ? ` — ${detail}` : ""}`);
  }
}

// ── Harness invocation ────────────────────────────────────────────────
// The harness takes base64 via FILES (very long base64 can exceed Windows
// command-line limits / get mangled by shell quoting) and writes a verdict
// file which is the SINGLE source of truth for the outcome (exit codes can
// be lost when PowerShell's $LASTEXITCODE is unset, e.g. if the native
// process fails to launch).
//
// Windows hardening learned empirically in this repo's sandbox:
//   * the harness exe must run from a path WITHOUT spaces — the repo path
//     "C:\My Script\oz-pos\..." breaks native launches via cmd/PowerShell,
//     so we copy the exe into the (space-free) temp workdir;
//   * a freshly copied exe can be briefly locked by AV scanning, so a run
//     that produces no verdict file is retried a few times.
// Each call gets its OWN subdirectory so pub/sig/verdict files can never
// collide or go stale across checks (a shared verdict file races with the
// previous call's spawn, which produced the spurious REJECTED/VERIFIED
// results seen before this fix).
let callCounter = 0;
function runHarness(pubkeyB64, signatureB64, installerPath, workdir) {
  callCounter += 1;
  const callDir = join(workdir, `call-${callCounter}`);
  mkdirSync(callDir, { recursive: true });
  const pubF = join(callDir, "pub.b64");
  const sigF = join(callDir, "sig.b64");
  const verdictF = join(callDir, "verdict.txt");
  writeFileSync(pubF, pubkeyB64);
  writeFileSync(sigF, signatureB64);
  const args = ["--pubkey-file", pubF, "--signature-file", sigF, installerPath, "--output", verdictF];
  let lastStatus = null;
  let lastError = "";
  for (let attempt = 0; attempt < 4; attempt += 1) {
    let r;
    if (process.platform === "win32") {
      const quoted = args.map((a) => `"${a}"`).join(" ");
      // `*> log` forces PowerShell to fully drain the native process's
      // streams; the verdict file remains the authoritative result.
      const logF = join(callDir, "run.log");
      const ps = `& "${workdirExe}" ${quoted} *> "${logF}"`;
      r = spawnSync("powershell.exe", ["-NoProfile", "-Command", ps], { encoding: "utf8", timeout: 60_000 });
    } else {
      r = spawnSync(workdirExe, args, { encoding: "utf8", timeout: 60_000 });
    }
    lastStatus = r.status;
    lastError = r.error?.message || "";
    if (existsSync(verdictF)) {
      return { status: lastStatus, error: lastError, verdict: readFileSync(verdictF, "utf8").trim() };
    }
    // No verdict file → the exe never actually ran (launch failure / AV
    // lock). Wait and retry; the final attempt reports the launch error.
    spawnSync(process.platform === "win32" ? "powershell.exe" : "true", process.platform === "win32" ? ["-NoProfile", "-Command", "Start-Sleep -Milliseconds 1500"] : [], { timeout: 10_000 });
  }
  return { status: lastStatus, error: lastError || "harness produced no verdict after retries", verdict: "" };
}

// Path of the harness exe copied into the (space-free) workdir.
// Initialized after the build step; see main().
let workdirExe = EXE;

// ── Main ──────────────────────────────────────────────────────────────
const argv = process.argv.slice(2);
const noBuild = argv.includes("--no-build");
const keepTemp = argv.includes("--keep-temp");
const selfTestMode = argv.includes("--self-test");

console.log("=== kasir.mu updater client compatibility check ===");
console.log(`Harness: ${EXE}`);

// 1. Build the harness (unless --no-build). The bare run REFUSES (exit 2) when the
// toolchain cannot answer — that is the live gate's honest behavior and it does not
// change. --self-test has a second correct shape: the same refusal becomes a PRINTED
// skip, and every phase that needs no Rust is still graded. A copy whose only defect
// is a missing linker stays measurable, and a skipped phase is never read as a pass —
// the summary names the subset.
let harnessReady = false;
if (!noBuild) {
  if (!existsSync(join(HARNESS_DIR, "Cargo.toml"))) {
    if (selfTestMode) {
      console.log("  (skip)  harness Cargo.toml missing — Rust phases skipped");
    } else {
      console.error("FATAL: harness Cargo.toml missing at " + join(HARNESS_DIR, "Cargo.toml"));
      process.exit(2);
    }
  } else {
    console.log("Building harness (cargo build --release)...");
    // Build environment: if sccache is not available on PATH, explicitly unset
    // RUSTC_WRAPPER so .cargo/config.toml's `rustc-wrapper = "sccache"` doesn't fail.
    const cargoEnv = { ...process.env };
    // Pin the harness's target dir to the path `EXE` already expects. A user-level
    // CARGO_TARGET_DIR (this machine sets one on an external volume) otherwise sends
    // the binary elsewhere and the check reports ENOENT on a build that SUCCEEDED --
    // a false red that only the presence of a stale binary hid.
    cargoEnv.CARGO_TARGET_DIR = join(HARNESS_DIR, "target");
    const sccacheProbe = spawnSync("sccache", ["--version"], { stdio: "ignore" });
    if (sccacheProbe.error || sccacheProbe.status !== 0) {
      cargoEnv.RUSTC_WRAPPER = "";
    }
    const b = spawnSync("cargo", ["build", "--release", "--manifest-path", join(HARNESS_DIR, "Cargo.toml")], {
      encoding: "utf8",
      cwd: HARNESS_DIR,
      timeout: 300_000,
      env: cargoEnv,
    });
    if (b.status !== 0) {
      if (selfTestMode) {
        const why = String(b.stderr || b.stdout || "").trim().split("\n").filter(Boolean).pop() || "unknown cargo failure";
        console.log(`  (skip)  Rust toolchain cannot build here — ${why}`);
        console.log("  (skip)  harness phases are the bare run's job: it refuses with exit 2");
      } else {
        console.error(b.stderr || b.stdout);
        console.error("FATAL: cargo build failed — cannot run compatibility check");
        process.exit(2);
      }
    } else {
      harnessReady = true;
    }
  }
} else {
  harnessReady = existsSync(EXE);
}

if (!harnessReady && !selfTestMode) {
  console.error(`FATAL: harness binary not found at ${EXE} (build failed?)`);
  process.exit(2);
}
if (!harnessReady) {
  console.log(`  (skip)  no harness binary at ${EXE} — Rust phases skipped`);
}

const workdir = keepTemp
  ? (() => {
      rmSync(join(ROOT, ".tmp-updater-compat"), { recursive: true, force: true });
      mkdirSync(join(ROOT, ".tmp-updater-compat"), { recursive: true });
      return join(ROOT, ".tmp-updater-compat");
    })()
  : mkdtempSync(join(tmpdir(), "oz-updater-compat-"));

// Windows: copy the harness into the space-free workdir before any run.
if (process.platform === "win32" && harnessReady) {
  const dest = join(workdir, "oz-updater-compat-check.exe");
  const { copyFileSync } = await import("node:fs");
  copyFileSync(EXE, dest);
  workdirExe = dest;
  console.log(`Copied harness to space-free path: ${dest}`);
}

try {
  // 2. FIDELITY: real tauri-cli 2.11.1 fixture must verify through the harness.
  console.log("\n[1/4] Real-signer fidelity (tauri-cli 2.11.1 fixture)");
  if (harnessReady) {
    const realPub = readFileSync(join(FIXTURES, "real-tauri-cli-2.11.1.pub"), "utf8").trim();
    const realSig = readFileSync(join(FIXTURES, "real-tauri-cli-2.11.1.sig"), "utf8").trim();
    const realInst = join(FIXTURES, "real-tauri-cli-2.11.1.installer.bin");
    const r1 = runHarness(realPub, realSig, realInst, workdir);
    // The verdict FILE is authoritative: the harness writes it via --output,
    // and on Windows the PowerShell wrapper's own exit code is always 0 even
    // when the native process rejects.
    check(
      "real tauri-cli signature verifies through the client's minisign-verify",
      r1.verdict === "VERIFIED",
      `verdict=${r1.verdict || "(none)"} ${r1.error || ""}`.trim()
    );
  } else {
    console.log("  (skip)  needs the Rust harness — the bare run grades this phase");
  }

  // 1b. The NODE verifier must also accept real signer output. This is the check
  // that was missing: the Node path derived the keyid from the raw key bytes,
  // which happens to be self-consistent for synthetic fixtures but wrong for
  // every real key, so it rejected genuine tauri-cli signatures while its own
  // self-test passed. Real fixture in, real verdict out — no harness needed.
  {
    const realPub = readFileSync(join(FIXTURES, "real-tauri-cli-2.11.1.pub"), "utf8").trim();
    const realSig = readFileSync(join(FIXTURES, "real-tauri-cli-2.11.1.sig"), "utf8").trim();
    const realInst = readFileSync(join(FIXTURES, "real-tauri-cli-2.11.1.installer.bin"));
    const realKey = parsePublicKey(realPub);
    check(
      "Node verifier accepts real tauri-cli signature (keyid from the pubkey blob, not the raw key)",
      verifyMinisignSignature(realKey, realInst, realSig) === true
    );
    // Guard the specific regression: for this real key the box keyid differs from
    // the raw prefix, so passing raw bytes must NOT verify. If a future fix starts
    // ignoring the keyid to "make things pass", the fixture above still passes but
    // this one flips to true — a keyid-blind verifier cannot tell keys apart.
    check(
      "Node verifier rejects the same signature when handed raw bytes (keyid is load-bearing)",
      verifyMinisignSignature(realKey.raw, realInst, realSig) === false
    );
  }

  // 3. GENERATE SCRIPTS: fresh keypair + generate-latest-json.mjs → harness accepts.
  console.log("\n[2/4] scripts/release/generate-latest-json.mjs output → real client verifier");
  const { seed, raw, keyid } = testKeypair();
  const testPubkeyB64 = buildMinisignPubkey(raw, keyid);
  const dummyInstaller = join(workdir, "dummy-installer.bin");
  writeFileSync(dummyInstaller, Buffer.concat([
    Buffer.from("kasir.mu fake installer payload for compat check\n"),
    Buffer.alloc(1024, 0x5a),
  ]));
  const version = "9.9.9";
  const notes = "updater-compat integration check";
  const platform = "linux-x86_64";
  // The generator no longer signs: it consumes the .sig a Tauri build wrote.
  // Stand in for tauri-cli's signer with the same minisign builder, writing the
  // signature beside the payload exactly as `cargo tauri build` does, and with
  // the SAME trusted-comment fields (`file:` and `version:`) the real signer
  // emits — a signature without the version binding would be refused by the
  // version check the generator now enforces.
  const testSigPath = `${dummyInstaller}.sig`;
  writeFileSync(
    testSigPath,
    buildMinisignSignature(
      seed,
      readFileSync(dummyInstaller),
      "dummy-installer.bin",
      keyid,
      { version }
    )
  );
  const gen = spawnSync(
    process.execPath,
    [
      join(ROOT, "scripts", "release", "generate-latest-json.mjs"),
      version, notes, platform, testSigPath, dummyInstaller,
      "--verify-pubkey", testPubkeyB64,
    ],
    { encoding: "utf8", timeout: 60_000 }
  );
  if (gen.status !== 0) {
    check("generate-latest-json.mjs ran successfully", false, (gen.stderr || gen.stdout || "").slice(0, 300));
  } else {
    check("generate-latest-json.mjs ran successfully", true);
    const manifest = JSON.parse(gen.stdout);
    const entry = manifest.platforms?.[platform];
    check("manifest has platform entry + signature", Boolean(entry?.signature));
    if (entry?.signature) {
      if (harnessReady) {
        // Feed the generated signature through the REAL client verifier.
        const r2 = runHarness(testPubkeyB64, entry.signature, dummyInstaller, workdir);
        check(
          "generated signature accepted by real client code path",
          r2.verdict === "VERIFIED",
          `verdict=${r2.verdict || "(none)"} ${r2.error || ""}`.trim()
        );
      }
      // The Node verifier must agree with the harness when the harness ran; without
      // it the check degrades honestly to Node-side acceptance and says so.
      const okNode = verifyMinisignSignature({ raw, keyid }, readFileSync(dummyInstaller), entry.signature);
      check(
        harnessReady
          ? "Node verifier agrees with the Rust harness"
          : "Node verifier accepts the generated signature (harness absent)",
        okNode === true
      );
      // Keyid in the signature must equal the pubkey keyid.
      const sigParts = decodeMinisignSignature(entry.signature);
      check("signature keyid matches pubkey keyid", sigParts.keyid.equals(keyid));
      // The committed tauri.conf.json pubkey must parse (minisign format).
      const confPubkey = JSON.parse(
        readFileSync(join(ROOT, "apps/desktop-tauri/tauri.conf.json"), "utf8")
      ).plugins.updater.pubkey;
      let committedKeyid = null;
      try {
        committedKeyid = parsePublicKey(confPubkey).keyid;
      } catch {
        /* handled below */
      }
      check("committed tauri.conf.json pubkey parses (minisign format)", Boolean(committedKeyid));
    }
  }

  // 4. TAMPER REJECTION: flip a byte → harness must reject.
  console.log("\n[3/4] Tamper rejection");
  if (harnessReady) {
    const tampered = join(workdir, "tampered.bin");
    const original = readFileSync(dummyInstaller);
    const tamperedBytes = Buffer.from(original);
    tamperedBytes[0] ^= 0xff;
    writeFileSync(tampered, tamperedBytes);
    // Re-sign the ORIGINAL bytes, then verify against TAMPERED bytes.
    const sigForOriginal = buildMinisignSignature(seed, original, "dummy-installer.bin", keyid);
    const r3 = runHarness(testPubkeyB64, sigForOriginal, tampered, workdir);
    // Rejection verdicts carry a reason suffix (e.g. "REJECTED: verify: ..."),
    // so match the prefix. Verification writes exactly "VERIFIED".
    check(
      "tampered installer rejected by real client code path",
      (r3.verdict || "").startsWith("REJECTED"),
      `verdict=${r3.verdict || "(none)"} ${r3.error || ""}`.trim()
    );
  } else {
    console.log("  (skip)  needs the Rust harness — the bare run grades this phase");
  }

  // 5. Self-tests of the Node scripts themselves.
  console.log("\n[4/4] Node script self-tests");
  for (const script of ["release/generate-latest-json.mjs", "verify/verify-updater-signature.mjs"]) {
    const s = spawnSync(process.execPath, [join(ROOT, "scripts", script), "--self-test"], {
      encoding: "utf8",
      timeout: 60_000,
    });
    check(
      `${script} --self-test`,
      s.status === 0,
      s.status === 0 ? (s.stdout || "").trim() : (s.stderr || "").slice(0, 200)
    );
  }

  console.log("\n=== RESULT ===");
  if (checksRun === 0) {
    failures += 1;
    console.error("FLOOR UNMET: no check ran — a harness that asserts nothing proves nothing.");
  }
  if (failures === 0) {
    if (selfTestMode) {
      console.log(harnessReady
        ? `SELF-TEST OK (${checksRun} checks, full run incl. Rust harness)`
        : `SELF-TEST OK (${checksRun} checks, toolchain-free subset) — the Rust-harness phases are skipped here by design, not passed; the bare run refuses (exit 2) without them.`);
    } else {
      console.log("ALL CHECKS PASSED — generated updater signatures are accepted by the real Tauri client verifier.");
    }
  } else {
    console.error(`${failures} check(s) FAILED.`);
  }
} finally {
  if (!keepTemp) {
    rmSync(workdir, { recursive: true, force: true });
  }
}

process.exit(failures === 0 ? 0 : 1);
