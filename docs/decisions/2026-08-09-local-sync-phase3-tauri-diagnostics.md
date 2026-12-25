<!-- Audited — full stamp history: docs/records/audits/decisions-2026-08-09-local-sync-phase3-tauri-diagnostics-audit-stamps.md -->

# Phase 3 — Tauri Sync Diagnostics

**Date:** 2026-08-09
**Scope:** Debug Tauri sync invocation and UI hydration
**Status:** Implemented

## Problem

The shared `useCloudSync` hook — since REMOVED (see the audit stamp above; `docs/records/releases/CHANGELOG-0.0.34.md:181` records "Dead code removal: `useCloudSync` hook and sync/settings API surface removed (UI refactor)") — refused to call the real `sync_run_scoped` command when its localStorage copy of the server URL was empty. Debug auto-provisioning writes the URL and API key to the Tauri settings database, so this stale UI guard could make a working persisted configuration appear idle and hide the backend's explicit diagnostic result.

## Decision

`sync_run_scoped` is the authority for whether sync is configured, enabled, authenticated, and reachable. The hook now always delegates to it when a run is requested; the unconditional call lives on in `SyncSection.tsx:469`, and the production wiring is live: `DataSyncScreen.tsx:57` renders `<SyncSection>` and passes `syncRun={draft.syncRun}` at `:94`, from `useDataSyncDraft.ts:216`. It continues to display the returned `synced`, `failed`, and `error` fields and refreshes the authoritative pending count. The localStorage URL remains UI hydration state and is still used for connection probes and destructive pulls, which require a user-supplied candidate URL.

## Regression coverage

The hook test now proves that an empty localStorage URL still invokes `sync_run`, accepts a successful persisted-backend result, updates the status to online, and emits the success toast.

This keeps the repair scoped: no credentials are exposed, no database schema changes are required, and the existing Tauri command contract remains unchanged.

> last audited 11-10-26 by docs-auditor
