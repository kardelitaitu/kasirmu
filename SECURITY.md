# Security Policy

kasir.mu handles merchant sales, payments, and customer data, so security
reports are taken seriously and handled ahead of ordinary bugs.

## Reporting a vulnerability

Please report vulnerabilities privately by email to **support@kasir.mu**
with "security" in the subject line. Do not open a public issue, pull
request, or discussion for a suspected vulnerability.

A useful report includes:

- the affected component (desktop app, Android tablet app, cloud sync,
  licensing server, or website) and version;
- steps to reproduce, or a proof of concept;
- the impact you believe it has (data exposure, payment integrity,
  authentication bypass, denial of service, and so on);
- any suggested mitigation, if you have one.

You will receive an acknowledgement, and a follow-up once the report has
been assessed. Please allow a reasonable window for a fix to ship before
disclosing details publicly; coordinated disclosure is appreciated and
credited where the reporter wishes.

## Supported versions

| Version | Supported |
|---|---|
| v0.0.43 (current pilot) | Yes |
| Earlier 0.0.x | No — please upgrade |

## Scope notes

- Payment card numbers are never stored or displayed; card payments
  run through the terminal/gateway and no PAN reaches the database
  (the `mask_pan` helper has no production caller). A report showing
  otherwise is treated as critical.
- Session-free data export exists for one case only: a tenant/device
  whose persisted state proves revocation (ADR-58), so a revoked
  merchant can still retrieve their data (`f8ae3371a`). Without that
  proof the door refuses; a bypass is in scope.
- Exported data packages (`.kasirpkg`) are encrypted with Argon2id key
  derivation and AES-256-GCM; weaknesses in that construction are in scope.
- Findings that require physical access to an unlocked terminal already
  signed in as a manager are generally out of scope, unless they break a
  stated guarantee (for example, recovering another tenant's data or
  bypassing PIN authentication).
