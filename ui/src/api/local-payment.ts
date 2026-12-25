// ── Local payment methods (regional slice 6) ────────────────────────
//
// Specta money slice 1 (2026-12-25): command functions and wire DTOs
// are generated from Rust (generated/tablet.ts; both shells register
// the same commands). Generated calls route through loggedInvoke.
//
// The generated `EffectivePaymentRail` exposed a real wire/UI mismatch:
// Rust serializes `railCode` / `isEnabled` (camelCase), while every UI
// consumer and the dev mock used `rail_code` / `is_enabled`. The public
// `LocalPaymentRail` below is therefore a normalized UI shape derived
// from the generated wire type, and the wrappers translate at this
// boundary — consumers keep the snake_case draft vocabulary, the wire
// stays generated and exact. `scope` narrows the generated
// `ConfigScope` to the two provenances this surface constructs
// (location / legal_entity).

import { commands } from './generated/tablet';
import type {
  ConfigScope,
  EffectivePaymentRail,
  LocalPaymentRailArgs_Deserialize,
} from './generated/tablet';

/** Who supplied an effective payment rail on this surface. */
export type PaymentRailScope = Extract<ConfigScope, 'location' | 'legal_entity'>;

/**
 * One effective payment rail for a location, normalized for UI use:
 * the MARKET surface — which rails exist, what they are called,
 * whether the site offers them. Deliberately carries NO tier answer:
 * `supports_qris` is a tier capability from the license layer, never
 * derivable from these rows, and no gateway credential can appear in
 * `parameters` (the backend write path rejects credential-shaped keys).
 */
export type LocalPaymentRail = Omit<
  EffectivePaymentRail,
  'railCode' | 'isEnabled' | 'scope'
> & {
  /** Stable rail code (e.g. `qris`, `va-bca`). */
  rail_code: EffectivePaymentRail['railCode'];
  /** Whether the scope offers the rail. */
  is_enabled: EffectivePaymentRail['isEnabled'];
  /** Who answered: the market default (legal entity) or the site. */
  scope: PaymentRailScope;
};

/**
 * One rail in the card's replace-set submission. The generated type
 * keeps the Rust DTO's snake_case/camelCase alias contract; existing
 * callers send snake_case.
 */
export type LocalPaymentRailArgs = LocalPaymentRailArgs_Deserialize;

function normalizeRail(row: EffectivePaymentRail): LocalPaymentRail {
  return {
    rail_code: row.railCode,
    label: row.label,
    is_enabled: row.isEnabled,
    scope: row.scope === 'location' ? 'location' : 'legal_entity',
    parameters: row.parameters,
  };
}

/** Get the effective payment rails for one location (ADR #7 scoped,
 *  gated `settings:read` server-side). */
export const getLocalPaymentMethodsScoped = async (
  sessionToken: string,
  locationId: string,
): Promise<LocalPaymentRail[]> => {
  const rows = await commands.getLocalPaymentMethodsScoped(locationId, sessionToken);
  return rows.map(normalizeRail);
};

/** Replace the location's rail list (the card's whole-list write) and get
 *  the freshly effective surface back (gated `settings:edit` server-side). */
export const setLocalPaymentMethodsScoped = async (
  sessionToken: string,
  locationId: string,
  rails: LocalPaymentRailArgs[],
): Promise<LocalPaymentRail[]> => {
  const rows = await commands.setLocalPaymentMethodsScoped(locationId, rails, sessionToken);
  return rows.map(normalizeRail);
};

// ── The qris rail's static-QR payload (agents-5 R2) ─────────────────
//
// Key inside the per-rail `parameters` bag carrying the merchant's
// static EMVCo QRIS string. It is market metadata — the same code the
// printed counter poster encodes, scannable by anyone — never a
// credential, which is the distinction the backend's
// FORBIDDEN_PARAMETER_FRAGMENTS guard enforces on this exact bag.

export const STATIC_QR_PARAM = 'static_qr_payload';

/** Read the payload from a rail's parameters JSON; malformed or absent
 *  reads as null ("not configured") — the fail-open truth. */
export function readStaticQrPayload(parameters: string): string | null {
  try {
    const parsed: unknown = JSON.parse(parameters);
    if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
      const value = (parsed as Record<string, unknown>)[STATIC_QR_PARAM];
      return typeof value === 'string' && value.length > 0 ? value : null;
    }
  } catch {
    /* malformed bag */
  }
  return null;
}

/** Write the payload into a parameters bag, preserving every other key
 *  (an empty value removes the key). A malformed incoming bag is NOT
 *  silently replaced — the backend rejects malformed bags too, so the
 *  first honest save must be a deliberate repair. */
export function writeStaticQrPayload(parameters: string, value: string): string {
  let parsed: Record<string, unknown>;
  try {
    const raw: unknown = JSON.parse(parameters);
    if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return parameters;
    parsed = raw as Record<string, unknown>;
  } catch {
    return parameters;
  }
  if (value.length === 0) delete parsed[STATIC_QR_PARAM];
  else parsed[STATIC_QR_PARAM] = value;
  return JSON.stringify(parsed);
}
