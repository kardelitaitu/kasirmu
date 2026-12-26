// ── Security: Key Rotation & Age ──────────────────────────────────
//
// Specta migration: DTOs are generated from Rust
// (generated/desktop.ts; desktop-only doors). Wire truth the hand
// mirrors got wrong: both shapes are snake_case (`has_key`,
// `created_at`, `age_days`; `key_name`, `key_bytes`) — the camelCase
// reading silently yielded undefined, so the key-age reminder never
// saw the backend value and always fell back to localStorage.

import { commands } from './generated/desktop';
import type {
  KeyRotationStatus_Serialize,
  RotationInfo as GeneratedRotationInfo,
} from './generated/desktop';

/** Metadata about the current encryption key (generated, snake_case wire). */
export type KeyRotationStatus = KeyRotationStatus_Serialize;

/** Result of a successful key rotation (generated, snake_case wire). */
export type RotationInfo = GeneratedRotationInfo;

/** Get the key rotation status (security:manage). The unscoped twin was
 * deleted in the Wave 5 census. */
export const getKeyRotationInfoScoped = (sessionToken: string): Promise<KeyRotationStatus> =>
  commands.getKeyRotationInfoScoped(sessionToken);

/**
 * Result of a rotation. There is deliberately NO wrapper for the old
 * `rotate_encryption_key`: that command was ungated and is deleted, and its one
 * and only front-end reference was the wrapper here. The type stays because it
 * is the declared response shape of the surviving gated command
 * `rotate_encryption_key_scoped`, which no screen calls yet — so key rotation has
 * no front door in this build. A scoped wrapper is a decision for an owner, not
 * a side effect of this commit.
 */
