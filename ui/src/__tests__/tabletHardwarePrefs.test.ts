/**
 * @vitest-environment node
 *
 * This file's entire import graph is free of browser globals (no render, no
 * `document`/`window`/`localStorage`), so it does not need a jsdom window. Vitest
 * spawns a fresh jsdom per test FILE, which measured ~0.4-0.9s each; under the node
 * environment the same files report `environment: 0ms`.
 *
 * Do not copy this directive onto a file that renders or touches browser state —
 * it will fail with "document is not defined" rather than silently degrade.
 */
// ── The tablet drops local prefs the desktop carries (F29) ────────────
//
// `TerminalPreferencesCard` renders four operator controls — sound volume, dark
// mode, scale auto-zero, and a default EDC terminal. All four are LOST, but by
// DIFFERENT causes, and that distinction is the finding:
//
//   · soundVolume / darkMode / scaleAutoZero — the DTO carries them and the bridge
//     persists them (platform/core/src/settings_dto.rs:262-264). The TABLET write USED to hand-build its profile
//     from five fields plus `..Default::default()`
//     (apps/mobile-tauri/src/commands/settings.rs:685-692), replacing the operator's
//     values with the struct defaults — volume 80, dark off, auto-zero on. FIXED
//     2026-12-26 by a040c7939 (settings bridge shims): the write is the bridge body,
//     TerminalProfile::from(args), pinned inverted below.
//   · defaultEdcTerminalId — absent from every layer (F28).
//
// The tablet's READ is worse: `get_hardware_settings_scoped` (:649-655) returns five
// hardcoded store settings and NEVER READS the profile JSON it just wrote. So even a
// correctly-stored profile would not come back.
//
// THE TWO SHELLS DISAGREE. The bridge's `From<HardwareSettingsDto> for TerminalProfile`
// (platform/core/src/settings_dto.rs:247-267) carries all three local prefs, and its read goes through
// `HardwareSettingsDto::from(profile)` (settings.rs:314). Desktop therefore keeps the
// values; tablet resets them. Same DTO, same table, two behaviours.
//
// Why it is invisible: `handleSave` clears the dirty flag on resolve
// (TerminalPreferencesCard.tsx:146-147), so the screen says saved and the slider looks
// applied until the next load. That is the F18 shape — a control that reports success
// while the runtime discards the value.
//
// PARTLY FIXED. The WRITE was repaired on 2026-12-26 (a040c7939 adopted the bridge
// body), so its case is inverted and now pins the carried values. The READ still never
// consults the profile it wrote — that case stays a pin, because a correctly stored
// profile still would not come back.

import { describe, expect, it } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

// Anchor on this file's own location (ui/src/__tests__/) rather than on
// process.cwd() plus marker files: the cwd varies with how vitest is invoked,
// and marker files move -- the settings DTO this file reads moved from
// crates/kasirmu-bridge/src/settings/dto.rs to platform/core/src/settings_dto.rs
// (2026-12-27, PR #160 ceiling repair), which broke root detection outright.
// This file runs under the node environment (see the directive at the top),
// so import.meta.url is a file: URL here.
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');
const read = (rel: string) => fs.readFileSync(path.join(ROOT, rel), 'utf-8');

const TABLET = 'apps/mobile-tauri/src/commands/settings.rs';
const DTO = 'platform/core/src/settings_dto.rs';

/** The body of a `pub async fn <name>` up to the next top-level `}` line. */
function fnBody(src: string, name: string): string {
  const start = src.indexOf('pub async fn ' + name);
  if (start < 0) return '';
  const open = src.indexOf('{', start);
  let depth = 0;
  for (let i = open; i < src.length; i += 1) {
    if (src[i] === '{') depth += 1;
    else if (src[i] === '}') {
      depth -= 1;
      if (depth === 0) return src.slice(open, i + 1);
    }
  }
  return src.slice(open);
}

describe('tablet hardware settings carry the local prefs (F29)', () => {
  it('the shared DTO DOES carry them (guards the premise of the finding)', () => {
    // If the DTO stopped carrying them, the two shells would agree and this whole
    // file would be pinning a shared bug rather than a disagreement.
    const dto = read(DTO);
    const from = dto.slice(dto.indexOf('impl From<HardwareSettingsDto> for TerminalProfile'));
    expect(from).toContain('sound_volume: dto.sound_volume');
    expect(from).toContain('dark_mode: dto.dark_mode');
    expect(from).toContain('scale_auto_zero: dto.scale_auto_zero');
  });

  it('the tablet WRITE carries them through TerminalProfile::from(args)', () => {
    const body = fnBody(read(TABLET), 'set_hardware_settings_scoped');
    expect(body, 'the tablet write function was not found — extraction has drifted')
      .not.toBe('');
    // INVERTED 2026-12-26 (a040c7939 adopted the bridge body): the write no longer
    // hand-builds a five-field profile, so it no longer resets stored prefs.
    expect(
      body,
      'the tablet write stopped converting the DTO into a full profile - the reset is back',
    ).toContain('TerminalProfile::from(args)');
    expect(body).not.toContain('TerminalProfile::default()');
    for (const f of ['sound_volume', 'dark_mode', 'scale_auto_zero']) {
      expect(
        body,
        `the tablet write hand-sets ${f} again instead of trusting the full DTO`,
      ).not.toContain(f + ':');
    }
  });

  it('the tablet READ never consults the profile it wrote', () => {
    const body = fnBody(read(TABLET), 'get_hardware_settings_scoped');
    expect(body).not.toBe('');
    for (const f of ['sound_volume', 'dark_mode', 'scale_auto_zero', 'profile_json']) {
      expect(body, `the tablet read now returns ${f} — invert this pin`).not.toContain(f);
    }
  });
});