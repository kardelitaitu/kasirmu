---
title: Hari Pertama Beroperasi
description: "Daftar periksa hari pertama beroperasi dengan kasir.mu: verifikasi perangkat dan pembayaran, buka shift, serahkan konter, dan uji offline."
category: gettingStarted
order: 8
updated: "2026-09-30"
---

<!-- Audit stamp: 2026-12-08 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major, 1 minor) · Fifth pass.

MAJOR — langkah 2 mengarahkan pembaca ke kartu pengaturan yang salah, dan tombolnya tidak ada di sana. Tombol **Uji Cetak** ada di kartu **POS Toko**, di bagian Tindakan Perangkat Keras (`handleTestPrint` di `ui/src/features/settings/workspace-cards/WorkspaceStorePosSettings.tsx:136`, dirender di `:397`). Kartu POS Restoran mengatur printer dapur (`ui/src/features/settings/workspace-cards/WorkspaceRestaurantPosSettings.tsx:332-338`) tetapi tidak memiliki uji cetak sama sekali: string `workspace-pos-test-print` (`shared-ui/locales/settings.id.ftl:805`) hanya dirujuk satu komponen, yaitu POS Toko. Kesalahan lokasi yang sama sudah diperbaiki di `terminals.md` pada 2026-12-08; halaman ini mengulanginya dan terlewat. Catatan bahwa uji memakai pengaturan *terakhir disimpan* benar dan dipertahankan.

MINOR — "Kartu dan e-wallet masih dalam pengembangan" meremehkan apa yang sudah dikirim soal KARTU, dan draf pertama perbaikan ini mengoreksinya terlalu jauh ke arah sebaliknya. Yang terverifikasi: `card` adalah tab tender sungguhan tanpa gerbang rail — `TENDER_RAILS` mencantumkannya dengan `railCode: null` (`ui/src/features/sales/useLocalPaymentRails.ts:192`), dan panel kartunya dirender (`CardTenderPanel` (`ui/src/features/sales/PaymentModal.tsx:2863`)). Kartu hadiah dirender tetapi berlisensi (reset di `PaymentModal.tsx:382`), Pay Later hanya ritel (`:399`), dan rail EDC menjaga penyerahan ke mesin kartu, bukan tab-nya. Yang TIDAK terverifikasi: e-wallet dan transfer bank punya label terlokalisasi (`payment-method-ewallet` di `shared-ui/locales/sales.ftl:78`) tetapi tidak ada di `TENDER_RAILS`, jadi keduanya tidak punya tab sendiri; versi awal stempel ini menyebutnya "opsi tender sungguhan" hanya berdasar label, yaitu substitusi yang sama yang terus ditemukan audit ini. Halaman kini menyebut kartu, kartu hadiah dan Pay Later dan tidak mengatakan apa pun soal e-wallet atau transfer bank. Tidak ada yang diproses kasir.mu di kasir: `POST /api/payment/midtrans/qris` satu-satunya jalur gateway (`apps/cloud-server/src/config.rs:101`), dan permukaan Stripe di cloud server adalah penerima webhook untuk penagihan langganan, bukan pemroses kartu pedagang.

DIVERIFIKASI DAN DIBIARKAN: peran manajer pada halaman Terminal (requiredRole: 'manager' di `ui/src/features/terminals/register.tsx:8`, di bagian Tools `:14`); "hanya penjualan kasir itu yang dihitung" (get_shift_report menyaring per pengguna dan jendela shift di `crates/kasirmu-core/src/db/shifts.rs:445`); jalur kartu Staff Management ke kisi Tools pemilih ruang kerja; enam tautan relatif.

TIDAK diukur ulang: uji cetak, pembukaan shift, atau pengurasan antrean offline pada runtime — perilaku perangkat keras dan sesi yang tidak bisa dijalankan audit ini.

STAMP MERGED INTO THIS ONE (2026-12-08) — superseded body kept verbatim as plain text:

Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (2 minor) · Indonesian counterpart, audited at HEAD in the same pass as the en page. · MINOR 1: a copy typo, "layar struk memilki tombol" -> "layar struk memiliki tombol". MINOR 2: a garbled idiom, "di depan layar itu berlimat lipat nilainya" -> "di depan layar itu berlipat ganda nilainya" ("berlimat" is not a word; "berlipat ganda" is the intended phrase). Both were in body copy a customer reads. · VERIFIED AND LEFT ALONE: the same six pointers the en page carries all resolve; the ID terms match the app's Indonesian Fluent bundle (Ruang Kerja, Layar Dapur, Peran Pengguna); front matter parity with en/first-day.md is exact. · NOT reviewed: the Indonesian prose as copywriting — only the two defects above were touched. -->

Semua halaman sebelumnya masih latihan. Ini periksaan terakhir sebelum
pelanggan sungguhan berdiri di konter Anda. Kebanyakan masing-masing hanya
butuh satu menit.

## Daftar periksa

- Perangkat keras terikat dan merespons — printer, laci kas, pemindai.
      Lihat di bawah.
- Pembayaran terverifikasi — satu potongan QRIS sungguhan (atau uang
      masuk, uang keluar).
- Shift dibuka dengan float yang benar.
- Staf dibuat, PIN diketahui, ruang kerja ditugaskan.
- Uji coba offline sudah dilakukan sekali, agar tidak panik nanti.

## Verifikasi perangkat keras

1. Daftarkan perangkat sebagai terminal dari **bagian Tools** navigasi
   utama — peran manajer diperlukan: [Terminal](../terminals/).
2. **Printer struk** — tombol **Uji Cetak** ada di kartu pengaturan **POS
   Toko**, di bagian Tindakan Perangkat Keras; kartu POS Restoran mengatur
   printer dapur tetapi tidak punya uji cetak. Ujinya memakai pengaturan yang
   *terakhir disimpan*, jadi simpan draf tata letak Anda dulu atau uji memakai
   tata lama. Tata cetak dikonfigurasi per ruang kerja di Pengaturan.
3. **Laci kas** — terbuka saat pratinjau struk tunai; pastikan laci
   meletup saat pembayaran tunai.
4. **Pemindai barcode** — pemindai terdeteksi sebagai input HID: pindai
   salah satu produk uji ke kolom SKU kasir.

## Verifikasi satu pembayaran

Ambil satu potongan sungguhan sebelum buka: tunai sederhana — terima
pembayaran, cetak struk, dan pastikan hitungan kembalian cocok. QRIS
menampilkan kode QR dinamis untuk pelanggan (atau QR statis toko Anda);
pastikan potongan itu muncul di riwayat aplikasi. Kartu debit dan kredit sudah
tersedia sebagai pilihan: Anda mencatat pembayarannya, dan uangnya bergerak
lewat mesin kartu Anda sendiri — kasir.mu tidak memprosesnya. Kartu hadiah dan
Pay Later juga ditawarkan, yang terakhir hanya untuk ruang kerja ritel. QRIS
satu-satunya metode yang ditagihkan lewat gateway. Lihat [Pembayaran](../payments/).

## Buka hari dengan benar

Kasir membuka shift dari layar **Shift** sebelum melayani. Dialog
**Buka Shift** menerima **saldo awal** yang opsional — float di dalam laci
(misalnya `100.000`) agar penutupan bisa direkonsiliasi terhadapnya. Hanya
penjualan kasir itu yang dihitung di shift mereka. Lihat
[Shift & Rekonsiliasi](../shifts/).

## Serahkan konter

Buat setiap staf dari kartu **Manajemen Staf** di grid Tools pemilih ruang
kerja: nama, login, PIN, dan ruang kerja yang boleh dibuka — staf kasir
biasanya mendapat POS Ritel atau POS Restoran, dan dapur Layar Dapur. Kartu
yang tidak bisa dibuka hanya tampil tidak aktif. Lihat
[Peran Pengguna](../user-roles/) dan [Ruang Kerja](../workspaces/).

## Uji coba satu kali offline

Cabut kabel internet (atau matikan Wi-Fi) dan hitung satu transaksi.
Harusnya selesai seperti biasa, masuk antrean lokal, dan tersinkron saat
koneksi kembali. Sekali dengan Anda di depan layar itu berlipat ganda
nilainya dibanding esei-dokumentasi — [Mode Offline](../offline-mode/)
menjelaskan apa yang ditampilkan antrean.

Lanjut membaca · **Sebelumnya:** [Ruang Kerja](../workspaces/) · **Berikutnya:** [Shift & Rekonsiliasi](../shifts/) — ritme buka/tutup harian.

<!--
> last audited 08-12-26 by docs-auditor
-->
