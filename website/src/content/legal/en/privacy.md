---
title: Privacy Policy
version: "1.2"
effective: "December 29, 2026"
---
<!- - Audit stamp: 2026-10-08 · docs-auditor · status: ACCURATE AFTER REPAIR (1 finding) · §8 Security said passwords are stored as bcrypt hashes. That was HALF right, and the wrong half mattered: account passwords ARE bcrypt (salt + DefaultCost — apps/license-server/web_password.go:106, verified at :420/:530/:748), while the two Argon2id uses in the tree are local staff PINs (platform/core/src/auth.rs:23-37, hash_pin/verify_pin) and encrypted .kasirpkg backups. The 2026-10-08 repair corrected the BODY to that split, but this stamp originally recorded the repair backwards — it claimed the cloud API stores account passwords as Argon2id and cited crates/kasirmu-api/src/routes/users.rs:34, which is the pin_hash field of CreateUserRequest (a PIN, and its own comment at :32-34 says so explicitly), not an account-password mechanism. Corrected 2026-10-19: the body’s “bcrypt for your account password; Argon2id for local staff PINs” is the accurate statement and this stamp no longer contradicts it. The local-storage claim (sign-in + theme) was verified true. Export formats: only CSV writers exist; this page claims none. · Repaired against branch 0.0.41. -->

This Privacy Policy explains what data kasir.mu (the "Company", "we", "us", or "our") collects through the kasir.mu website, desktop application, cloud services, and related services (together, the "Service"), why we collect it, how we use and protect it, and the rights you have over it.

By creating an account or using the Service, you agree to the practices described in this policy. If you do not agree, please do not use the Service.

---

## 1. Who we are (data controller)

kasir.mu operates the Service and is the data controller responsible for the personal data described in this policy. You can contact us at any time:

- **Email:** support@kasir.mu
- **Sales:** sales@kasir.mu

We are committed to processing personal data lawfully, fairly, and transparently in accordance with applicable law, including the EU General Data Protection Regulation (GDPR) where it applies and Indonesia's Law No. 27 of 2022 on Personal Data Protection (UU PDP) where it applies.

## 2. What we collect

We collect only the data needed to operate the Service. We do not collect payment card data, and we do not buy or sell personal data.

**2.1 Account data (required).** When you register, we collect:

- Your email address (used as your login identifier and for verification codes);
- A hashed password (we never store passwords in plain text);
- Your account's verification status;
- Your subscription plan, license keys, and license activation records.

**2.2 Business data you sync (cloud plans only).** If you use cloud sync, we store the business data you upload — for example product catalogs, sales transactions, inventory and stock movements, and ledger entries. This data belongs to you (or your business). We process it only to provide the sync feature you asked for and to produce the analytics reports you request. We never use it for advertising or share it with third parties except as described in section 5.

**2.3 Usage and technical data (minimal).** We keep brief server logs (IP address, timestamp, requested endpoint, response status) to operate, secure, and troubleshoot the Service. Logs are retained for a limited time and are not used to profile you.

**2.4 Support and communications.** If you contact us, we keep the content of your message and your contact details to answer you and to improve the Service.

**2.5 What we do NOT collect.** We do not see or store your payment card number, CVV, or bank details. All payments are processed by our payment providers — Midtrans for Indonesian rupiah payments, and Paddle for international card payments when enabled — on their own systems. We also do not sell personal data, and we do not use advertising trackers, cookies for advertising, or third-party analytics on the website (see section 9).

## 3. How we use your data

We use personal data for these purposes:

1. **To provide the Service** — creating and securing your account, verifying your email, issuing license keys, activating your subscription, and delivering cloud sync and reports;
2. **To process payments** — sending the applicable payment processor (Midtrans or Paddle) the information needed to create a checkout and to match a completed payment to your account (the processor processes the actual payment; see section 5);
3. **To send service messages** — verification codes, password-reset codes, payment receipts, and important notices about your account or the Service. We do not send marketing email unless you have separately consented;
4. **To secure and operate** — detecting fraud, abuse, or violations of our Terms of Service, and keeping the Service available;
5. **To comply with law** — keeping records we are legally required to keep and responding to lawful requests from authorities, as permitted by law.

## 4. Legal bases (GDPR)

Where the GDPR applies, we process personal data on these bases:

- **Performance of a contract** — processing needed to provide the Service you signed up for (account creation, licensing, sync, billing);
- **Legitimate interests** — securing the Service, preventing fraud and abuse, and improving reliability, balanced against your rights and interests;
- **Legal obligation** — where we must keep records or respond to lawful requests;
- **Consent** — where we ask for it (for example, optional marketing), which you may withdraw at any time without affecting the Service.

## 5. Who we share data with

We share personal data only with service providers that are necessary to run the Service, and only to the extent each one needs:

| Provider | What they do | What data they see |
|---|---|---|
| **Midtrans** (midtrans.com) | Payment processing for Indonesian rupiah payments (QRIS, virtual account, e-wallet, card) | Your email and billing details needed for checkout; the amount and plan purchased. **Never your card number.** |
| **Paddle** (paddle.com) | Payment processing for international card payments, when enabled | Your email and billing details needed for checkout; the amount and plan purchased. **Never your card number.** |
| **Brevo** (brevo.com) | Sending verification and reset emails | Your email address. |
| **Northflank** (northflank.com) | Hosting the backend (database and API) | Account and synced business data at rest. |
| **Cloudflare** (cloudflare.com) | Website hosting, CDN, and security | Standard web request data (IP, headers) for delivery and protection. |

We require every provider to process data only on our documented instructions, to protect it with appropriate security measures, and to honor your rights requests when we pass them through. We never sell personal data, and we never share it with advertisers.

## 6. International transfers

We operate globally and some of the providers listed above (and our own infrastructure) are located outside the country where you live. Where we transfer personal data across borders, we rely on appropriate safeguards such as the EU Standard Contractual Clauses or equivalent lawful mechanisms, so your data is protected to a comparable standard.

## 7. Retention

- **Account data** is kept while your account is active and for a short period after you request deletion to allow for recovery and to comply with legal obligations.
- **Cloud-synced business data** is deleted on a verified request by operator action, as described in the Terms of Service, except where we are legally required to keep records. Deletion is performed by our operators rather than automatically.
- **Server logs** are kept for a limited period (typically up to 90 days) and then deleted or anonymized.
- **Backups** may retain data for a limited additional period for disaster recovery, after which they are purged.

When you ask us to delete your data, we delete or anonymize it within a reasonable time and in any case within the timeframes required by applicable law (generally 30 days for verified requests, except where law requires longer).

Deletion has limits, and we would rather state them plainly than promise more than we can do. Even after a verified erasure request, the following may remain:

- **Trial-abuse prevention.** We keep a salted one-way hash of your email address and device identifier, used only to prevent repeat trial abuse. The hash cannot be reversed to recover your email address or device identifier, and it is not used to contact or profile you. We keep these hashes for two years, after which they are deleted.
- **Financial records.** We keep anonymized financial records for tax and audit purposes. These may include payment-provider transaction identifiers, which we need to answer support questions and process refunds; they no longer identify your account.
- **Security audit logs.** Our security audit logs are kept for two years. They form a tamper-evident chain — each entry is linked to the one before it so alteration can be detected — and are not stored per account, so individual entries cannot be picked out and removed without breaking that chain.
- **Backups.** Deleted data may remain in backups for a limited additional period, until those backups reach the end of their retention cycle and are purged.
- **Exports.** Copies you exported, downloaded, or shared outside the Service are outside our control; we cannot delete data from your devices, files, or third parties you sent it to.

## 8. Security

We apply reasonable technical and organizational measures to protect your data, including:

- Encryption in transit (TLS) for all communication with our servers;
- Passwords stored only as salted one-way hashes (bcrypt for your account password; Argon2id for local staff PINs);
- Cryptographically signed license keys to prevent tampering;
- Access controls and logging on production systems;
- Restricted access to production data for our team and providers.

No method of transmission or storage is completely secure. You also have a role: use a strong, unique password for your account and do not share it. If you believe your account has been compromised, contact us immediately at support@kasir.mu.

## 9. Cookies and tracking

- The website does **not** use advertising or analytics cookies, and does not use third-party tracking scripts.
- To keep you signed in, the website uses your browser's **session storage** (a temporary browser feature that clears when you close the tab or browser). We do not use persistent cookies for this purpose.
- The pricing page keeps a small **local-only** log in your browser (which plan you viewed or clicked, your region and language, and any price-variant assignment). It contains no name, email, or account identifier, is never sent to us or anyone else, and is cleared when you clear site data.
- The website stores your theme preference (light/dark) in your browser's local storage.

Because the Service is primarily a business tool, we do not engage in behavioral advertising and we do not create advertising profiles.

## 10. Your rights

Depending on where you live, you may have the following rights over your personal data (under the GDPR, the UU PDP, and similar laws):

- **Access** — a copy of the personal data we hold about you;
- **Correction** — fix inaccurate or incomplete data;
- **Deletion** — ask us to erase your data;
- **Restriction / objection** — limit or object to certain processing;
- **Portability** — receive your data in a structured, machine-readable format where the GDPR applies;
- **Withdrawal of consent** — where processing is based on consent;
- **Complaint** — lodge a complaint with your local data-protection authority (for example, in the EU/EEA) or with Indonesia's data-protection authority.

To exercise any of these rights, email **support@kasir.mu** from the email address on your account. We will verify your identity and respond within 30 days. We may need to keep certain data to comply with legal obligations or to protect our legitimate interests, and we will tell you when that is the case.

## 11. Children

The Service is intended for businesses and is not directed at children. You must be at least 18 years old (or the age of majority in your jurisdiction) to create an account. We do not knowingly collect personal data from children; if you believe a child has provided us data, contact us and we will delete it.

## 12. Changes to this policy

We may update this Privacy Policy from time to time. Material changes will be announced on the website and, where we have your email, by notice to your account email before they take effect. The date at the top of this page shows the latest revision. Continued use of the Service after changes take effect means you accept the updated policy.

## 13. Contact

Questions, requests, or complaints about this policy or your data:

- **Email:** support@kasir.mu
- **Subject line:** "Privacy request"

We aim to respond to every privacy request within 30 days.


## Version history

| Version | Effective date | Summary of changes |
| --- | --- | --- |
| 1.2 | December 29, 2026 | Trial-abuse hash retention period stated: two years, then deleted. |
| 1.1 | December 26, 2026 | Erasure limits disclosed: trial-abuse hash, anonymized financial records, two-year security audit logs, backups, and exports. |
| 1.0 | August 17, 2026 | Initial publication. |

> last audited 08-10-26 by docs-auditor
