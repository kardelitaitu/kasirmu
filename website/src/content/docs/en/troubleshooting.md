---
title: Troubleshooting
description: "Fix the common kasir.mu problems yourself: stuck sync queue, printer not printing, licence activation rejected, missing login code, pending payment."
category: guides
order: 9
updated: "2026-12-25"
---

Most kasir.mu problems fall into five buckets. Each one below follows the
same shape: what you see, why it usually happens, what to try, and when to
[contact support](../../support/) instead. Your sales keep working locally
through almost all of these — kasir.mu is offline-first, so a network or
cloud problem should never stop the counter.

## Sync queue stuck or growing

**Symptom.** The Offline Queue screen shows pending items that do not drain,
or a "Sync failed" result after **Sync All**.

**Likely causes.** No connection at the register; a Free plan (the screen
says "Cloud sync requires a paid plan" — local sales still work, they just
do not sync); or individual items the server keeps rejecting, which end up
quarantined after repeated failures.

**Fix.**

1. Check the register can reach the internet, then open the Offline Queue
   screen (manager role) and read **Last synced** and **Oldest pending** —
   that tells you whether sync ever worked here and how stale the backlog is.
2. Tap **Sync All**. The queue drains by priority (sales and voids first,
   then stock, then settings), so a large backlog can take a while; the
   result line reports how many items synced and how many failed.
3. If items sit in **Quarantined Remote Items**, fix the underlying cause
   first, then **Requeue** them. Deleting a stuck outbound item is possible
   from the same screen, but treat that as a last resort — a deleted sale
   never reaches the cloud.
4. On a Free plan, upgrading is the fix; there is nothing broken to repair.

**Contact support** if items keep failing on a paid plan with a working
connection, and include the **Last Error** text from the queue screen. See
[Offline-First Mode](../offline-mode/) and [Cloud Sync](../cloud-sync/) for
how the queue is supposed to behave.

## Printer not printing

**Symptom.** A receipt or bill does not come out, and the app says "Nothing
was printed — check that a printer is set up and reachable". For kitchen or
bar tickets the message is different: the order was sent, but the ticket did
not print.

**Likely causes.** The printer is off, out of paper, or unreachable at the
address saved in settings; or the saved connection details (IP address,
Bluetooth address, paper size) no longer match the printer in front of you.

**Fix.**

1. Check power and paper first — the boring causes are the common ones.
2. In workspace settings, open the **Printer** section and confirm the
   connection type and address match the printer. Kitchen printers have
   their own section on restaurant workspaces.
3. Use **Test Print** on the Store POS settings card. It prints with the
   last saved settings, so save any change before testing.
4. If the order went through but only the kitchen/bar ticket failed, the
   sale itself is safe — reprint once the printer is reachable again.

**Contact support** if Test Print fails with the printer powered, loaded,
and at the saved address. Tell us the connection type and paper size you
configured. Setting a printer up from scratch is covered in
[Printer Setup](../printer-setup/).

## Licence activation rejected

**Symptom.** Activation or recovery refuses your key or code. Recovery can
answer "invalid or expired recovery code", and repeated attempts can hit a
"too many attempts for this key" refusal.

**Likely causes.** A mistyped key (keys are four groups — check you copied
the whole key, not half of it); an expired 6-digit recovery code; or the
management-key rotation limit: rotation happens at most once per 24 hours,
so a second recovery on the same day is refused by design.

**Fix.**

1. Re-enter the key exactly as shown on your account page, all four groups.
2. For recovery, request a fresh 6-digit code and enter it promptly; codes
   expire, and an old code will keep failing.
3. If you recovered recently, wait — the 24-hour rotation limit is a
   safeguard, not a fault. The app keeps working offline through expiry
   plus a grace period in the meantime.
4. Moving registers or reinstalling? The same email and key re-activate and
   return your existing subscription; see
   [License Activation](../activation/).

**Contact support** if a correct key on a fresh code is still refused, or
if you receive a rotation notice or recovery code you did not request —
that can mean someone else has your key. Sign in, revoke unknown devices
on your account page, then contact us.

## Login code not arriving

**Symptom.** You asked for a one-time code on the website and nothing
arrives, or the code you enter is rejected as invalid or expired.

**Likely causes.** The email landed in spam; the address has a typo; or you
requested several codes and are entering an older one — only the newest
code works. Repeated requests are also rate-limited for security.

**Fix.**

1. Check the inbox and the spam folder for the address you typed — the
   sign-in page confirms which address the code was sent to.
2. Wait for the resend cooldown, then use **Resend code** once and enter
   that newest code.
3. If requests start being refused, stop and wait a few minutes; the limit
   is protecting your account, and more requests extend the wait.
4. Password sign-in remains available if you set a password.

**Contact support** if no code arrives after a resend to a correct address
with spam checked.

## Payment pending

**Symptom.** After checkout your account shows "Payment pending", or the
checkout says your payment is pending and asks you to complete it using the
instructions shown.

**Likely causes.** The payment method has not finished settling — bank
transfer and e-wallet payments can sit pending until you complete the
instruction (for example paying the virtual account) or the provider
confirms. This is a state, not a failure.

**Fix.**

1. Complete the payment using the instructions from checkout if you have
   not yet.
2. Reload your account page later to check whether it has completed; the
   pending hint says the same. Do not pay twice for the same plan while a
   payment is pending.
3. If you abandoned the instructions, let the pending payment expire
   before starting a new checkout.

**Contact support** if money left your account but the plan still shows
pending after reloading, and include the payment time and method — never
your card number or bank credentials, which we do not collect.
