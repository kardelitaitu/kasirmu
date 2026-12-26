---
title: "Staff Roles and Permissions at the POS, Without the Drama"
description: "Set up POS staff roles properly: least-privilege permissions, who can refund or change prices, and role holders you can audit at a glance."
target: "pos staff roles permissions cashier access control"
commercialParent: "pricing"
pair: "cara-atur-role-izin-staf-kasir"
updated: "2026-12-26"
order: 31
---

Most small-shop losses are not theft; they are access that was never scoped. Everyone shares the owner login, so a refund, a price change, and a deleted product all look identical in the history — nobody did it. Roles and permissions fix that by giving each person exactly the access their job needs, under their own name.

## Step 1: Start From Jobs, Not People

List the jobs first: cashier, shift lead, manager, owner. A cashier sells, takes payment, and prints receipts. A shift lead additionally handles refunds and shift closing. A manager changes prices, products, and tax settings. The owner sees reports and manages staff.

Writing roles around jobs means a new hire inherits a tested permission set on day one, instead of a copy of whoever trained them — including that person's accidental extra access.

## Step 2: Guard the Money Actions

Four actions deserve explicit permission, never default access: refunds and voids, price and discount overrides, product and tax configuration, and staff management itself. Each one either moves money out or rewrites what money means, so each should be grantable separately and visible in the role definition.

Everything else can be generous. Looking up a product, checking stock, reprinting a receipt — friction there only slows the queue. Least privilege is about the sharp edges, not about making everyday work annoying.

## Step 3: One Person, One Account

Shared logins destroy accountability even with perfect roles. Every staff member signs in as themselves, so shift handovers, refunds, and price changes carry a name. When someone leaves, disabling their account ends their access everywhere at once — no shared password to rotate and redistribute.

Keep the owner account for ownership tasks. If the owner also works the till, a separate cashier account for till work keeps daily sales history clean and makes the owner login's rare use stand out in review.

## Step 4: Review Role Holders Regularly

Permissions drift: a temporary grant for stocktake week becomes permanent, a promoted cashier keeps the old role plus the new one. Review who holds each role on a schedule — monthly is enough for most shops — and remove what no longer matches the job. The review is quick when the system can list role holders directly instead of opening every profile.

Worked example: a cafe with six staff runs three roles. Cashiers sell and take QRIS or cash. The shift lead adds refunds and closing. The owner alone changes menu prices and tax. When a refund appears in history, it names the shift lead who approved it — a conversation, not an investigation.

## Common Mistakes

Granting manager access for one busy weekend and never revoking it is the classic drift. So is the opposite: permissions so tight that cashiers borrow the lead's login for every refund, recreating the shared-account problem inside a role system. If a legitimate daily action needs someone else's login, the role definition is wrong — fix the role, not the habit.

## Where kasir.mu Fits

kasir.mu staff, roles, and permission keys are managed as scoped records, with role authoring and role-holder listing built in, so access reviews take minutes. Today the app runs as an unsigned pilot on macOS (Apple Silicon); Windows and Android are coming soon. Pair this with our [shift handover guide](/en/guides/cashier-shift-handover/) and [multi-branch guide](/en/guides/multi-branch-pos-operations/); see [pricing](/en/pricing/) for plan details.
