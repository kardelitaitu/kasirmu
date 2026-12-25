---
title: Mulai Cepat
description: "Dari unduh hingga kasir kasir.mu siap hitung dalam sekitar 15 menit: pasang, provisi toko, tambah produk, dan lakukan transaksi uji pertama."
category: gettingStarted
order: 2
updated: "2026-12-26"
---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 minor) · Indonesian counterpart, audited at HEAD in the same pass as the en page. · MINOR: the install line read "paket gratis dimulai saat peluncuran pertama, tanpa perlu akun" (the free plan starts on first launch, no account needed), which overstated the same way its en sibling did — the wizard's default mode is `'linked'` (ProvisioningFlow.tsx:218). Reworded to name both routes. · VERIFIED AND LEFT ALONE: front matter parity with en/quickstart.md is exact (category/order/updated); all nine relative links resolve; the IDR and Asia/Jakarta defaults match ProvisioningFlow.tsx:147-148. · NOT reviewed: the Indonesian prose as copywriting — only the overstated claim was touched. -->

## Jalur singkat

Halaman ini adalah rute ngebut melewati persiapan: pasang, provisi, tambah
dua produk, hitung satu transaksi. Setiap nomor menautkan halaman rinci
bila Anda ingin penjelasan lengkapnya.

## 1. Pasang (3 menit)

[Unduh kasir.mu untuk macOS (Apple Silicon)](../../download/) lalu pasang. Paket gratis dimulai saat
peluncuran pertama; Anda bisa menjalankannya offline tanpa akun, atau
menautkan akun untuk memakai sinkron cloud. **Perangkat keras juga tidak butuh
akun** — printer, laci uang, dan pemindai berbicara ke kasir lewat USB, serial,
Bluetooth, atau LAN, jadi semuanya berfungsi pada kasir yang offline saja.
Rincian dan kebutuhan sistem ada di [Instalasi](../installation/).

## 2. Provisi (5 menit)

Saat peluncuran pertama, wizard pengaturan menanyakan tiga hal dalam satu
layar dengan bilah progres: tautkan akun (atau pilih **Offline saja**),
tentukan apakah tokonya **ritel** atau **restoran**, lalu buat login owner
dengan PIN. Pengaturan memakai IDR (Asia/Jakarta); ini bisa diubah nanti di
Pengaturan. Wizard dijelaskan per isian di [Wizard Pengaturan](../setup-wizard/).

## 3. Tambah satu-dua produk (3 menit)

Buka ruang kerja yang dibuat wizard untuk Anda, tambahkan kategori
(misalnya: **Minuman**), lalu satu produk dengan nama, harga, dan kategori.
Dua produk sudah cukup untuk uji coba. Alur katalog lengkap — varian, stok,
barcode — ada di [Inventaris & Gudang](../inventory/) dan
[Transaksi Pertama Anda](../first-sale/).

## 4. Hitung satu transaksi (2 menit)

Sentuh produk, tekan **Bayar**, terima uang tunai (kembalian dihitung
otomatis) atau tampilkan kode QRIS, lalu cetak struk. Itulah seluruh putaran
yang akan diulang staf Anda sepanjang hari. Lihat
[Transaksi Pertama Anda](../first-sale/) untuk versi layar-per-layar.

## 5. Setelah transaksi uji

- **Jual sungguhan** — aktifkan lisensi untuk membuka lebih banyak lokasi
  dan sinkron cloud: [Aktivasi Lisensi](../activation/).
- **Ikat perangkat keras Anda** — printer struk, laci kas, pemindai:
  [Terminal](../terminals/).
- **Tambah staf dan shift** — agar pemasukan harian dapat direkonsiliasi:
  [Shift & Rekonsiliasi](../shifts/) dan [Peran Pengguna](../user-roles/).

Lanjut membaca · **Sebelumnya:** [Selamat Datang](../welcome/) · **Berikutnya:** [Instalasi](../installation/)

<!--

<!--
### Diverifikasi ulang 2026-12-08 — satu kependekan yang membuat pedagang mendaftar akun tanpa perlu

Semua jumlah langkah dan kontrol yang disebut halaman ini masih berlaku. Wizard memang satu formulir
dengan rel kemajuan tiga tik — `STEPS` (`ui/src/features/setup/ProvisioningFlow.tsx:199`) berisi Akun,
Toko, Pemilik, dalam urutan yang sama — dan mata uang serta zona waktu yang diprovisikan adalah IDR dan
Asia/Jakarta, ditampilkan di layar, bukan dikirim diam-diam: `PROVISION_CURRENCY`
(`ui/src/features/setup/ProvisioningFlow.tsx:147`) dan `PROVISION_TIMEZONE`
(`ui/src/features/setup/ProvisioningFlow.tsx:148`). Tombol di langkah terakhir memang "Pay":
`sale-pay-button` (`shared-ui/locales/sales.ftl:10`).

**Yang salah.** "menautkan akun untuk memakai sinkron cloud dan perangkat keras" menyarangkan perangkat
keras ke dalam akun. Tidak ada yang menggantungkan perangkat keras pada akun tertaut: kasir berbicara
dengan printer, laci uang, dan pemindai lewat transport lokal, dan perintah perangkat keras ber-scope
`discover_hardware_scoped` (`apps/desktop-tauri/src/commands/hardware.rs:188`) memeriksa sesi staf,
tidak pernah tenant. Pembaca kalimat lama akan membuat akun hanya untuk mencolok printer — gesekan yang
tidak diminta produk. Kalimatnya kini memisahkan sinkron cloud (akun) dari perangkat keras (lokal, dua
duanya bisa).

**Dipertahankan setelah diperiksa:** paket gratis mulai saat peluncuran pertama; mode provisi yang
bawaannya menautkan akun (dikoreksi pada 2026-10-11); "offline saja" sebagai pilihan penyiapan yang
nyata; sakelar ritel/restoran; penunjuk katalog dan transaksi pertama.

> last audited 08-12-26 by docs-auditor
-->
