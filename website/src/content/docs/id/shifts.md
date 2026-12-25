---
title: Shift & Rekonsiliasi
description: "Buka dan tutup shift kasir dengan rapi di kasir.mu: penarikan tunai, rekonsiliasi penutupan, riwayat shift, akhir hari, dan jejak audit."
category: guides
order: 2
updated: "2026-10-01"
---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · Re-audit; the 2026-09-09 repairs are confirmed still correct. VERIFIED: one open shift per CASHIER (not per register) is what the guard enforces (crates/kasirmu-core/src/db/shifts.rs:105 'user already has an open shift'); the default cash-payout reason is 'safe drop' and payouts are subtracted from expected cash (crates/kasirmu-core/src/db/cash_payouts.rs:1,17; db/shifts.rs:302,607; cash_payout.rs:15); the three dialog titles Buka Shift / Catat Penarikan Tunai / Tutup Shift are the app's own labels (shared-ui/locales/shifts.id.ftl:32-34); the Cash In/Out amount and note fields, the Lebih/Kurang (=shift-tag-over/short, shifts.id.ftl:19-20) difference labelling, and the refusal to close while a cart is open are all as written; the shift history list (status, open/close time, opening float and counted amount, expected cash, difference, sales) and the End-of-Day report (KPI cards, cash reconciliation, payment breakdown, per-hour sales, printable/exportable) match the shipped screens. · NOT re-measured: a live close-shift reconciliation run. · Superseded stamp preserved verbatim below as quoted text: -->

> Audit stamp: 2026-09-09 · DSH · status: ACCURATE AFTER REPAIR (2 findings) · Indonesian counterpart of en/shifts.md, same findings repaired. Finding 1: "Hanya satu shift yang terbuka di satu register pada satu waktu" is wrong — the open-shift guard is per user (crates/oz-core/src/db/shifts.rs:68-78 "user already has an open shift"; schema has no terminal-scoped unique index, 20260813_init.pg.sql:965-971,1799-1803; contrast inventory_shifts unique per user+location :962-963). Reworded to one open shift per cashier. Finding 2: dialog-label drift fixed the other way — "Catat Penarikan" → "Catat Penarikan Tunai", the app's own shifts.id.ftl:33 title (EN page: "Record Payout" → "Record Cash Payout", shifts.ftl:39). · All other claims verified and left alone (evidence list in the en/shifts.md stamp): saldo awal opsional, jam berjalan berpatokan waktu pembukaan asli (PosScreen.tsx:573-586,1397), bawaan 'safe drop' (ShiftManagementScreen.tsx:177) dikurangkan dari perkiraan tunai (db/shifts.rs:179), Tutup Shift menerima jumlah dihitung + catatan, label Lebih/Kurang = shift-tag-over/short (shifts.id.ftl:19-20), penutupan ditolak selama keranjang tidak kosong (PosScreen.tsx:1095-1099), Laporan Akhir Hari dengan KPI/rekonsiliasi/rincian pembayaran/per jam, cetak + ekspor CSV (EodReportScreen.tsx:244,281-295,324-325). Dialog titles Buka Shift / Catat Penarikan Tunai / Tutup Shift are the app's own shifts.id.ftl:32-34 labels. · Replacement sentence composed from the page's own patterns; rest untouched.

## Membuka shift

Kasir membuka shift di register sebelum melayani pelanggan. Dialog **Buka
Shift** menerima **saldo awal** opsional — uang awal di laci, misalnya
`100.00`. Hanya transaksi kasir tersebut yang dihitung dalam shift, dan jam
berjalan menampilkan berapa lama shift telah berjalan — tetap berpatokan pada
waktu pembukaan asli, sehingga restart atau pembaruan aplikasi tidak pernah
meresetnya. Seorang kasir hanya memiliki satu shift terbuka pada satu waktu,
berapapun registernya.

## Penarikan tunai

Uang dapat keluar dari laci di tengah shift tanpa menutupnya — misalnya
penyetoran ke brankas. **Catat Penarikan Tunai** menerima jumlah dan alasan
(bawaan `safe drop`), dan penarikan dikurangkan dari perkiraan tunai sehingga
rekonsiliasi saat penutupan tetap akurat.

## Menutup dan merekonsiliasi

**Tutup Shift** menerima jumlah tunai yang **dihitung** di laci dan catatan
opsional. Layar menampilkan total yang diharapkan versus yang dihitung dan
menandai **selisih** — diberi label **Lebih** atau **Kurang** — sebelum
register menerima penutupan, sehingga selisih terlihat di kasir daripada di
akhir bulan. Penutupan ditolak selama masih ada transaksi berjalan; selesaikan
atau kosongkan keranjang terlebih dahulu. Ringkasan shift yang ditutup
langsung ditampilkan.

## Riwayat shift dan akhir hari

Layar manajemen shift menampilkan daftar semua shift dengan status, waktu
buka dan tutup, saldo awal dan jumlah dihitung, perkiraan tunai, selisih, dan
penjualan, serta membuka laporan lengkap per shift. **Laporan Akhir Hari**
merangkum shift hari ini: kartu KPI (total pendapatan, rata-rata penjualan,
void, diskon), rekonsiliasi tunai (total awal vs total dihitung vs total
diharapkan, dengan selisih bersih), rincian pembayaran, dan penjualan per jam
— dapat dicetak dan diekspor.

<!--
## Riwayat audit

Setiap transaksi, void, refund, penarikan, dan penyesuaian stok dicatat
dengan pengguna dan terminal yang melakukannya, sehingga setiap shift dapat
direkonsiliasi kembali ke jejak audit yang lengkap.

> Re-audit kesegaran 01-10-26: nol drift. Label dialog diverifikasi ulang
> (shifts.id.ftl:32-34); guard "keranjang harus kosong untuk menutup" kini
> di usePosShifts.ts:185-187; penjaga shift terbuka per pengguna kini juga
> dijaga indeks unik parsial. Semua klaim tetap berlaku.
> last audited 11-10-26 by docs-auditor
-->
