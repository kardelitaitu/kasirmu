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
  <em>English: <a href="./README.md">README.md</a> · <a href="https://kasir.mu/en">kasir.mu/en</a></em>
</p>

<p align="center">
  <a href="https://kasir.mu/id/download"><strong>Unduh</strong></a> · <a href="https://kasir.mu/id/pricing">Harga</a> · <a href="https://kasir.mu/id/docs">Dokumentasi</a> · <a href="./README-technical.md">README teknis</a>
</p>

<p align="center">
<a href="https://github.com/kardelitaitu/kasirmu/actions/workflows/dev-ci.yml"><img src="https://github.com/kardelitaitu/kasirmu/actions/workflows/dev-ci.yml/badge.svg?branch=main" alt="Dev CI"></a>
<a href="https://github.com/kardelitaitu/kasirmu/blob/stats-badge/stats.json"><img src="https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2Fkardelitaitu%2Fkasirmu%2Fstats-badge%2Fstats.json&style=flat&labelColor=24292F" alt="Lines of code"></a>
<a href="https://github.com/kardelitaitu/kasirmu/releases/latest"><img src="https://img.shields.io/github/v/release/kardelitaitu/kasirmu?style=flat&labelColor=24292F&color=147EFB" alt="Release"></a>
<a href="./README-technical.md"><img src="https://img.shields.io/badge/dibangun%20dengan-Rust%20%2B%20Tauri%20v2-147EFB?style=flat&labelColor=24292F" alt="Dibangun dengan Rust dan Tauri v2"></a>
<a href="./LICENSE"><img src="https://img.shields.io/badge/lisensi-proprietary-147EFB?style=flat&labelColor=24292F" alt="Lisensi: proprietary"></a>
</p>
<br>

## Fitur utama

- **Retail dan restoran dalam satu sistem.** Katalog, stok, pembelian,
  PIN staf dan rekonsiliasi shift, layar dapur (KDS), denah meja, promosi,
  dan loyalitas pelanggan.
- **Alur kasir yang lengkap.** Checkout, inventaris, shift, refund, dan
  struk — semua lokal, semua bisa offline.
- **Dua bahasa.** Bahasa Indonesia dan Inggris di seluruh aplikasi dan
  dokumentasi.
- **Data Anda terlindungi.** Paket ekspor terenkripsi (Argon2id +
  AES-256-GCM), cadangan database penuh, token tersimpan di keychain
  sistem operasi, dan nomor kartu pembayaran tidak pernah disimpan
  atau ditampilkan — pembayaran kartu berjalan lewat terminal/gateway,
  jadi tidak ada PAN yang masuk ke database.


## Platform

**Windows 10/11** platform pilot utama · **macOS** pilot (Apple Silicon) ·
**Tablet Android** pilot, masih dalam pengujian · **Linux** untuk
developer/operator · **iOS / iPad** di luar beta.

v0.0.43 adalah rilis terbit terakhir dan hanya menerbitkan DMG macOS
arm64 tanpa tanda tangan — tidak ada build Windows, Android, atau Linux,
dan Gatekeeper akan memberi peringatan saat pertama dibuka. v0.0.44
masih dalam pengembangan.

**Versi saat ini** | **v0.0.44** (masih dalam pengembangan; v0.0.43 adalah rilis terbit terakhir)


## Harga

Naik paket berarti membeli kapasitas — lebih banyak toko, register, dan
riwayat — bukan membeli kemampuan dasar untuk tetap berjualan. Detail
lengkap di [kasir.mu/id/pricing](https://kasir.mu/id/pricing); acuan resminya
[`docs/guides/user/subscription-tiers.md`](./docs/guides/user/subscription-tiers.md).

<p align="center">
  <img src="./assets/pricing.svg" width="920" alt="Harga: Free Rp 0, Plus Rp 49.000, Pro Rp 99.000, Premium Rp 399.000 per bulan; toko, register, riwayat, checkout offline, QRIS tanpa biaya, sinkronisasi cloud">
</p>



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
  <img src="./assets/how-it-works.svg" width="920" alt="Transaksi POS online dan offline: kasir yang sama, ledger SQLite yang sama, struk yang sama; sinkronisasi langsung saat online, atau antre di outbox sampai koneksi kembali">
</p>

## Teknis

<p align="center">
  <img src="./assets/engineering-stack.svg" width="920" alt="Stack teknis: shell Tauri v2, React + TypeScript, inti Rust, SQLite di perangkat, sinkronisasi PostgreSQL — dijaga 18.000+ tes, batas cakupan, dan gate CI">
</p>

Inti native Rust dan shell Tauri v2, frontend React/TypeScript, SQLite di
setiap terminal, PostgreSQL sebagai penerima sinkronisasi cloud, dan server
lisensi Go. Detail arsitektur, perintah, dan angka terverifikasi ada di
[`README-technical.md`](./README-technical.md) dan
[`docs/architecture/`](./docs/architecture/) (Bahasa Inggris).

- **18.000+ fungsi tes Rust** dan **1.000+ berkas tes frontend**, dengan
  batas bawah cakupan yang ditegakkan di CI: per-crate untuk Rust
  ([`scripts/coverage-floors.json`](./scripts/coverage-floors.json)) dan
  per-berkas (95%) serta total (96%) untuk server lisensi Go
  ([`scripts/go-coverage-floors.json`](./scripts/go-coverage-floors.json)).
- **Mesin aturan Lua** untuk harga, happy hour, dan pajak lokal, dimuat
  saat aplikasi dimulai dari `plugins/`; perubahan berkas ditolak hingga
  aplikasi dimulai ulang, tidak pernah diterapkan langsung.

## Status dan peta jalan

Fase 1–7 dari [peta jalan 20 fase](./docs/guides/product/ROADMAP.md) sudah
selesai: jalur penjualan inti, pengerasan keamanan, siklus transaksi,
sinkronisasi cloud multi-toko, analitik dan i18n, ekosistem restoran, dan
cloud zero-compute. Berikutnya Fase 8, buku besar keuangan penuh, yang
belum dimulai.

Yang belum ada, secara terbuka: penandatanganan/notarisasi masih menjadi
gerbang masuk pilot yang belum terpenuhi — belum ada installer
Windows/macOS bertanda tangan dan belum ada APK Android bertanda tangan
(sideload atau jalur tertutup, bukan Play Store) yang diterbitkan, dan
belum ada platform yang terbukti produksi dalam skala besar. Build uji desktop dan
Android debug tanpa tanda tangan dapat muncul di prerelease bergulir
`dev-builds`; itu bukan build pilot. Buku besar
akuntansi penuh belum ada (pendapatan, COGS, laba kotor, kas shift,
riwayat pembelian, serta piutang/utang sudah ada; bagan akun dan jurnal
double-entry menyusul di Fase 8). QRIS statis dan dinamis sudah berfungsi
hari ini, gratis di semua paket termasuk Free; e-wallet/kartu Midtrans
di toko dan kartu Stripe belum live — pengerasan webhook sudah masuk,
penegakan tender dan tier belum — dan checkout global Paddle nonaktif
serta gagal aman hingga diaktifkan. Pembuat laporan cloud kustom dan
kasir suara ditunda.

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
