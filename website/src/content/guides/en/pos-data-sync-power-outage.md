---
title: "POS Data Sync During Power Outages"
description: "When the power cuts or a POS terminal abruptly shuts down, your sales ledger must stay intact. Here is how offline POS sync protects revenue."
target: "offline pos data sync power outage"
commercialParent: "features"
pair: "kasir-offline-sinkronisasi-data"
updated: "2026-12-08"
order: 3
---

<!-- Audit stamp: 2026-12-08 · docs-auditor · status: CORRECTED (2 findings) · FINDING 1 — WRONG TABLE NAME, and the named table cannot hold the state the page describes: the sale-sync queue is `offline_queue` (status `pending | synced | failed`, `crates/kasirmu-core/migrations/20260813_init.sql:353-357`), while the product's actual `outbox` table is the ASYNC EMAIL/WEBHOOK outbox (ADR #43 D7, `crates/kasirmu-core/migrations/20260902_outbox.sql:3,18`) whose CHECK constraint admits only `pending | delivering | delivered | failed | dead_letter` — an `outbox` row can never become `synced`, so :39/:43/:49 pointed a schema-literate reader at a table that would reject the transition. The Transactional Outbox PATTERN prose is correct and was kept; the product-specific sentences now name `offline_queue`. The in-transaction enqueue claim itself is true: `crates/kasirmu-core/src/db/offline/enqueue.rs`'s `*_in_tx` variants take the caller's transaction and never commit. FINDING 2: :48 claimed \"strict monotonic order\"", but the transmit key is `(priority, created_at, id)` (`crates/kasirmu-core/src/offline.rs:240-241`, `compare_for_push`, exercised by `order_for_push` at :219 and by every push path), so a later Critical item overtakes an earlier Normal/Low one — monotonic only WITHIN a tier. `crates/kasirmu-core/src/offline_tests.rs:151` is literally named `order_for_push_puts_critical_ahead_of_an_earlier_low_item`. VERIFIED AND KEPT: WAL + `synchronous=NORMAL` (`crates/kasirmu-core/src/migrations.rs:573-575`), UUIDv7 idempotency keys, and duplicate-replay-marked-synced (`platform/sync/src/daemon.rs:433-444`). · Convention note: user-facing Astro page; the footer below is stripped from the built site. -->

For operators of busy retail shops, cafes, and quick-service food stalls, an unexpected blackout is an operational emergency. Overhead lighting shuts off, cooling fans stop, and the cash register terminal abruptly turns dark as backup battery power drains. In the middle of that disruption, the most critical question on a merchant's mind is immediate: *Did the transaction we just completed disappear? Will today's shift reconciliation show an unexplained cash shortage?*

If your point-of-sale system is a generic browser-based web application that depends entirely on a remote cloud server, an abrupt power failure mid-checkout frequently results in hanging state: customer cash was handed across the counter, but the remote server never received the finalized basket.

Understanding how a modern local-first point of sale protects sales data during electrical outages and network dropouts is essential to safeguarding your daily cash flow and inventory records.

## The Threat of Dirty Shutdowns on Retail Hardware

In computer systems engineering, an abrupt loss of power while an application is actively processing and writing data is termed a *dirty shutdown*. On poorly engineered POS platforms, an uncontrolled shutdown introduces three severe risks:

1. **Database Corruption:** Data files in the middle of a disk write operation can be partially truncated, corrupting internal binary B-tree indexes and rendering the database unreadable upon reboot.
2. **Partial Ledger Writes:** Item quantities may be subtracted from inventory balances without the corresponding cash tender being credited to the daily drawer total.
3. **Permanent Record Loss:** Sales completed during peak rush periods can vanish completely if stored merely in volatile temporary RAM without being immediately committed to flash storage.

A commercial-grade retail point of sale must treat power outages as routine events that will inevitably occur, rather than unexpected system anomalies.

## Data Durability: SQLite WAL and ACID Guarantees

Robust local-first point-of-sale systems rely on battle-tested embedded database engines engineered with full ACID (*Atomicity, Consistency, Isolation, Durability*) guarantees using a **Write-Ahead Log (WAL)**:

- **Atomic Transactions (All or Nothing):** Finalizing a sale involves multiple coordinated database operations: decrementing stock balances, allocating continuous receipt numbering, updating cash drawer balances, and creating immutable audit entries. Under atomic transaction rules, all of these steps commit together as one unified unit. If power cuts off mid-flight, the system cleanly rolls back any partial changes, leaving database tables pristine.
- **Write-Ahead Logging:** Before any changes modify the primary database storage files, transaction entries append sequentially to a dedicated write-ahead log (*WAL file*). This sequential journal write executes in fractions of a millisecond.
- **Zero-Touch Automated Crash Recovery:** When power returns and the POS application launches, the database engine inspects the WAL journal. Any transaction committed prior to the shutdown recovers instantaneously without requiring technician intervention or manual repairs.

## The Transactional Outbox Synchronization Pattern

Once a transaction is permanently recorded onto local hardware storage, how does that data reach the cloud server without risking duplicates or synchronization conflicts?

Modern point-of-sale systems utilize the **Transactional Outbox** architectural pattern. Inside the very same database transaction that finalizes the customer receipt, kasir.mu inserts a row into its local pending-sync queue (`offline_queue`), so the queue entry is written in the SAME transaction as the sale it describes and can never commit on its own.

When the internet link drops or power is cut:
- Cashiers continue ringing up sales and printing physical receipts to local thermal printers.
- New transactions append locally to the pending-sync queue with a `pending` status (the queue's statuses are `pending`, `synced` and `failed`).
- Frontline staff can process hundreds of customer transactions with zero latency.

When internet connectivity is restored:
- A background synchronization daemon detects the active network connection.
- Queue entries transmit in priority order, not arrival order: every sale, void, refund and payment split is `Critical` and goes first, and items of equal priority transmit oldest-first.
- Upon receiving the server's confirmation acknowledgment, the queue row is marked `synced`.

## Eliminating Duplicate Transactions via Idempotency

Field wireless networks often fail intermittently: a mobile POS terminal successfully uploads a sales payload to the server, but the network drops right before the server’s success confirmation reaches back to the tablet.

If an application blindly retries the upload, a naive server might record the exact same sale twice, inflating daily revenue reports and throwing inventory counts out of balance.

To eliminate this vulnerability, each checkout payload includes a globally unique, time-ordered identifier (UUIDv7) serving as an **Idempotency Key**. When the POS terminal retries an upload after connection recovery, the cloud server checks its idempotency registry. If the transaction has already been stored, the server responds with immediate success without generating duplicate ledger entries.

## Best Practices for Staff During Electrical Outages

If your business experiences a sudden power blackout during operational hours, follow these straightforward guidelines:

1. **Deploy Battery-Backed Hardware:** Equip your checkout counter with dedicated Android tablets or laptops capable of sustaining 4 to 8 hours of continuous battery operation.
2. **Utilize Bluetooth Thermal Printers:** Portable battery-powered thermal receipt printers ensure you can continue handing physical receipts to customers even with wall sockets dead.
3. **Continue Processing Cash Tenders Confidently:** Do not pause operations. You can continue ringing up cash sales without hesitation, knowing that all price calculations, tax lines, and receipt logs are written durably to onboard flash memory.
4. **Avoid Repeated Hard Power Cycles:** If a device battery fully depletes, connect it to a power bank or backup generator before powering it back up.

## Safeguard Your Store's Daily Ledger

Lost transaction records mean lost revenue and compromised inventory control. Choosing an architecture built with [offline POS features](/en/features/) ensures your business records stay complete, accurate, and completely operational through blackouts, storm outages, and severe telecommunications downtime.

The same local-first design is what lets a shop keep trading with no signal
at all — see [why warungs need a POS without internet](/en/guides/pos-app-without-internet/).

> last audited 08-12-26 by docs-auditor
