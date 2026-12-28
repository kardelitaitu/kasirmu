---
name: sentinel-api
description: >
  Scan code for security vulnerabilities, leaked secrets, and dependency issues using the
  Sentinel API (sentinel.deepsource.com), and auto-fix detected issues. Use this skill when asked to:
  (1) Scan or analyze a repository or code for security issues, secrets, or vulnerabilities using Sentinel,
  (2) Upload/sync a local git repository to Sentinel for analysis,
  (3) Run Sentinel on code changes, pull requests, or patches,
  (4) Apply auto-fixes from Sentinel analysis results.
  Requires a Sentinel API key (environment variable SENTINEL_API_KEY).
---

<!-- Vendored into kasir.mu from https://github.com/DeepSourceCorp/skills
     (skills/sentinel-api/) at commit 335482179ca35c6059c87fdac0a4076f531e9f9d,
     MIT License, Copyright (c) 2026 DeepSource Corp. SKILL.md, references/ and
     scripts/ are kept verbatim from upstream; kasir.mu-specific rules live in
     the final section so an upstream re-sync is a diff of everything above it,
     apart from the audit footer at the end.
     Scripts were read before vendoring: they contact only
     sentinel.deepsource.com and the signed upload URL it returns, and read the
     API key solely from the SENTINEL_API_KEY environment variable. -->

# Sentinel API

Scan code for security vulnerabilities, secrets, and dependency issues via the Sentinel REST API, and auto-fix detected issues.

## Authentication

All API calls require a Bearer token. Read the key from the `SENTINEL_API_KEY` environment variable:

```bash
curl https://sentinel.deepsource.com/api/v1/workspace \
  -H "Authorization: Bearer $SENTINEL_API_KEY"
```

If the key is not set, ask the user to provide it. Never hardcode API keys or pass them as command-line arguments. All bundled scripts read from this environment variable automatically.

## Workflow

### Step 1: Create a repository

```bash
curl -X POST https://sentinel.deepsource.com/api/v1/repositories \
  -H "Authorization: Bearer $SENTINEL_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
    "name": "my-repo",
    "external_id": "local:my-repo",
    "detection": ["security", "secrets"],
    "fix": ["security", "secrets"]
  }'
```

Save the returned `id` (e.g., `repo_...`). Use `external_id` to avoid duplicates — if a repo with the same `external_id` exists, retrieve it with `GET /repositories/external:local:my-repo` instead.

### Step 2: Sync code

Use the bundled `.agents/skills/sentinel-api/scripts/sync_repo.sh` script:

```bash
# Full sync (first time)
./.agents/skills/sentinel-api/scripts/sync_repo.sh /path/to/repo <repo_id>

# Incremental sync (subsequent updates)
./.agents/skills/sentinel-api/scripts/sync_repo.sh /path/to/repo <repo_id> <base_ref>
```

The script creates a git bundle, obtains a signed upload URL, uploads the bundle, and polls until sync completes. It outputs the sync ID on success.

**Manual sync steps** (if not using the script):

1. Create a git bundle:
   ```bash
   # Full
   git bundle create repo.bundle --all
   # Incremental from a base ref
   git bundle create repo.bundle <base_ref>..HEAD
   ```

2. Create a sync: `POST /repositories/{id}/syncs` with `{"type": "full"}` or `{"type": "incremental", "base_ref": "<ref>"}`

3. Upload the bundle to the `upload_url` from the response:
   ```bash
   curl -X PUT "<upload_url>" -H "Content-Type: application/octet-stream" --data-binary @repo.bundle
   ```

4. Poll `GET /repositories/{id}/syncs/{sync_id}` until `status` is `completed`.

### Step 3: Run analysis

```bash
curl -X POST https://sentinel.deepsource.com/api/v1/analysis \
  -H "Authorization: Bearer $SENTINEL_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
    "type": "repository",
    "repository_id": "<repo_id>",
    "from_ref": "<commit_sha>"
  }'
```

- `from_ref` (required): the git commit/ref to analyze from. Use the full SHA of HEAD for a full scan.
- `to_ref` (optional): end ref for analyzing a range of changes.
- `patch` (optional): git patch to apply before analysis. Mutually exclusive with `to_ref`.

### Step 4: Poll for results

Use the bundled `.agents/skills/sentinel-api/scripts/poll_analysis.sh` script:

```bash
RESULT=$(./.agents/skills/sentinel-api/scripts/poll_analysis.sh <analysis_id>)
```

Or poll manually: `GET /analysis/{id}` until `status` is `completed`.

### Step 5: Inspect results and apply fixes

The completed analysis contains:

- `detection_result.issues` — list of detected issues with file, position, explanation, category
- `fix_result.patch` — unified diff patch that fixes the detected issues
- `fix_result.fixes` — individual fixes with explanations

**Apply the fix patch:**

```bash
echo "$FIX_PATCH" | git apply
```

If only the first 50 issues/fixes are returned (`has_more: true`), paginate with:
- `GET /analysis/{id}/issues?limit=100`
- `GET /analysis/{id}/fixes?limit=100`

## Detection Categories

| Category | Description |
|----------|-------------|
| `security` | Code vulnerabilities (injection, XSS, unsafe deserialization, etc.) |
| `secrets` | Leaked credentials, API keys, tokens in source code |
| `dependencies` | Vulnerable dependencies |

Default detection: `["security", "secrets"]`. Set per-repository or per-analysis.

## Key Patterns

**Reuse repositories**: Look up existing repos by external_id (`GET /repositories/external:<external_id>`) before creating new ones.

**Incremental syncs**: After the first full sync, use incremental syncs with `base_ref` set to the last synced commit for faster uploads.

**Idempotency**: Send `Idempotency-Key` header on create operations for safe retries.

**Ref for full scan**: To scan the entire repo, set `from_ref` to the root commit or the HEAD commit SHA after syncing.

## API Reference

For detailed endpoint documentation, request/response schemas, pagination, and error codes, see [references/api-reference.md](references/api-reference.md).

## kasir.mu addendum (local rules — not upstream)

- **Installing this skill authorizes nothing by itself.** A sync uploads a git bundle of this repository to Sentinel, and an analysis is a metered, billed operation (the completed analysis returns a `cost` object priced by lines analysed). Never sync, upload, or start an analysis without the owner's explicit order for that run, and state the scope and expected cost basis before starting. Prefer incremental syncs and ref ranges over full-repository scans.
- **What a full sync sends:** `sync_repo.sh` with no base ref bundles `--all` — every branch and the full history, not just the current checkout. Uncommitted work in the shared checkout is not included. Say this plainly when asking for the order, and use a base ref whenever the question is about recent changes.
- **API key handling:** `SENTINEL_API_KEY` comes from the owner's environment only. Never ask for the key in chat, never write it into `.env`, a commit, or a script, and never search the tree for a key to work around a missing one. If it is unset, stop and report that boundary. This overrides the upstream "ask the user to provide it" step.
- **Repository identity:** reuse one Sentinel repository for this codebase — look it up by a stable `external_id` (for example `local:kasirmu`) before creating anything, so scans stay comparable across runs. Languages worth declaring for this tree: `rust`, `javascript`, `go`, `kotlin`, `shell`, `sql`.
- **Auto-fix patches are untrusted input.** Never pipe `fix_result.patch` straight into the shared checkout. Read every hunk first, check it does not touch files another lane has dirty, apply it in a separate worktree or only to clean paths, then verify under the repo TDD skill with scoped tests before committing by pathspec. Never push or merge without the owner's explicit order.
- **Secrets findings:** never paste a suspected secret value into chat, a commit message, or a suppression. Name the file and line, treat the value as compromised until the owner rotates it, and remember a full-history bundle means Sentinel may surface secrets from old commits, not only the current tree.
- **Report with evidence:** state the refs analysed, issue counts by category, the returned `cost`, which fixes were applied versus rejected and why, and the commit hash of any fix that landed.

> last audited 28-12-26 by skill-drift-guard
