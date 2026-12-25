// Specta (2026-12-26): DTO types and command functions are generated
// from Rust (ui/src/api/generated/tablet.ts — both shells register the
// same four legal-entity commands with identical signatures).
// Generated calls route through loggedInvoke. Do not hand-mirror these
// DTOs here. `status` generates as `string` — the old hand union was
// narrower than the wire contract.

import { commands } from './generated/tablet';
import type {
  CreateLegalEntityArgs as GeneratedCreateLegalEntityArgs,
  LegalEntityDto,
  UpdateLegalEntityArgs as GeneratedUpdateLegalEntityArgs,
} from './generated/tablet';

/** Organization/Tenant legal business identity. */
export type LegalEntity = LegalEntityDto;
/** Arguments for creating a Legal Entity. */
export type CreateLegalEntityArgs = GeneratedCreateLegalEntityArgs;
/** Arguments for updating a Legal Entity. */
export type UpdateLegalEntityArgs = GeneratedUpdateLegalEntityArgs;

/** List Legal Entities for the authenticated Organization/Tenant. */
export const listLegalEntitiesScoped = (sessionToken: string): Promise<LegalEntity[]> =>
  commands.listLegalEntitiesScoped(sessionToken);

/** Get one Legal Entity for the authenticated Organization/Tenant. */
export const getLegalEntityScoped = (sessionToken: string, id: string): Promise<LegalEntity | null> =>
  commands.getLegalEntityScoped(id, sessionToken);

/** Create a Legal Entity for the authenticated Organization/Tenant. */
export const createLegalEntityScoped = (
  sessionToken: string,
  args: CreateLegalEntityArgs,
): Promise<LegalEntity> => commands.createLegalEntityScoped(args, sessionToken);

/** Update a Legal Entity for the authenticated Organization/Tenant. */
export const updateLegalEntityScoped = (
  sessionToken: string,
  args: UpdateLegalEntityArgs,
): Promise<LegalEntity> => commands.updateLegalEntityScoped(args, sessionToken);
