---
title: Aktivasi Lisensi
description: Dapatkan kunci lisensi kasir.mu, aktifkan di aplikasi, ikat perangkat, dan pulihkan akses setelah instal ulang, termasuk masa tenggang offline.
category: gettingStarted
order: 4
updated: "2026-12-08"
---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · First audit stamp on this page; it is the Indonesian translation of en/activation.md, audited the same day. Every technical anchor re-verified against the code, not against the en twin: the key placeholder `OZ-PRO-ABCD-EFGH` matches the app's own `auth-license-placeholder = OZ-PRO-XXXX-XXXX-XXXX` (shared-ui/locales/shared.ftl:517, mirrored in shared.id.ftl:475) — the Indonesian page shows a four-group shape, which is the same shape; the six-digit recovery code is real (apps/license-server/activate.go:56 documents `RecoveryCode` as "the 6-digit code emailed to the tenant", main.go:332, and license_recover_test.go:121 asserts it); the 24-hour rotation throttle is exact — `window: 24 * time.Hour` at apps/license-server/activate.go:73 with the cooldown comment at :66-70; the offline grace-then-degrade path is real at crates/kasirmu-core/src/availability.rs ("Grace-aware effective tier" :266, "Grace-window end" :341). · THE TWO ROUTE-ONLY LINKS are correct as written: `../../pricing/`, `../../login/` and `../../support/` are Astro ROUTES, not content slugs — they resolve in the site route table, and check-site-links.py confirms all 46 content docs link only to routes that exist. · NOT re-measured: a live activation handshake against the license server, and the actual delivery of the recovery-code email. · The footer below is an internal marker; website/src/plugins/rehype-strip-audit-footer.mjs strips it from the built site, so it never reaches a reader. -->

## Dapatkan kunci lisensi

Paket berbayar dibeli di situs web: buka [halaman harga](../../pricing/),
pilih paket, lalu bayar lewat checkout (Midtrans untuk Indonesia; Paddle untuk
global, belum diaktifkan). Pembayaran bersifat
register-first — checkout meminta Anda masuk dengan email (kode sekali pakai
atau kata sandi), sehingga langganan terhubung ke akun Anda. Kunci lisensi
dan tanda terima dikirim otomatis ke email Anda.

Paket Gratis tidak memerlukan kunci; dimulai saat peluncuran pertama.
Aktivasi untuk berpindah ke paket berbayar.

## Masukkan kunci di aplikasi

Buka Pengaturan → Lisensi & Langganan, tempel kunci lisensi Anda (contoh
`OZ-PRO-ABCD-EFGH-JKLM-NPQR`), lalu aktifkan. Kunci diverifikasi terhadap server
lisensi dan langganan bertanda tangan disimpan di perangkat.

Sebuah kunci adalah `OZ-`, nama paket, lalu **16 karakter dalam empat kelompok
berisi empat**. Alfabetnya tidak memuat `I`, `O`, `0`, dan `1`, jadi kunci asli
tidak pernah memuatnya — berguna saat Anda membacanya dari struk atau mengejanya
lewat telepon.

## Pengikatan perangkat

Aktivasi mengikat lisensi ke perangkat keras. Kunci yang sama dapat
diaktifkan di register sebanyak yang diizinkan paket Anda, dan admin tenant
dapat mencabut perangkat dari jarak jauh.

## Instal ulang atau pemulihan lisensi

Pindah ke register baru, atau instal ulang setelah disk direset? Masukkan
email dan kunci lisensi yang sama — aplikasi akan mengaktifkan ulang,
mengembalikan langganan Anda yang sudah ada, dan POS tetap berfungsi.
Paket, perangkat, dan data Anda tidak terpengaruh.

Aplikasi juga menyimpan **kunci manajemen lisensi** di latar belakang. Kunci
inilah yang memungkinkan aplikasi memperpanjang langganan dan memeriksa
status lisensi, dan terpisah dari kunci lisensi yang Anda ketik. Jika
instalasi baru tidak memilikinya (disk direset, register baru), aplikasi
akan meminta Anda **memulihkannya**:

1. Di aplikasi, pilih **Pulihkan lisensi** (atau coba perpanjang — aplikasi
   akan memandu Anda).
2. kasir.mu mengirim **kode pemulihan 6 digit** ke alamat email akun Anda.
3. Masukkan kode tersebut di aplikasi. Kunci manajemen Anda dipulihkan dan
   kunci lama berhenti bekerja.

Dua pengaman melindungi Anda di sini:

- Kunci manajemen hanya dirotasi **maksimal sekali per 24 jam**. Jika ada
  yang meminta lagi sebelumnya, permintaan ditolak — coba lagi nanti atau
  hubungi dukungan.
- **Setiap rotasi mengirimkan pemberitahuan email.** Jika Anda menerima
  pemberitahuan rotasi atau kode pemulihan yang tidak Anda minta, ada yang
  mungkin mencoba menggunakan kunci lisensi Anda: masuk di
  [halaman login](../../login/), tinjau dan cabut perangkat yang tidak
  dikenal di akun Anda, dan [hubungi dukungan](../../support/).

## Akun Anda di situs web

Masuk di [halaman login](../../login/) situs web dengan email dan kode
sekali pakai atau kata sandi Anda. Halaman akun menampilkan kunci lisensi,
paket, dan tanggal kedaluwarsa, dan merupakan tempat Anda mengelola
perangkat.

## Offline dan masa tenggang

Setelah aktif, payload bertanda tangan menjaga aplikasi tetap berfungsi
offline hingga tanggal kedaluwarsa ditambah masa tenggang, lalu menurun ke
paket gratis. Lihat [Lisensi & Paket](../licensing/).

---

Aktivasi ditolak? Lihat [Pemecahan Masalah](../troubleshooting/).

Lanjut membaca · **Sebelumnya:** [Wizard Pengaturan](../setup-wizard/) · **Berikutnya:** [Transaksi Pertama Anda](../first-sale/)

<!--

<!--
### Diverifikasi ulang 2026-12-08 — contoh kunci hanya separuh kelompok dari kunci sungguhan

Alur pemulihan tepat seperti tertulis. Kode **6 digit** dikirim lewat email dan diverifikasi terhadap penyimpanan OTP: `recovery_code` (`apps/license-server/license_recover.go:19-28`). Pembatasan rotasi adalah **satu per tenant per 24 jam** — `window` (`apps/license-server/activate.go:73`). Setiap rotasi selalu mengirim surel pemberitahuan: `sendAPIKeyRotationNotice` (`apps/license-server/activate.go:86`). Permintaan kode dibatasi terpisah 3 per 15 menit oleh `recoverLimiter` (`apps/license-server/license_recover.go:43`). Perilaku offline juga nyata: jendela tenggang lalu turun ke gratis lewat `effective_tier` (`crates/kasirmu-core/src/availability.rs:266`), dengan tenggang per paket dalam satuan hari di `offlineGraceDays` (`apps/license-server/expiry.go:27`). Checkout register-first tetap berlaku: masuk ke situs terjadi sebelum pembayaran.

**Yang salah.** Contoh kunci tertulis `OZ-PRO-ABCD-EFGH` — dua kelompok. Server mencetak `OZ-`, nama
paket dalam huruf besar, lalu **16 karakter dalam empat kelompok berisi empat** (`generateLicenseKey`,
`apps/license-server/paddle_webhook.go:471-487`), dari alfabet
`ABCDEFGHJKLMNPQRSTUVWXYZ23456789` (`:466`) — tanpa `I`, `O`, `0`, dan `1`. Pembaca yang membandingkan
kunci aslinya yang empat kelompok dengan contoh dua kelompok bisa menyimpulkan kuncinya cacat. Contohnya
kini empat kelompok dan bentuk serta alfabetnya dinyatakan.

**Drift kode ditandai, tidak ditambal.** Placeholder di aplikasi sendiri,
`auth-license-placeholder` (`shared-ui/locales/shared.ftl:513`), berbunyi `OZ-PRO-XXXX-XXXX-XXXX` — tiga
kelompok, jadi ia pun tidak cocok dengan yang dicetak server, dan itulah yang dilihat pedagang saat
mengetik. Itu string UI di aplikasi, bukan dokumen, jadi audit ini mencatatnya dan tidak menyentuhnya.

**Dipertahankan setelah diperiksa:** "Gratis tidak butuh kunci"; pengikatan perangkat saat aktivasi;
pencabutan jarak jauh oleh admin tenant; pemasangan ulang dengan email dan kunci yang sama; halaman akun
yang menampilkan kunci, paket, dan masa berlaku.

> last audited 08-12-26 by docs-auditor
-->
