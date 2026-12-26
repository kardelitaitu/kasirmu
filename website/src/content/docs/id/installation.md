---
title: Instalasi
description: "Pasang kasir.mu langkah demi langkah: persyaratan sistem, mengunduh dan memasang aplikasi, peluncuran pertama, pembaruan, dan langkah berikutnya."
category: gettingStarted
order: 3
updated: "2026-12-26"
---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · First audit stamp on this page; Indonesian translation of en/installation.md, audited the same day. · THE SUPPORT TABLE, CHECKED AGAINST A CONTRADICTION THAT LOOKS REAL AND IS NOT, exactly as the en twin records it: .github/workflows/release.yml builds and publishes macOS and Linux installers — the matrix includes desktop-linux (AppImage+deb), desktop-windows (NSIS+MSI) and desktop-macos (dmg) — and a release job hard-fails if any of the three expected artefacts is missing. The table is nonetheless CORRECT because it states SUPPORT, not build output, and the product's own stance is identical: README.md:329 says Windows is "the only working production-ready build" and lists Linux builds as in development. Preview installers exist; supported platforms are narrower. Left as written, and recorded so a future `.dmg` grep does not "correct" a correct table. · VERIFIED: the Windows requirement (WebView2 available on Windows 10/11) matches the shell's own startup note (apps/desktop-tauri/src/lib.rs:71, `WebView2Loader.dll` at startup); the installer name shape `kasir.mu_<versi>_x64-setup.exe` / `.msi` matches the NSIS+MSI bundle targets; "Pengaturan → Diagnostik Sistem → Periksa Pembaruan" resolves — the nav label is `settings-nav-system-diagnostics` = "Diagnostik Sistem" in shared-ui/locales/settings.id.ftl:71 and the update check lives on that page; "no rollback button" matches the signature-verified single-direction updater; the first-run wizard and the free-tier-starts-on-first-launch flow match activation.md and setup-wizard. · NOT re-measured: a real install on macOS/Linux, and the updater handshake against a published release. · The footer below is an internal marker, stripped from the built site by rehype-strip-audit-footer.mjs. -->

## Persyaratan sistem

| Platform                              | Status        |
| ------------------------------------- | ------------- |
| macOS (Apple Silicon / arm64)         | Siap          |
| Windows 10 / 11 (64-bit)              | Segera hadir  |
| Linux (x86_64, glibc 2.31+ — Ubuntu 20.04 dan lebih baru) | Segera hadir |
| Android (tablet & ponsel)             | Segera hadir  |

RAM 4 GB dan ruang disk kosong 1 GB disarankan.

> **Catatan:** Build macOS Apple Silicon (v0.0.43) adalah satu-satunya
> unduhan yang tersedia saat ini. Belum ada build untuk Mac Intel, dan
> belum ada unduhan Windows, Linux, atau Android — platform tersebut
> sedang dalam pengerjaan dan akan muncul di sini saat penginstalnya
> mulai dipublikasikan.

## Unduh dan pasang

Unduh dari [halaman unduh](../../download/) — tidak diperlukan akun.
Penginstalnya sendiri dipublikasikan di
[GitHub Releases](https://github.com/kardelitaitu/kasirmu/releases).

**macOS (Apple Silicon)** — unduh `kasir.mu_0.0.43_aarch64.dmg` beserta
berkas checksum-nya, `kasir.mu_0.0.43_aarch64.dmg.sha256`, lalu verifikasi
unduhan sebelum membukanya. Di Terminal, dari folder tempat berkas diunduh:

```sh
shasum -a 256 kasir.mu_0.0.43_aarch64.dmg
cat kasir.mu_0.0.43_aarch64.dmg.sha256
```

Hash yang dicetak `shasum` harus sama dengan hash di berkas
`.dmg.sha256`. Jika tidak sama, hapus berkas `.dmg`, unduh ulang, dan
jangan buka berkas yang tidak cocok itu.

Setelah checksum cocok, buka berkas `.dmg`, seret **kasir.mu** ke
**Applications**, lalu keluarkan (eject) disk image tersebut.

Build ini belum ditandatangani (unsigned, tidak dinotarisasi Apple),
sehingga Gatekeeper akan memperingatkan saat peluncuran pertama bahwa
pengembangnya tidak dapat diverifikasi. Peringatan itu memang wajar untuk
unduhan ini — tetapi hanya lewati peringatan tersebut untuk berkas yang
checksum-nya cocok seperti di atas dan yang berasal dari halaman unduh
atau GitHub Releases. Untuk membukanya pertama kali, Control-klik (klik
kanan) **kasir.mu** di **Applications**, pilih **Open**, lalu konfirmasi
**Open**. Jika macOS masih memblokirnya, buka **System Settings**, masuk ke
**Privacy & Security**, gulir ke pesan tentang kasir.mu, lalu pilih **Open Anyway**.

**Windows** — segera hadir. Belum ada penginstal Windows yang dapat
diunduh saat ini.

## Peluncuran pertama

Wizard pengaturan menanyakan akun (atau pengaturan tanpa akun), jenis toko,
dan login owner — lihat [Wizard Pengaturan](../setup-wizard/). Paket gratis
dimulai pada peluncuran pertama; Anda dapat naik paket kapan saja dari
Pengaturan → Lisensi & Langganan.

## Pembaruan

kasir.mu memeriksa pembaruan saat dimulai dan membagikan satu jawaban yang sudah tenang
ke seluruh aplikasi, lalu menampilkan **banner pembaruan** ketika ada rilis yang lebih
baru. Banner juga menawarkan pemasangan, dan ia membuat cadangan basis data lebih dulu
(`ui/src/hooks/useUpdaterInstall.ts:179`). Pembaruan diverifikasi tanda tangannya dan
dipasang lewat penginstal platform, jadi tidak ada yang diterapkan tanpa konfirmasi
Anda. Tidak ada tombol rollback — versi sebelumnya dapat dipasang ulang secara
manual dari halaman rilis.

Anda juga dapat memeriksa secara manual dari **Pengaturan → Diagnostik Sistem**.
Kartu desktop menampilkan versi yang berjalan, tombol **Periksa lagi** dan **Pasang
pembaruan** (banner menawarkan pemasangan yang sama tanpa membuka Pengaturan), dan
pil versi di bilah status desktop menjalankan ulang pemeriksaan saat diklik.
Saat build Android meluncur, halaman yang sama akan memuat pembaruan APK — **Periksa Pembaruan**,
unduhan yang dapat dilanjutkan, dan serah terima ke penginstal paket Android — dan
pil versi desktop tidak ditampilkan di sana (shell tablet tidak memiliki plugin
pembaruan desktop).

## Langkah berikutnya

[Transaksi pertama Anda](../first-sale/), atau lihat [aktivasi](../activation/)
saat siap membuka lebih banyak lokasi dan sinkron cloud.

---

Lanjut membaca · **Sebelumnya:** [Mulai Cepat](../quickstart/) · **Berikutnya:** [Wizard Pengaturan](../setup-wizard/)

<!--

<!--
### Diverifikasi ulang 2026-12-08 — satu kontrol yang tidak ada di shell yang dijelaskan halaman ini

Tabel platform TIDAK disentuh, dan alasannya tercatat sejak 2026-10-11: tabel itu menyatakan
dukungan, bukan keluaran build. `release.yml` memang membangun AppImage+deb, dmg, dan NSIS+MSI
(`.github/workflows/release.yml:121-168`; baris `bundles`) dan mengunggah ketiganya ke rilis
GitHub (`softprops/action-gh-release` di `:850`), sementara README menyebut build Windows sebagai satu-satunya
yang siap produksi. Itu keputusan produk yang konsisten, bukan kontradiksi. Batas "macOS 12" juga
dibiarkan: `apps/desktop-tauri/tauri.conf.json` tidak mendeklarasikan versi minimum macOS sama sekali
(hanya aplikasi mobile yang punya `minimumSystemVersion`), dan halaman unduh menyebut angka yang sama,
jadi angka itu pernyataan produk yang berdiri sendiri.

**Yang salah.** Kalimat "Anda dapat memeriksanya kapan saja dari Pengaturan → Diagnostik Sistem →
Periksa Pembaruan" mengarahkan pembaca desktop ke tombol yang tidak dirender di shell desktop.
Kartu itu dipasang dengan penjaga shell `isTabletShell`
(`ui/src/features/settings/screens/SystemDiagnosticsScreen.tsx:41`), dan perintah di baliknya
 dead-ref: ok: koordinat di bawah adalah pohon 2026-12-08; shell sudah dipisah (2622605de) dan probe sudah dirombak (97108244b) 
adalah `check_app_update` (`apps/mobile-tauri/src/commands/updater.rs:175`) yang hanya
 dead-ref: ok: pembacaan 2026-12-08 yang sama; perintah tablet pindah ke app_builder.rs:548 
terdaftar di `apps/mobile-tauri/src/lib.rs:1508` — shell desktop tidak punya perintah itu sama
sekali. Permukaan
pembaruan di desktop adalah `useVersionStatus` (`ui/src/hooks/useVersionStatus.ts:4-14`, satu probe
`updater.check()` per sesi) yang dikonsumsi `ui/src/app/UpdateBanner.tsx`, dan banner itu membuat
cadangan SQLite sebelum memasang (`:62`). Bagian ini sekarang memisahkan keduanya.

**Dipertahankan setelah diperiksa:** nama penginstal `kasir.mu_<versi>_x64-setup.exe` cocok dengan
`productName` di `apps/desktop-tauri/tauri.conf.json:3` dan target NSIS+MSI; verifikasi tanda tangan
nyata (`pubkey` di `tauri.conf.json:68-77`, `scripts/verify/verify-updater-signature.mjs`); tidak ada tombol
rollback; WebView2 tersedia di Windows 10/11; wizard penyiapan dan "paket gratis mulai saat peluncuran
pertama" tetap cocok dengan `setup-wizard` dan `activation`.

**Drift kode ditandai, tidak ditambal (historis).** Shell desktop tidak punya jalan manual untuk memeriksa
pembaruan sama sekali — tidak ada perintah maupun tombol. Itu pilihan desain yang wajar, tetapi
berarti satu-satunya cara pengguna desktop memaksa pemeriksaan adalah memulai ulang aplikasi; audit ini
mencatatnya dan tidak menambahkan UI. Bacaan itu benar pada 2026-12-08 dan digantikan pada 2026-12-14
oleh `025cb484f` (`DesktopUpdateCard`, dipasang di halaman diagnostik desktop pada
`ui/src/features/settings/screens/SystemDiagnosticsScreen.tsx:48`).

### Diverifikasi ulang 2026-12-17 — shell desktop SEKARANG punya pemeriksaan pembaruan manual

`DesktopUpdateCard` (`ui/src/features/settings/screens/DesktopUpdateCard.tsx`) dipasang di shell
desktop oleh baris yang sama yang memasang kartu tablet
(`ui/src/features/settings/screens/SystemDiagnosticsScreen.tsx:48`). Kartu itu menampilkan versi
yang berjalan dari probe `useVersionStatus` bersama, menawarkan **Pasang pembaruan** saat ada
pembaruan, dan **Periksa lagi** di setiap status yang sudah tenang; **Periksa lagi** memanggil
`resetVersionStatus()` (`ui/src/features/settings/screens/DesktopUpdateCard.tsx:63-65`,
didefinisikan di `ui/src/hooks/useVersionStatus.ts:362`), jadi pengguna desktop tidak lagi harus
memulai ulang aplikasi untuk memaksa pemeriksaan. Pil versi di bilah status juga menjalankan
ulang probe itu (`ui/src/components/StatusBar.tsx:260-266`).

**Mengapa halaman ini berubah.** Versi sebelumnya halaman ini mengatakan pemeriksaan manual hanya
ada di aplikasi tablet dan bahwa "aplikasi desktop Windows tidak punya tombol itu: pemeriksaan saat
mulai dan bannernya adalah seluruh permukaannya". Itu berhenti benar saat kartu desktop hadir.
Bagian di atas sekarang menjelaskan kedua shell dalam satu paragraf.

**Yang TIDAK berubah.** Shell tablet tidak mendaftarkan plugin pembaruan desktop dan bilah status
menyembunyikan pil versi di sana (`ui/src/components/StatusBar.tsx:140,298`); `UpdateBanner`
mengembalikan null di shell itu saat `isTablet` bernilai true (`ui/src/app/UpdateBanner.tsx:251`). Permukaan manual tablet tetap
kartu APK dengan perintah `check_app_update`
(`apps/mobile-tauri/src/app_builder.rs:548`). Kata "khusus Android" dipertahankan untuk kartu itu.

> last audited 18-12-26 by docs-auditor
-->
