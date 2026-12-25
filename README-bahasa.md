<p align="center">
  <picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/branding/default/vector/logo-full-dark.svg">
  <img src="assets/branding/default/vector/logo-full.svg" alt="kasir.mu" width="280">
  </picture>
</p>

<h1 align="center">kasir.mu — aplikasi kasir yang tetap bisa jualan saat internet mati</h1>

<p align="center">
Aplikasi kasir (point-of-sale) offline-first untuk toko retail, kafe, dan restoran. kasir.mu berjalan sepenuhnya di perangkat yang sudah Anda miliki — setiap penjualan, pergerakan stok, dan struk tetap berfungsi tanpa koneksi sama sekali, lalu tersinkronisasi saat koneksi kembali. Gratis selamanya untuk satu toko; paket berbayar mulai Rp 49.000/bulan. Satu harga tetap, tidak pernah memotong hasil penjualan Anda.
</p>

<p align="center">
  *English: [README.md](./README.md) · [kasir.mu/en](https://kasir.mu/en)*
</p>

<p align="center">
  [**Unduh**](https://kasir.mu/id/download) · [Harga](https://kasir.mu/id/pricing) · [Dokumentasi](https://kasir.mu/id/docs) · [README teknis](./README-technical.md)
</p>

<p align="center">
[![Dev CI](https://github.com/kardelitaitu/kasirmu/actions/workflows/dev-ci.yml/badge.svg?branch=main)](https://github.com/kardelitaitu/kasirmu/actions/workflows/dev-ci.yml)
[![Lines of code](https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2Fkardelitaitu%2Fkasirmu%2Fmain%2Fstats.json&style=flat&labelColor=24292F)](./stats.json)
[![Release](https://img.shields.io/github/v/release/kardelitaitu/kasirmu?style=flat&labelColor=24292F&color=147EFB)](https://github.com/kardelitaitu/kasirmu/releases/latest)
[![Dibangun dengan Rust dan Tauri v2](https://img.shields.io/badge/dibangun%20dengan-Rust%20%2B%20Tauri%20v2-147EFB?style=flat&labelColor=24292F)](./README-technical.md)
[![Lisensi: proprietary](https://img.shields.io/badge/lisensi-proprietary-147EFB?style=flat&labelColor=24292F)](./LICENSE)
</p>
<br>

## Fitur utama

- **Jualan offline, sepenuhnya.** Kasir, stok, shift, refund, dan struk
  berjalan lokal di setiap terminal. Cloud hanya menerima sinkronisasi
  delta, tidak pernah menghalangi penjualan.
- **QRIS di semua paket.** QRIS statis dan dinamis sudah termasuk sejak
  paket Gratis — tanpa biaya transaksi, tanpa potongan omzet, di semua
  tingkatan.
- **Pakai perangkat yang sudah ada.** PC Windows, Mac, dan tablet Android
  yang Anda miliki; printer struk ESC/POS standar, barcode scanner HID, dan
  laci kasir melalui lapisan abstraksi perangkat keras.
- **Retail dan restoran dalam satu sistem.** Katalog, stok, pembelian,
  PIN staf dan rekonsiliasi shift, layar dapur (KDS), denah meja, promosi,
  dan loyalitas pelanggan.
- **Uang dihitung persis.** Nilai mata uang selalu bilangan bulat satuan
  terkecil — tidak ada floating point di dekat harga. Setiap penjualan,
  refund, dan penutupan shift adalah transaksi database di SQLite lokal.
- **Dua bahasa.** Bahasa Indonesia dan Inggris di seluruh aplikasi dan
  dokumentasi.
- **Data Anda terlindungi.** Paket ekspor terenkripsi (Argon2id +
  AES-256-GCM), cadangan database penuh, token tersimpan di keychain
  sistem operasi, dan nomor kartu disamarkan sejak awal — tidak pernah
  disimpan sebagai teks biasa.

## Platform

| Platform | Status |
|---|---|
| **Windows 10/11** | Mesin siap produksi; **tidak ada installer Windows pada v0.0.43** |
| **macOS** | Pilot (Apple Silicon) — DMG v0.0.43 diterbitkan **tanpa tanda tangan dan tanpa notarisasi**; Gatekeeper akan memberi peringatan saat pertama dibuka |
| **Tablet Android** | Pilot — APK bertanda tangan (sideload / closed track), sudah dikembangkan dan masih dalam pengujian |
| **Linux** | Dibangun untuk developer dan operator; tanpa janji dukungan merchant |
| **iOS / iPad** | Di luar beta |
| **Versi saat ini** | **v0.0.43** |

## Harga

Naik paket berarti membeli kapasitas — lebih banyak toko, register, dan
riwayat — bukan membeli kemampuan dasar untuk tetap berjualan. Detail
lengkap di [kasir.mu/id/pricing](https://kasir.mu/id/pricing); acuan resminya
[`docs/guides/user/subscription-tiers.md`](./docs/guides/user/subscription-tiers.md).

| Paket | IDR / bulan | USD / bulan | Tahunan (gratis 2 bulan) | Termasuk |
|---|---:|---:|---|---|
| **Free** | Rp 0 | $0 | — | 1 toko, 1 register, riwayat 3 bulan, hingga 200 produk, 1 staf. QRIS statis + dinamis. Offline penuh. Selamanya. |
| **Plus** | Rp 49.000 | $4.99 | $49.90 / Rp 490.000 | 1 toko, 2 register, riwayat 1 tahun, sinkronisasi cloud, dasbor penjualan harian, e-wallet/kartu Midtrans (dalam pengerjaan). |
| **Pro** | Rp 99.000 | $9.99 | $99.90 / Rp 990.000 | 2 toko, 5 register/toko, 2 layar KDS, riwayat 5 tahun, analitik, pembayaran kartu Stripe. |
| **Premium** | Rp 399.000 | $39.99 | $399.90 / Rp 3.990.000 | 5 toko, register tanpa batas, gudang, riwayat tanpa batas, loyalitas pelanggan, skrip Lua kustom. |
| **Enterprise** | Khusus | Khusus | Khusus | Skala tanpa batas, branding white-label, driver perangkat keras kustom, SLA khusus, cloud on-premise. |

## Keunggulan inti

- **Kasir tidak pernah terhalang.** Tanpa koneksi, tanpa cloud, tanpa
  izin untuk jualan — setiap penjualan selesai di terminal.
- **Uang dihitung persis.** Satuan minor integer dari ujung ke ujung,
  tanpa floating point di dekat harga, setiap penjualan adalah transaksi
  database.
- **QRIS tanpa potongan.** QRIS statis dan dinamis di semua paket
  termasuk Gratis. Tanpa biaya transaksi, tanpa persentase omzet.
- **Perangkat yang sudah Anda miliki.** PC, Mac, dan tablet Android yang
  ada; printer, scanner, dan laci kas standar. Tidak ada perangkat
  proprietary yang harus dibeli.
- **Register tidak saling menimpa.** Penjualan offline digabung secara
  deterministik saat tersambung kembali — konflik menjadi peristiwa
  rekonsiliasi untuk manajer, bukan kasir yang terhalang.

## Cara kerja

Terminal adalah sistemnya. Katalog, harga, pajak, stok, dan format struk
dijalankan di perangkat; cloud menerima paket sinkronisasi delta kecil saat
koneksi tersedia. Terminal yang offline tidak saling menimpa: penjualan dan
refund adalah catatan ledger yang hanya ditambah (append-only) dengan kunci
idempotensi dari klien, dan stok bergerak sebagai delta bertanda yang
dijumlahkan secara deterministik saat tersambung kembali. Jika dua register
yang terisolasi menjual SKU yang sama hingga stok minus, penjualan tetap
selesai di kasir dan peristiwa rekonsiliasi dibuat untuk manajer — kasir
tidak pernah terhalang.

<p align="center">
  <img src="./assets/how-it-works.png" width="920" alt="Transaksi POS online dan offline: kasir yang sama, ledger SQLite yang sama, struk yang sama; sinkronisasi langsung saat online, atau antre di outbox sampai koneksi kembali">
</p>

## Teknis

<p align="center">
  <img src="./assets/engineering-stack.png" width="920" alt="Stack teknis: shell Tauri v2, React + TypeScript, inti Rust, SQLite di perangkat, sinkronisasi PostgreSQL — dijaga 13.000+ tes, batas cakupan, dan gate CI">
</p>

Inti native Rust dan shell Tauri v2, frontend React/TypeScript, SQLite di
setiap terminal, PostgreSQL sebagai penerima sinkronisasi cloud, dan server
lisensi Go. Detail arsitektur, perintah, dan angka terverifikasi ada di
[`README-technical.md`](./README-technical.md) dan
[`docs/architecture/`](./docs/architecture/) (Bahasa Inggris).

- **13.000+ fungsi tes Rust** dan **900+ berkas tes frontend**, dengan batas
  bawah cakupan per-crate yang ditegakkan di CI
  ([`scripts/coverage-floors.json`](./scripts/coverage-floors.json)).
- **Mesin aturan Lua** untuk harga, happy hour, dan pajak lokal, dimuat
  saat aplikasi dimulai dari `plugins/`; perubahan berkas ditolak hingga
  aplikasi dimulai ulang, tidak pernah diterapkan langsung.

## Status dan peta jalan

Fase 1–7 dari [peta jalan 20 fase](./docs/guides/product/ROADMAP.md) sudah
selesai: jalur penjualan inti, pengerasan keamanan, siklus transaksi,
sinkronisasi cloud multi-toko, analitik dan i18n, ekosistem restoran, dan
cloud zero-compute. Berikutnya Fase 8, buku besar keuangan penuh.

Yang belum ada, secara terbuka: buku besar akuntansi penuh (Fase 8),
pembayaran e-wallet/kartu Midtrans dan kartu Stripe yang masih dalam
pengerjaan dan belum ditegakkan (QRIS sudah berfungsi hari ini), serta
pembuat laporan cloud kustom dan kasir suara yang ditunda.

## Mulai untuk developer

Prasyarat: [Rust](https://rustup.rs/) 1.88+ dan
[Node.js](https://nodejs.org/) 26 (versi yang dipin CI; lihat `.nvmrc`).

```bash
git clone https://github.com/kardelitaitu/kasirmu.git
cd kasirmu
cargo build --workspace
cd ui && npm ci --no-audit --no-fund && cd ..
cd apps/desktop-tauri && cargo tauri dev
```

Panduan lengkap: [`docs/guides/developer/QUICKSTART.md`](./docs/guides/developer/QUICKSTART.md)
dan [`README-technical.md`](./README-technical.md). Kontribusi diatur di
[`CONTRIBUTING.md`](./CONTRIBUTING.md); laporan keamanan melalui
[`SECURITY.md`](./SECURITY.md).

## Lisensi dan kontak

**Proprietary dan Rahasia — Hak cipta (c) 2024–2026 kontributor kasir.mu /
Seluruh hak dilindungi.** Ini perangkat lunak komersial proprietary; lihat
[LICENSE](./LICENSE) untuk ketentuan resminya.

- **Situs web:** [https://kasir.mu](https://kasir.mu)
- **Dukungan dan lisensi:** support@kasir.mu
</p>
<br>
