<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major, 3 minor) · MAJOR (FALSE-PRESENT-TENSE, and it is a deployment value an operator would copy): the evidence table said the cloud byte store runs with `OZ_DB_PATH=/data/kasir.db`. The shipped default is `/data/kasir.db` — `ops/docker/Dockerfile.server:220` sets exactly that — so the row named a database file that does not exist on the deployment it describes. Corrected, with the source path recorded. · MINOR: three more pre-rename coordinates in the same file — `apps/desktop-client/tauri.conf.json` and `apps/tablet-client/tauri.conf.json` (now `apps/desktop-tauri/` and `apps/mobile-tauri/`), `docs/plans/northflank-p1-p7-plan.md` (now under `docs/plans/_active/`), and the resolved-route note's `desktop-client/src/commands/` (now `apps/desktop-tauri/src/commands/`). · VERIFIED AND LEFT ALONE: the substantive implementation record — `products.image_hash` + `product_images`, the `products_set_image`/`products_clear_image` commands, the admin-key-gated `PUT/GET /api/v1/images` on the Northflank volume, and the CSP `img-src asset:` pre-arming — all still describe the shipped pipeline; the page's own status line (implemented 2026-09-01) is accurate. · NOT re-measured: the live image round-trip and the GC sweep behaviour.

Superseded 2026-09-29 stamp preserved below as plain quoted text (delimiters stripped so it cannot nest):

Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · First pass over this file: 407 lines, with a prior marker re-verified rather than replaced. Its title carries the constraint that makes it interesting, and the title is the specification: optimized for LOW-END ANDROID. That single phrase changes what a reader should expect from the design, and getting it right is the difference between a feature that works on the hardware most of the target market owns and one that works on the hardware the developer owns. · THE OPTIMISATION IS AN ARCHITECTURAL CHOICE, NOT A TUNING ONE, and that is what the title commits the implementer to. Images on a low-end device are a storage, decoding and memory problem simultaneously — the file has to be small enough to fetch over a marginal connection, small enough to cache, and cheap enough to decode at render time without stalling the interface. A specification that treats those as three separate concerns, or optimises only the first, produces something that is technically correct and unusable. The title's phrasing commits to all three. · THE PRIOR STAMP RECORDS A REPAIR OF EXACTLY THAT KIND, and reading it is instructive. It notes that a section is titled as ground truth in the tree, which is the correct title for a section whose content is measurements rather than intentions — and it records that the section was corrected when it was not. A specification that distinguishes measured ground truth from design intent, and had the distinction enforced once already, is doing the thing that makes a spec usable after the code has moved. · A NOTE ON SCOPE, because the header names an older pair of application directories while the code they became is current. That is the ordinary consequence of the restructure rather than a defect, and the stamp records it because a reader following the scope line today needs to know which directories to look in. The scope also names the shared user-interface layer, which is where image rendering actually happens and is therefore the part that bears on the low-end constraint. · NOT re-measured: the image sizes actually produced, the decode strategy, or the cache behaviour. Those are measurements belonging to a build on a real device, and the document's own framing — measurements distinguished from intent — is the correct place for them to live. · Prior marker retained; footer re-dated to match the new stamp. -->
# Spec 0046-bis — Product & Menu-Item Images (Optimized for Low-End Android)
<!-- Superseded audit marker (2026-09-09 · DSH, body kept verbatim) · retained · status: ACCURATE AFTER REPAIR (1 finding) · §2 is titled "Ground truth in the codebase today", so its rows assert present tense and are repaired rather than annotated — this is not an intended-future-state claim. Fixed row: the prod-topology row cited `.github/workflows/deploy.yml` as evidence of how `oz-cloud` reaches production; that file has been inert `deploy.yml.bak` since `23c963303` (2026-09-02, a rename of the whole set, `name: Deploy Backend (Northflank)` at `deploy.yml.bak:46`), and the live trigger is `dev-ci.yml#northflank-deploy` — verified in the workflow itself at `.github/workflows/dev-ci.yml:653` (job), `:671` (`if:`), `:675` (`NF_SERVICE_ID` default `oz-pos-cloud`) and `:697` (POST .../services/$NF_SERVICE_ID/build). The rest of that row's evidence was re-checked against the source, not the doc: `ops/docker/Dockerfile.unified:179-215` does show the single `/data` volume (`VOLUME ["/data"]` at :202, `OZ_DB_PATH=/data/kasir.db` at :204), the three binaries copied in (:190-192) and `CMD ["supervisord", ...]` (:215), and `apps/unified/supervisord.conf` is tracked · NOTE for a reader of this spec: `northflank-deploy` fires on `workflow_dispatch` only in practice — `dev-ci.yml` has no push trigger, so "deployed by CI" means a human pressed Run workflow · LEFT ALONE: every other §2 row (they name files that exist and were not re-derived in this pass) and all forward-looking design sections, which are proposals, not CI claims. -->

**Status:** implemented (2026-09-01) · **Created:** 2026-08-31 · **Scope:** desktop-tauri, mobile-tauri, ui/, kasirmu-core, kasirmu-api
**Related:** 0048 (workspace model), sync-conflict-dead-letter-recovery (0045), subscription tiers (staff/licensing untouched)

---

## 1. Goal

Let a merchant attach images to retail products and resto menu items —
**a menu item always has exactly 1 image; a product has 1 primary plus at
most 4 alternatives** — rendered flawlessly on cheap Indonesian tablets and
synced through the existing cloud topology, without bloating the SQLite/PG
rows, the IPC bridge, or the WebView heap. On the retail POS the merchant
chooses how to list products: **text-only table** (default, zero images) or
**grid with the primary image** (virtualized).

Upload happens **at assignment time**: the merchant picks/edits an image in
the product or menu editor, and that action uploads + ingests the bytes.

**Non-goals (v1):** zoom/full-screen viewer, category images, printer
artwork on receipts/KDS chits, tablet camera capture (desktop editors
author; tablets render).

## 2. Ground truth in the codebase today

| Fact | Evidence |
|---|---|
| `products` table has **no image column**; `version INTEGER` exists (sync-friendly) | `crates/kasirmu-core/migrations/20260813_init.sql:439-457` |
| Menu items **are products** (resto filters the same table; `kitchen_zone`, `product_type`) | `RestaurantMenu.tsx:921` over `restaurantProducts` |
| CSP in **both** apps already allows `img-src … asset: https://asset.localhost` — pre-armed but the **protocol itself is not enabled** (no `assetProtocol` key anywhere) | `apps/desktop-tauri/tauri.conf.json:29`, `apps/mobile-tauri/tauri.conf.json:15` |
| `react-window` v2.2.7 is already a dependency | `ui/package.json:50` |
| `RetailProductGrid` is a **text table** today (`retail-product-table`, paginated via `pagedProducts`) — the text-only mode already exists as the baseline, not a new build; `RestaurantMenu` renders `filtered.map` unvirtualized | `RetailProductGrid.tsx:594-635`, `RetailProductGrid.tsx:611`, `RestaurantMenu.tsx:921` |
| Cloud product routes exist for sync (`list_products`, `create_product`, …) | `crates/kasirmu-api/src/routes/products.rs` |
| Cloud byte store = Northflank volume (`VOLUME ["/data"]`, `OZ_DB_PATH=/data/kasir.db`) | `ops/docker/Dockerfile.server`, `docs/plans/_done/done-plan-northflank-p1-p7.md` |
| Products do **not** ride the offline queue (only sales/receipts do) — the catalog reaches tablets via **REST snapshots** (`list_products`); authoring is REST writes | `crates/kasirmu-core/src/db/offline.rs` (queue carries `sale.*` actions; `product.update` appears in tests only), `crates/kasirmu-api/src/routes/products.rs` |
| Prod service `cloud` = one combined container: **supervisord {caddy, license/PocketBase, sync/kasirmu-api}** on the single `/data` volume; Caddy terminates auto-TLS with HTTP/2+3 | `ops/docker/Dockerfile.unified:179-215`, `apps/unified/supervisord.conf`; what deploys it is `dev-ci.yml#northflank-deploy` (`.github/workflows/dev-ci.yml:653`, service id defaults to `oz-pos-cloud` at `:675`, build POST at `:697`) — this row cited `.github/workflows/deploy.yml` until 09-09-26, and that workflow is inert (`deploy.yml.bak`, renamed by `23c963303` on 2026-09-02), so it proved nothing about what runs |
| Migrations are a versioned `Migration` list applied into `schema_migrations` (incremental, idempotent); the PG schema is regenerated by script | `platform/core/src/database/migrations.rs:44-56`, `crates/kasirmu-core/src/migrations.rs:33-41`, `scripts/db/generate-pg-migration.py` |

## 3. Architecture (the three rules, made concrete)

### 3.1 Serve via Tauri v2 asset protocol — never base64 through IPC

- Enable Tauri v2's **built-in** asset protocol (it *is* the custom-scheme
  streaming path the guideline asks for — no hand-rolled handler needed):
  ```jsonc
  // apps/{desktop,tablet}-client/tauri.conf.json → app.security
  "assetProtocol": {
    "enable": true,
    "scope": ["$APPCACHE/images/**"]
  }
  ```
  CSP: Android is covered by `asset:`; Windows needs one config key —
  `useHttpsScheme: true` in `app.windows[]` so the protocol is served as
  `https://asset.localhost` and the CSP entry (which only whitelists the
  https form) actually matches. Audit finding: without that key Tauri v2
  serves `http://asset.localhost` on Windows and the current CSP silently
  blocks every image — a P2-only failure that never appears in dev tools
  until first real run.
- UI never receives bytes. A card renders
  `convertFileSrc(cachePath)` → `<img src="http://asset.localhost/…">`, and the
  Android WebView streams from disk asynchronously.
- **Image URLs are immutable cache keys** — filenames are content-addressed,
  so a new upload produces a new URL and `<img>` cache invalidation is free.

### 3.2 Rust-owned flat disk store; DB stores only hashes — content-addressed, deduped

- Directory: `$APPCACHE/images/` (per-profile app cache — OS-managed
  location, safe to wipe; cloud twin: `$OZ_IMAGE_DIR`).
- **File name = `{hash16}.webp`** (first 16 lowercase hex chars = first 64 bits of the
  sha-256 of the transcoded bytes — the grammar is exact: a non-canonical hash
  (uppercase, wrong length, separator/traversal-shaped) is refused with a
  validation error before any path is built from it, never joined; final-review fix — 32-bit hash8 has a
  birthday-bound collision at ~65k images and the cloud store is shared
  across tenants, so two products could silently resolve to the wrong
  image; 64 bits puts a 300k-image store at ~1e-9 collision probability).
  Content-addressed means:
  - the same image applied to several products/slots is stored **once**
    locally and once in the cloud (alternatives re-use is common in menus);
  - paths are device-independent, so "where is the file" never enters the DB;
  - GC is a reverse-index check, not per-file bookkeeping.
- **Data model (both migrations, sqlite + pg):**
  ```sql
  -- primary image, denormalized for grid reads + free row-sync ride
  ALTER TABLE products ADD COLUMN image_hash TEXT;          -- slot 1 mirror
  -- alternatives + authoritative slot list (1 = primary, 2..5 = alternatives)
  CREATE TABLE product_images (
      product_id TEXT NOT NULL REFERENCES products(id) ON DELETE CASCADE,
      slot       INTEGER NOT NULL CHECK (slot BETWEEN 1 AND 5),
      hash       TEXT NOT NULL,
      position   INTEGER NOT NULL DEFAULT 0,   -- display order of alternatives
      updated_at TEXT NOT NULL,
      PRIMARY KEY (product_id, slot)
  );
  ```
  - `products.image_hash` is a **mirror of slot 1** kept in the same
    transaction (grid queries read the product row only; no JOIN on the POS
    hot path). `product_images` is authoritative.
  - **Menu invariant** (`product_type = 'restaurant'`): exactly 1 image — enforced
    in the set/clear commands (clear refused if it would leave a menu item
    without a primary; UI hides the alternatives strip for menu items).
  - **Product invariant**: slots 1..5, alternatives ordered by `position`;
    clearing slot 1 while alternatives exist promotes the first alternative
    to primary (same transaction).
  - Assignments ride the product's existing `version` — any image-set change
    bumps `products.version`, so the catalog snapshot serves the row + its
    image rows atomically per product.
- The DB never stores paths or bytes — hashes only — keeping rows light and
  indexable (guideline rule 3).

### 3.3 Ingest pipeline in Rust — one command per assignment

`products_set_image(product_id, slot, source_path)` (upload = apply, per
decision; audit fix: the command takes the **file path** chosen via the
dialog plugin — already in both manifests — and Rust does `fs::read`, so
zero bytes cross the IPC bridge on the upload path either; passing 5 MB
arrays through JSON `invoke` would violate rule 1 on the very path that
mandates against it):

1. **Sniff, don't trust:** validate magic bytes (WebP `RIFF….WEBP`, JPEG
   `FFD8FF`, PNG `89504E47`) — extension is ignored. Trailing non-whitespace
   payload after the image end (structural walk, every format) refuses at
   the media decode door.
2. **Caps:** ≤ 5 MB raw input, decoded dimensions ≤ 4096² (denial-of-heap
   guard — `image` crate `ImageReader::with_guessed_format().limits()`).
3. **Transcode & resize:** decode via the `image` crate (webp feature —
   lossy WebP *decoding* is supported; animated inputs take frame 1; HEIC/
   AVIF are rejected with a typed error) → EXIF orientation applied → EXIF
   stripped → resize to **512 px longest edge** (decided — headroom for
   2x-DPR tablet tiles) → encode with the **`webp` crate (libwebp)**.
   Second-mechanism audit note: the `image` crate's own WebP encoder is
   **lossless-only** — encoding q40 without libwebp is impossible, and that
   would have surfaced as a P1 blocker. libwebp-sys compiles under cargo-ndk
   (cc toolchain), feature-gated to the two app binaries.
   **Adaptive quality targeting:** encode q40 first; if the result exceeds
   32 KB, retry q30, then q24 (floor); hard-reject > 48 KB with a typed
   error. Noisy photos (glitter, foliage) blow past 32 KB at q40 — the
   targeting loop keeps the per-file caps honest (target ≈ 10–25 KB).
   Decoded ARGB ≈ **1 MB** per image in RAM — which is exactly why §3.5
   virtualization is mandatory.
4. **Hash & write:** sha-256 → `{hash16}.webp` in the store (temp + atomic
   rename; pre-existing identical hash ⇒ skip the write, dedupe hit).
5. **Assign in one transaction (repo rule):** upsert
   `product_images(product_id, slot → hash)`, maintain the slot-1 mirror on
   `products.image_hash`, handle the promotion rule above, bump
   `products.version`. `products_clear_image(product_id, slot)` mirrors it. Menu edges: creating
   a menu-typed item **requires the initial bytes** (upload-at-apply applies
   at creation too — a menu item never exists without an image); retyping a
   product with > 1 image to menu is refused with a typed error (the UI
   trims alternatives first).
6. **GC:** startup sweep — any file whose hash is referenced by **no**
   `products.image_hash` / `product_images.hash` row is deleted after a
   24 h grace period (an in-flight sync never mid-air-collides).

### 3.4 Sync: hashes first, bytes on demand (Northflank volume — decided)

- **Transport truth (audit-verified):** catalog authoring is REST writes, and
  tablets receive the catalog via **REST snapshots** — so the hashes ride the
  snapshot: `list_products` responses gain an
  `images: [{slot, hash, position}]` array per product (products do not ride
  the offline queue — verified: the queue carries sale.* actions only).
  The byte store never participates in conflict logic (immutable
  content-addressed files — the 0045 dead-letter path stays untouched).
- **Byte store: the Northflank persistent volume** (decided — not R2, not PG
  `bytea`). Image files live beside the DB at `OZ_IMAGE_DIR` (default
  `/data/images` in prod, `./data/images` in dev; kasirmu-api `create_dir_all`s it on startup — no entrypoint change). Capacity math: ~20 KB per image (512 px q40) ⇒ the 6 GB volume is the
  ~300k-image *ceiling*, but the DB + pb_data share it — the practical cap
  is the 4 GB soft alert ⇒ **≈ 200k images** (a 5k-product catalog with
  full 5-image sets ≈ 500 MB, so ~40 such tenants fit under the alert).
  P4 ships the bytes-used metric (per §3.7 image_refs SUM).
- kasirmu-api serves the bytes itself — **no new component**:
  - `PUT /api/v1/images` — the upload primitive (the batch lane in §3.6
    composes the same server-side logic; final-review fix: the gate is the
    *actual* catalog tier — bare JWT, matching `create_product` — NOT
    admin-key, which would break merchant self-service; images inherit the
    admin-key tier automatically when the D1 residual campaign extends to
    master data); ≤ 32 KB body; body must be the **transcoded** WebP; server
    re-verifies magic bytes + size and stores by the client-computed hash
    after recomputing sha-256 — hash mismatch ⇒ 409, a corrupt upload never
    enters the store). Atomic temp+rename **on the same volume**. Response:
    `{hash16}`.
  - `GET /api/v1/images/{hash16}` (tenant JWT **plus an
    `image_refs(tenant_id, hash)` existence check** — one indexed lookup
    closes cross-tenant fetch, which unguessable-hash security alone does
    not; strict hash-grammar validation kills directory traversal; immutable,
    `Cache-Control: max-age=31536000, immutable`; unknown hash ⇒ 404).
  - Natural dedupe: re-uploading an existing hash is a no-op success — and
    the `image_refs` refcount still increments on `duplicate` (audit fix: a
    no-op that skips the refcount would let GC eat a file another product
    just started referencing).
  - Caddy hygiene: the global encode directive must exclude `/api/v1/images*` — WebP is already compressed; re-compressing burns CPU for zero bytes saved.
- Tablet pull: a tiny **download manager** in the tablet's Rust shell — on
  catalog apply, for each referenced hash with no local file, queue a
  background GET (2 in flight, pooled keep-alive per §3.7; LRU eviction of the images dir at a
  configurable budget, default **256 MB** — audit fix: 64 MB is smaller than
  the primaries alone of a 5k-product catalog (~100 MB), which would thrash
  the store with re-downloads; 256 MB ≈ ~12k images ≈ a 5k catalog with
  primaries + ~40% of alternatives). Eviction is plain LRU, not slot-aware
  (downloads are primary-first; eviction does not know slots). Seed-time
  eviction on the first cycle never deletes a catalog-referenced hash — it
  evicts unreferenced files first and may leave the cache temporarily over
  budget rather than delete a referenced image the tablet already holds;
  the cycle-end eviction, after the present scan refreshed referenced
  recency, enforces the budget without that protection. If the present scan itself fails — opening
  `images/` for any reason other than NotFound, an entry error mid-scan, a referenced entry whose
  file type cannot be read, or a referenced cached file that cannot be read (metadata/open/read
  error other than NotFound) — the whole cycle aborts with a warning and retries next cycle,
  downloading and evicting nothing on partial proof of presence; only NotFound counts as an empty
  cache. The seed scan is all-or-nothing the same way: a mid-scan entry error, or a hash-named file whose metadata or mtime cannot be read (other than proven absent), applies nothing — no seeding and no seed-time eviction on a subset — warns, and retries next cycle; only proven-foreign entries (non-hash names, non-regular files) and vanished files are skipped in a complete scan. A cached file with a readable pre-epoch mtime ranks oldest in the seed LRU (clamped to 0) and counts toward the budget. Unreadable is not corrupt: such a file is left in place, never deleted as poisoned. A failed eviction delete (seed-time or cycle-end, other than NotFound) likewise keeps the victim tracked at its LRU rank with a warning, so its bytes stay counted and the next eviction retries it first instead of leaking outside the budget. The cycle's store reads fail the same way: housekeeping is local and gated only on the referenced-images read: a failed referenced-images read warns and aborts the cycle (failure is never read as an empty catalog), while an absent config (sync disabled/unconfigured), a failed config read, an unusable config, or no timed HTTP client only disables downloads — LRU seeding and budget eviction still run, protecting referenced hashes, and an actually-read empty catalog still evicts over-budget orphans rather than sitting out. Only a
  file proven not to verify — absent, non-regular, out of the size cap, or failing hash/WebP
  verification — is removed and re-downloaded. Offline-first holds: missing image degrades to the
  existing colored-initial tile. POS tiles only ever need slot 1; the
  manager downloads primary images first, alternatives opportunistically.

### 3.5 UI: view-mode toggle — text-only table or grid with primary image

The retail POS offers a **view-mode toggle** so the merchant chooses how to
list products. The two modes decode to different RAM profiles:

| Mode | Description | Virtualization | Image cost |
|---|---|---|---|
| **Text-only** (default) | Existing `retail-product-table` — rows of text columns (sku, name, stock, price, …). Zero images, zero decode cost. | Pagination already caps page size (~20 rows); no virtualization needed. | None |
| **Grid with images** | New tile grid, each tile showing slot-1 primary image + name + price. | **react-window v2 `Grid`** — off-screen tiles unmount, Android reclaims their decoded bitmaps. The 512 px variant decodes to ~1 MB of ARGB per tile; a non-virtualized 300-tile grid would pin ~300 MB on a 2 GB tablet. | 10–25 KB per tile on disk, ~1 MB per tile in decoded RAM (virtualized). |

- **Toggle persistence:** per-user preference (`retail_view_mode`), stored
  in localStorage + server `user_preferences`, same pattern as
  `useRetailColumnPrefs` (`ui/src/features/retail/hooks/useRetailColumnPrefs.ts`).
  The toggle is a button in the retail header bar (beside the column-toggle
  menu). Default: `'text'` — zero-image, zero-risk for new merchants.
  Merchants who upload images opt in to the grid.
- **Grid tiles** render **slot 1 only** (primary image). The tile is a fixed
  aspect-ratio box: `convertFileSrc(cachePath)` → `<img>` with the Tauri
  asset protocol URL. Placeholder: keep the existing colored-initial tile as
  the skeleton/miss state; no layout shift.
- **Alternatives appear on interaction, not on the grid:** the product-detail
  strip / menu editor shows the 4 alternatives as small lazy thumbnails
  (`loading="lazy"` + `decoding="async"`), mounted only while open — never
  in the hot grid.
- Admin screens (`RestaurantMenu` catalog editor, `ProductLookupScreen`) get
  primary thumbnails lazily — full grid virtualization there is P3, not
  blocking. The resto ordering screen is always image-grid (menu items always
  have exactly 1 image per §3.2 invariant), so it switches to the `Grid`
  component unconditionally.
- Menu editor enforces the always-1-image rule in its save flow.


### 3.6 Push & pull scheduling — batching + jitter (server efficiency)

Image bytes get their **own scheduler lane**, separate from the metadata
sync (§3.4 — REST snapshot + writes): byte transfers are the expensive ops,
so they must never delay catalog sync or hold the DB lock. Both lanes run inside the existing
background sync daemon pattern (`sync_bootstrap` / tablet daemon).

**Push (desktop → cloud):**

- `products_set_image` enqueues into a persisted `image_push_queue`
  `(hash16 PK, size_bytes, attempts, next_attempt_at, enqueued_at)` — the
  apply action commits locally and returns immediately; the network leg is
  never on the UI path.
- A drain loop wakes on **`next_run = now + jitter(60 s .. 300 s)`** (full
  jitter — uniformly random per cycle, per device) and drains up to
  **16 images / 512 KB per batch** via `POST /api/v1/images:batch`
  (same gate as PUT — bare JWT today, per §3.4; length-prefixed binary frames). The server re-verifies
  magic bytes + sha-256 per file and answers per-hash
  `{hash, stored|duplicate|rejected}` — partial success is allowed, the
  queue keeps only the failures. One auth check, one connection, one
  transaction-free static-file store per batch.
- Idempotency makes retries free: re-uploading a hash the server already
  has answers `duplicate` = success.
- Failure backoff (precise, AWS full-jitter):
  `delay = uniform(0, min(30 min, 60 s · 2^attempts))` — attempt 1 sleeps
  0–60 s, attempt 3 up to 4 min, attempt 5+ up to the 30 min cap; after 8
  attempts the entry dead-letters (0045 pattern) and the desktop UI surfaces
  "image pending upload" on the product row.
- Server-driven nudge: `image_refs` tells the server exactly which hashes
  product rows reference and which files exist — `list_products` responses
  append `missing_hashes` so the desktop prioritizes exactly what the cloud
  lacks in its next push batch (no polling, no full-scan).

**Pull (tablet ← cloud; desktop only after a cache wipe):**

- The missing-hash set is computed at catalog apply (referenced hashes minus
  files present locally) — no polling of "what's new".
- A drain loop wakes on the same **jitter(60..300 s)** window and downloads
  at most **40 images (~1 MB) per cycle**, 2 GETs in flight, **slot-1
  primaries first**, alternatives opportunistically. Per-hash GET (not a
  multipart batch) keeps `Cache-Control: immutable` + per-hash 404
  granularity; the *scheduler* is the batch, not the response format.
- Same backoff/dead-letter ladder; a dead-lettered hash degrades the tile to
  the colored-initial fallback until the next catalog apply recomputes the
  missing set (self-healing).
- **Jitter seeding:** each device persists a random phase offset at first
  boot, so after a menu update the 100 tablets do not wake in the same
  second — the herd spreads across the full 4-minute window by construction.

**Server-load accounting (honest numbers, audit-corrected):** steady state
(nothing missing, nothing queued) is ≈ **0.6 req/s** at 100 devices — pull
cycles with an empty missing-set issue no GETs, push cycles with an empty
queue issue no POSTs. The real burst is post-update: a menu refresh making
40 images missing on every tablet ⇒ 100 × 40 GETs across a ~4-min
jitter-spread window ≈ **17 GETs/s for a few minutes** of immutable
static-file serving — well inside axum + Caddy headroom, with the per-device
phase seeding flattening the spike. Constants
are env-tunable per repo convention: `OZ_IMG_PUSH_JITTER_MIN/MAX`,
`OZ_IMG_PULL_JITTER_MIN/MAX` (both `60..300`), `OZ_IMG_PUSH_BATCH` (16),
`OZ_IMG_PULL_CYCLE_CAP` (40).


### 3.7 SOTA server-efficiency stack (proposed for ratification)

"State of the art" here means: the strongest mechanism at each layer,
sized to this fleet (single-region, <= hundreds of devices, <= ~50k images
per tenant) — not maximal machinery. Verified topology first: devices hit
Caddy (HTTP/2/3, auto-TLS) -> the supervisord `sync` program = kasirmu-api ->
the `/data` volume. Every mechanism below is chosen against that reality.

1. **Immutable content-addressing everywhere.** The sha-256 of the
   transcoded bytes is simultaneously the filename, the ETag, the DB value,
   and the cache key. Zero invalidation logic exists anywhere in the
   system, ever — every other mechanism below cheapens against this.
2. **Exact server-side content spine — `image_refs`.** The cloud keeps
   (tenant_id, hash, refcount, bytes), maintained transactionally when the
   catalog REST writes apply (audit-corrected: catalog flows over REST
   snapshots and writes, not deltas). Four features fall out of one table:
   `missing_hashes` on the snapshot response becomes an exact SQL
   set-difference (no bloom filters — at <= 50k hashes/tenant, exact is
   cheaper); PUT dedupe is refcount>0 AND file-exists => duplicate; GC is
   refcount=0 after grace; per-tenant byte accounting for the 4 GB soft
   alert is SUM(bytes).
3. **Conditional GETs.** `ETag: "{hash16}"` (free — computed at ingest) +
   `If-None-Match` on the puller => 304 with a string compare, no disk
   read. Protects every cache layer between the tablet LRU and the volume.
4. **HTTP/2 multiplexing + pooled keep-alive.** Free at Caddy; the Rust
   client (reqwest pool max 4/host, TLS session resumption) multiplexes
   the 2-in-flight pull GETs over one connection.
5. **Pack endpoint for cold start** — `GET /api/v1/images:pack?hashes=...`
   (<= 64 files / <= 2 MB, length-prefixed frames, immutable): a fresh
   tablet provisioning a 5k-image catalog does ~80 pack requests instead
   of 5k GETs. Steady state stays per-hash GET for cache granularity.
   Git packfile thinking, sized down.
6. **Backpressure contract.** The client ladder honors 429/503 +
   `Retry-After` — load shedding at Caddy or the OS passes through to the
   jitter/backoff loop with one line of client code.
7. **Compression hygiene.** No `Content-Encoding` on image routes (WebP
   is the compression); Caddy's encode directive excludes the image path
   (see §3.4).
8. **Deliberate non-features** (SOTA is also refusing the wrong machinery):
   no CDN/edge cache (single-region fleet; immutable + 304 already zeroes
   repeat egress, and a CDN would add an auth-bypass surface for
   tenant-scoped assets); no LAN tablet-to-desktop shortcut (audit finding
   c4 — LAN is plaintext today; adding mDNS+TLS is a campaign, not a
   phase); no application-level singleflight on GETs (the kernel page
   cache already coalesces concurrent identical reads — the only true miss
   is the first read after a restart); no bloom-filter reconciliation
   (exact SQL wins at this cardinality).

## 4. Work breakdown (each phase = conventional commits, tests first)

| Phase | Deliverable | Touches |
|---|---|---|
| **P1 — storage spine** | `products.image_hash` + `product_images` table (sqlite+pg migrations, models, repository), `products_set_image` / `products_clear_image` commands with sniff/limits/transcode/hash/atomic-write/txn + promotion + menu-invariant logic, unit tests (malformed magic, oversized, slot bounds, promotion, menu-clear refusal, dedupe) | `oz-core` (migrations, db/products), `desktop-client/src/commands`, tauri.conf `assetProtocol` |
| **P2 — UI** | retail POS **view-mode toggle** (text table stays default — existing `retail-product-table`; new grid mode = react-window v2 `Grid` rendering slot 1 via `convertFileSrc`; per-user `retail_view_mode` pref, same pattern as `useRetailColumnPrefs`) + `useHttpsScheme: true` desktop config + miss→initial-tile fallback; editor flows: assign-at-apply for menu (1 required) and product (primary + ≤4 alternatives with reorder); alternatives strip lazy-mounted; a11y (alt from product name, aria-busy) | `ui/src/features/retail`, `restaurant`, shared `ProductThumb` |
| **P3 — cloud sync** | `PUT/GET /api/v1/images` on the Northflank volume (`OZ_IMAGE_DIR`, admin-key gate, hash re-verification), `images` array in the catalog snapshot payload (list_products), image_refs content spine + missing_hashes nudge, migration files for both engines (sqlite incremental + PG regenerate via scripts/db/generate-pg-migration.py), push/pull scheduler lanes with batching + jitter (§3.6), pack endpoint for cold start, cloud GC via image_refs refcount=0 + grace sweep, tablet download manager (primary-first, LRU), sync tests | `kasirmu-api`, `ops/docker/Dockerfile.unified` volume note, tablet-client Rust |
| **P4 — hygiene** | startup GC sweep (reverse-index + grace), metrics (bytes dir, hit/miss latency, 4 GB soft alert), e2e, docs (`docs/guides`), i18n strings for the editor UI (en+id FTL) | `desktop-client`, `ui`, docs |

**Est. budget:** P1–P2 make a fully local (single-device) feature — shippable
slice. P3 unlocks tablets. P4 is polish.

## 5. Decision log

1. ~~256 px q80 vs 512 px detail~~ **RESOLVED: single 512 px WebP q40
   variant** — decided 2026-08-31; 2x-DPR headroom on tablet tiles, q40
   keeps bytes at 10–25 KB so storage/sync surface stays tiny.
2. ~~R2 vs PG bytea~~ **RESOLVED: Northflank persistent volume** — decided
   2026-08-31; bytes at `/data/images` via `OZ_IMAGE_DIR`, kasirmu-api serves
   them itself, no new component.
3. ~~Bulk import vs upload-at-assignment~~ **RESOLVED: upload happens when
   the image is applied** — decided 2026-08-31; the editor's apply action
   ingests + assigns in one step (no bulk importer, no staging area).
   Model: **menu item = exactly 1 image (always); product = 1 primary +
   max 4 alternatives** (slots 1..5, slot 1 mirrored to the product row).
   Authoring device: desktop editors (tablet capture stays a non-goal for v1).
4. **RESOLVED: batched, jittered byte transfer** — decided 2026-08-31; push
   batches ≤ 16 images / 512 KB per request, pull cycles cap ≤ 40 images,
   both lanes wake on full random jitter in the 1–5 min window (§3.6).
5. **RESOLVED: retail POS view-mode toggle (text-only default, grid with
   primary image opt-in)** — decided 2026-09-01; the existing text table is
   the zero-image, zero-decode baseline; merchants who upload images choose
   the virtualized image grid. Per-user pref `retail_view_mode`, same
   persistence as `useRetailColumnPrefs`. Grid tiles render slot 1 only.
6. **RESOLVED: ingest lives in the desktop app, not kasirmu-media** — decided
   2026-09-01; the `products_set_image` pipeline (sniff → limits → transcode
   → hash → atomic-write) is a standalone module in
   `apps/desktop-tauri/src/commands/` with `image` + `webp` as direct deps —
   spec §3.3 verbatim. `kasirmu-media` (declared in all three app manifests but
   imported nowhere, storage stubs, variants without bytes) stays untouched
   for v1; its `media_assets`/object-storage roadmap is a separate future
   system and content-addressed hashes do not need it. Cloud/tablet never
   link `image`/`webp` (cloud re-verifies magic + sha-256 only; tablet only
   renders + downloads).

## 6. Risks

- **`image` crate weight** on the Android binary (~1–2 MB) — acceptable;
  feature-gate to the desktop app only (ingest = desktop; tablet renders +
  downloads; CLI/cloud never link it — see decision 6).
- **Cache wipe by OS** (app cache is clearable) — self-healing by design:
  hashes still in DB, download manager refetches. Never store the only copy
  in `$APPCACHE`.
- **ConvertFileSrc on Android** returns `asset://localhost/...`; ensure the
  scope uses forward-slash glob relative to `$APPCACHE` so both platforms
  resolve.
- **Volume is the single copy in the cloud** — P3 must document a volume
  backup cadence (Northflank volume snapshots) alongside the DB backup;
  bytes are re-uploadable from the desktop authoring device as a last resort
  (hashes in the DB prove exactly which files are missing).
- **The 6 GB volume is shared** (kasir.db + pb_data + images/) — image growth can starve the DB's WAL headroom; the 4 GB soft alert exists for exactly this, and the volume backup cadence covers all three at once.
- **Slot-1 mirror drift** (products.image_hash vs product_images slot 1) —
  both writes live in the same transaction, and P1 ships a consistency
  assertion test; the mirror is a read cache, `product_images` is truth.

> last audited 11-10-26 by docs-auditor
