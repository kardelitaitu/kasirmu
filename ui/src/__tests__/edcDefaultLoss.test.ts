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
// ── The EDC default is set, saved and lost (F28) ──────────────────────
//
// `TerminalPreferencesCard` renders a "Default EDC" select with a Test Connection button
// (`:114-117`). Choosing a terminal calls
//
//     hw.updateLocalPrefs({ defaultEdcTerminalId: v || undefined })
//
// which sets the field in memory. It is then NEVER PERSISTED, at any layer:
//
//   · `toHardwareSettingsDto` (useTerminalHardware.ts:110-128) omits it
//   · `fromHardwareSettingsDto` (:131-173) does not restore it
//   · the UI's `HardwareSettingsDto` (ui/src/api/settings.ts:103-119) has no field
//   · the shared `HardwareSettingsDto` (platform/core/src/settings_dto.rs:157,
//     re-exported by the bridge as settings::dto)
//     has no field either
//   · `TerminalProfile` (platform/core/src/terminal_profile.rs:55) has none
//
// So the operator picks a default terminal, the connection test SUCCEEDS, and the
// choice is gone after a reload. Worse, the settings key that LOOKS like its storage —
// `edc.default_terminal` — is declared and read by nothing (F27), and
// `docs/plans/_active/owner-question-2026-09-28-r4-r6-r7.md:51` states the value is
// "stored in register LocalPrefs (terminal_profile.json)", which no layer implements.
//
// PINNED, NOT FIXED. Carrying the value end to end is a five-layer change (UI type, both
// DTOs, the profile struct, and a migration for existing profiles), and it touches the
// desktop shell whose hardware commands are already flagged as an F-008/F-050 parity gap
// (api/settings.ts:128-132). That is a planned change, not a drive-by repair. What this
// file does is make the loss VISIBLE and stop the doc's claim being read as true.
//
// INVERT, DO NOT DELETE: when the field is carried, each case below flips to asserting
// the round trip, and this file becomes the proof the fix landed.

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

const HOOK = 'ui/src/hooks/useTerminalHardware.ts';
const UI_DTO = 'ui/src/api/settings.ts';
const SETTINGS_DTO = 'platform/core/src/settings_dto.rs';
const PROFILE = 'platform/core/src/terminal_profile.rs';

describe('the EDC default cannot survive a save/load (F28)', () => {
  it('the operator CAN set it (so this is a real control, not dead markup)', () => {
    // Guards the premise: if the control is removed, the finding is moot and this whole
    // file should go rather than keep pinning a lost field.
    expect(read('ui/src/features/settings/workspace-cards/TerminalPreferencesCard.tsx'))
      .toContain('defaultEdcTerminalId');
  });

  it('the write mapper drops it', () => {
    const hook = read(HOOK);
    const fn = hook.slice(hook.indexOf('function toHardwareSettingsDto'));
    const body = fn.slice(0, fn.indexOf('\n}'));
    expect(body, 'toHardwareSettingsDto now sends defaultEdcTerminalId — the field is ' +
      'being persisted; flip this pin to a round-trip assertion').not.toContain('defaultEdcTerminalId');
  });

  it('the read mapper drops it', () => {
    const hook = read(HOOK);
    const fn = hook.slice(hook.indexOf('function fromHardwareSettingsDto'));
    const body = fn.slice(0, fn.indexOf('\n}'));
    expect(body).not.toContain('defaultEdcTerminalId');
  });

  it('no DTO layer has a field to carry it', () => {
    // The FIELD, not the three letters. This case used to assert that the whole file
    // contained no "edc" anywhere, and that is not the property the finding is about:
    // on 2026-12-26 it fired on "Creditsaledto_serialize, Creditsettingsdto as
    // Genera-tedc-reditsettingsdto" -- the "edc" inside "generated"+"credit" -- while no
    // EDC field existed at any layer. A pin that reddens on an unrelated identifier is
    // noise, and noise is how a real field gets waved through. Normalising case and
    // separators matches default_edc_terminal_id and defaultEdcTerminalId alike.
    for (const f of [UI_DTO, SETTINGS_DTO, PROFILE]) {
      const src = read(f).toLowerCase().replace(/[_-]/g, '');
      expect(src, f + ' now carries an EDC default field').not.toContain('defaultedcterminalid');
    }
  });
});