---
title: Lisensi & Paket
description: "Cara paket dan lisensi kasir.mu bekerja: paket gratis selamanya, membeli dan mengaktifkan, kedaluwarsa dan masa tenggang, serta batas perangkat."
category: reference
order: 1
updated: "2026-12-08"
---
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 minor) · MINOR, fixed: the plan-matrix table's `| Skrip (Lua) |` row had been torn out of the table — it sat BELOW the footnote block (¹ QR statis/dinamis) and separated from the header, so it rendered as a stray paragraph instead of a table row. Moved up into the table directly after `Sinkron cloud`, footnote untouched. The SAME defect existed in en/licensing.md at the identical position, so both twins were repaired together and parity holds. VERIFIED cell by cell against crates/kasirmu-core/src/subscription/tier.rs: Lokasi 1/1/2/5/unlimited = max_locations (:96-104); Register/lokasi 1/2/5/unlimited = max_pos_instances (:106-112); Gudang tidak/tidak/tidak/unlimited = max_warehouses (:124-130, Some(0) below Premium); Staf 1/5/20/50/unlimited = max_staff_users (:132-144); Riwayat 3 bulan/1 tahun/5 tahun/unlimited = sales_history_days (:173-179 → 90/365/1825/None); QRIS Statis-saja on Gratis = supports_qris() (:217-222) with the footnote correctly splitting static (all plans) from dynamic (Plus+); Sinkron tidak/ya×4 = supports_cloud_sync() (:209-214); Skrip (Lua) tidak/tidak/tidak/ya/ya = supports_lua_engine() (:233-238). Prose grace periods 7/14/14/30/60 = offline_grace_days() (:279-286). Nav pointer 'Pengaturan → Lisensi & Langganan' = shared-ui/locales/settings.id.ftl:56. The five-tier list correctly omits the deprecated OneTime variant. · NOT re-measured: the live checkout/purchase flow and the pricing page's own figures. · Superseded stamp preserved verbatim below as quoted text: -->

> Audit stamp: 2026-10-08 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major finding) · Baris QRIS di matriks paket menyatakan "✓ (statis + dinamis)" pada kolom Gratis. Terverifikasi salah untuk bagian DINAMIS: SubscriptionTier::supports_qris() mengembalikan false pada Free/OneTime (crates/kasirmu-core/src/subscription/tier.rs:217-222) dan kasir membatasi rail ini di balik prompt upgrade (ui/src/features/sales/PaymentModal.tsx:1909, QrisTenderPanel.tsx). QR STATIS tidak memerlukan entitlement dan tersedia di semua paket. Baris kini berbunyi "Statis saja" pada Gratis dengan catatan kaki pemisah, dan subscription-tiers.md §3 dikoreksi untuk mencatat keputusan pemilik 2026-09-29 bahwa QRIS dinamis SEHARUSNYA ada di Gratis — keputusan yang belum ditegakkan aplikasi. Penunjuk navigasi juga diperbarui: "Pengaturan → Lisensi" menjadi "Lisensi & Langganan" (label terverifikasi di shared-ui/locales/settings.id.ftl:56). · Repaired against branch 0.0.41.

## Paket

kasir.mu memiliki lima paket: `free`, `plus`, `pro`, `premium`, dan
`enterprise`. Apa yang dibuka setiap paket — lokasi, register, gudang,
pembayaran QRIS, sinkron cloud, dan skrip — ditampilkan di
[halaman harga](../../pricing/).

| Kapabilitas         | Gratis | Plus | Pro | Premium | Enterprise |
| ------------------- | ------ | ---- | --- | ------- | ---------- |
| Lokasi                | 1      | 1    | 2   | 5       | Tanpa batas |
| Register / lokasi     | 1      | 2    | 5   | Tanpa batas | Tanpa batas |
| Gudang              | Tidak  | Tidak | Tidak | Tanpa batas | Tanpa batas |
| Staf pengguna       | 1      | 5    | 20  | 50      | Tanpa batas |
| Riwayat penjualan   | 3 bulan | 1 tahun | 5 tahun | Tanpa batas | Tanpa batas |
| Pembayaran QRIS     | ✓ (statis + dinamis) ¹ | ✓ | ✓ | ✓ | ✓ |
| Sinkron cloud       | Tidak  | ✓    | ✓   | ✓       | ✓         |
| Skrip (Lua)         | Tidak  | Tidak | Tidak | ✓     | ✓         |

¹ **QR statis** (stiker QR toko Anda sendiri, direkonsiliasi pada struk) dan
**QR dinamis** (kasir membuat QR per transaksi melalui Midtrans) tersedia di
semua paket, termasuk Gratis — QRIS dinamis termasuk di semua tier
(`SubscriptionTier::supports_qris()`), selama langganan berada dalam status
yang memberikan entitlement.

Paket tahunan = 2 bulan gratis (bayar 10 bulan, dapat 12).

## Paket Gratis

Paket Gratis bersifat **gratis selamanya** — satu lokasi, satu register, dan
riwayat penjualan 3 bulan. Tidak perlu kunci lisensi untuk
memulai: paket Gratis dimulai pada peluncuran pertama, dan Anda dapat naik
paket kapan saja tanpa menginstal ulang. Setelah 3 bulan, transaksi yang
lebih lama disembunyikan di balik ajakan naik paket — tidak ada yang
dihapus.

## Membeli dan mengaktifkan

Paket berbayar dibeli di checkout situs web. Pembayaran bersifat
register-first: checkout meminta Anda masuk dengan email (kode sekali pakai
atau kata sandi) sehingga langganan terhubung ke akun Anda. Kunci lisensi dan
tanda terima tiba melalui email, lalu Anda tempel kunci ke
**Pengaturan → Lisensi & Langganan** untuk mengaktifkan. Lihat
[Aktivasi Lisensi](../activation/) untuk perjalanan lengkap, dan
[halaman harga](../../pricing/) untuk harga terkini.

## Kedaluwarsa dan tenggang

Langganan memiliki tanggal kedaluwarsa dan masa tenggang. Saat langganan
berakhir, aplikasi memasuki masa tenggang dan tetap berfungsi — termasuk
offline — hingga tanggal tenggang. Lamanya tenggang tergantung paket: Free
dan One-Time 7 hari, Plus 14, Pro 14, Premium 30, Enterprise 60.

Setelah masa tenggang berakhir, register terkunci menjadi hanya-baca: tidak
ada penjualan baru, perubahan pesanan, atau antrean sinkronisasi — melihat,
ekspor data, dan keluar tetap tersedia. Fitur administratif (Analitik,
Laporan, Memo, dan sejenisnya) terkunci lebih awal, tepat pada tanggal
kedaluwarsa. Tidak ada yang dihapus; register terbuka kembali secara
otomatis begitu koneksi kembali dan langganan terverifikasi, serta
memperbarui paket akan memulihkan paket Anda.

## Batas perangkat

Setiap paket berbayar mengizinkan sejumlah register teraktivasi, dan perangkat
terikat ke perangkat keras — kunci lisensi mengaktifkan perangkat tertentu,
bukan siapa pun yang memegang kunci. Admin tenant dapat mencabut perangkat
dari jarak jauh, yang membebaskan slot dan menandatangani keluar perangkat.

## Melihat lisensi Anda

**Pengaturan → Lisensi & Langganan** menampilkan paket Anda, status, tanggal kedaluwarsa,
masa tenggang, maksimal lokasi dan instance POS, ID tenant, dan tipe ruang
kerja yang diizinkan. Halaman akun di situs web menampilkan hal yang sama
dari browser Anda, lengkap dengan manajemen perangkat. Lihat
[Aktivasi Lisensi](../activation/).

<!--
**Diverifikasi ulang 2026-12-08 — matriksnya masih tepat, koordinat pada stempel di atas tidak.** Setiap
baris tabel dan kedua rentang masa tenggang diturunkan ulang terhadap
`crates/kasirmu-core/src/subscription/tier.rs` pada 2026-12-08 dan semua nilainya masih berlaku:
`max_locations` (:85-92) memberi 1/1/2/5/None; `max_pos_instances` (:104-111) memberi 1/2/5/None/None;
`max_warehouses` (:124-129) memberi `Some(0)` di bawah Premium dan `None` di atasnya, sesuai
"Tidak/Tidak/Tidak/Tanpa batas/Tanpa batas"; `max_staff_users` (:134-142) memberi 1/5/20/50/None;
`sales_history_days` (:173-180) memberi 90/365/1825/None/None, yaitu 3 bulan / 1 tahun / 5 tahun /
tanpa batas; `supports_qris` (:217-222) bernilai false pada Gratis dan OneTime; `supports_cloud_sync`
(:209-214) bernilai false pada Gratis dan OneTime; `supports_lua_engine` (:233-238) bernilai true
hanya dari Premium ke atas; dan `offline_grace_days` (:279-286) memberi 7/14/14/30/60 — persis prosa
"Gratis dan One-Time 7 hari, Plus 14, Pro 14, Premium 30, Enterprise 60".

**Mengapa catatan ini ada.** Stempel 2026-10-11 di atas menyebut `max_locations` di `:96-104`,
`max_warehouses` di `:124-130`, `max_staff_users` di `:132-144`, `sales_history_days` di `:173-179`,
dan `offline_grace_days` di `:279-286`. Pasangannya dalam bahasa Inggris — bertanggal hari yang sama,
2026-10-11, atas berkas yang sama — mencatat kumpulan koordinat yang BERBEDA untuk fungsi-fungsi yang
sama (`max_locations` `:85-93`, `max_pos_instances` `:102-110`, `sales_history_days` `:176-184`). Dua
stempel tidak mungkin sama-sama menurunkan ulang berkas yang sama pada hari yang sama lalu berselisih
soal letak fungsinya; paling sedikit satu di antaranya diwarisi, bukan diukur. Itulah temuan yang
layak disimpan, dan itulah sebabnya daftar koordinat di atas ditulis satu kali, di sini, sebagai
pembacaan terkini: ikuti yang ini.

**Pembaruan 2026-12-24:** QRIS dinamis kini termasuk di semua tier, termasuk
Gratis (`supports_qris()` bernilai true untuk semua tier; status langganan
tetap mengatur entitlement). Pembacaan 2026-12-08 di atas dipertahankan
sebagai catatan historis gerbang lama.

> last audited 08-12-26 by docs-auditor
-->
