---
title: Selamat Datang di kasir.mu
description: Apa itu kasir.mu, apa yang membuatnya berbeda, dan bagaimana dokumentasi ini disusun — perangkat keras, paket, dan titik awal tiap pembaca.
category: gettingStarted
order: 1
updated: "2026-12-26"
---

<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE AFTER REPAIR (3 major, 2 minor) · Stempel sebelumnya 2026-10-11 menandai halaman ini ACCURATE; lima klaim sudah menyimpang, dan satu memang tidak pernah benar.
     DIPERBAIKI — kartu: butir QRIS menyebut kartu dan e-wallet "dalam perjalanan", padahal `card` adalah tab tender tanpa gerbang rail dan hanya penyelesaiannya yang di pihak pedagang.
     DIPERBAIKI — perangkat: daftar menjanjikan pembaca NFC; tidak ada driver NFC di HAL, dan NFC hanya muncul sebagai hak fitur.
     DIPERBAIKI — paket: "paket berbayar menambahkan lebih banyak lokasi" salah untuk Plus, dan "pembayaran QRIS" hanya benar untuk QRIS dinamis, karena paket Gratis punya QRIS statis.
     DIPERBAIKI — langkah aktivasi: mengulang kedua hal di atas.
     DIPERBAIKI — gudang: ditawarkan sebagai titik awal tanpa menyebut bahwa ruang kerja Gudang adalah Premium ke atas; di paket Gratis wizard tidak menawarkannya.
     DIVERIFIKASI — tender kartu: `TENDER_RAILS` (`ui/src/features/sales/useLocalPaymentRails.ts:192`) mencantumkan card dengan rail null, jadi tidak ada rail yang menjaga tab itu.
     DIVERIFIKASI — pole display: `SerialCustomerDisplay` adalah driver CD5220/Emax sungguhan (`crates/kasirmu-hal/src/drivers/serial_display.rs:68`), karena itu "layar pelanggan (pole display)" dipertahankan.
     DIVERIFIKASI — lokasi: `max_locations` (`crates/kasirmu-core/src/subscription/tier.rs:85`) bernilai 1 untuk Free, OneTime dan Plus, dan 2 untuk Pro.
     DIVERIFIKASI — register: `max_pos_instances` (`crates/kasirmu-core/src/subscription/tier.rs:104`) bernilai 1 untuk Free, 2 untuk Plus, 5 untuk Pro.
     DIVERIFIKASI — riwayat: `sales_history_days` (`crates/kasirmu-core/src/subscription/tier.rs:173`) bernilai 90 hari di paket Gratis, yaitu 3 bulan yang disebut.
     DIVERIFIKASI — gerbang QRIS: `supports_qris` (`crates/kasirmu-core/src/subscription/tier.rs:217`) mengembalikan false di paket Gratis, jadi hanya bentuk dinamis yang berbayar.
     DIVERIFIKASI — gudang: `max_warehouses` (`crates/kasirmu-core/src/subscription/tier.rs:124`) bernilai Some(0) di bawah Premium.
     DIVERIFIKASI — jenis ruang kerja: `allows_workspace_type` (`crates/kasirmu-core/src/subscription/tier.rs:294`) hanya mengizinkan store, restaurant dan admin di bawah Plus.
     DIPERTAHANKAN — label Shop dan Restaurant or cafe, paket gratis yang mulai saat peluncuran tanpa kartu, kode pemulihan 6 digit, pemberitahuan rotasi paling banyak sekali per 24 jam, organisasi dokumentasi dua tingkat, dan setiap tautan rute internal yang masih dilaporkan resolve oleh `check-site-links.py`.
     TIDAK DIUKUR ULANG — perkiraan lima belas menit di Mulai Cepat dan uji aktivasi langsung. -->

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · First audit stamp on this page (its en twin carries none either). Verified against the tree: the platform claim matches README.md (Windows is the production-ready build; macOS/Linux/Android/iOS in progress) and the two shipped locales are exactly en + id (ui/src/i18n/index.ts:62 LocaleCode = 'en' | 'id', getAvailableLocales :105-106); Free is free-forever with one location, one register and 3-month history (SubscriptionTier::Free, crates/kasirmu-core/src/subscription/tier.rs:21, max_locations :96-104, sales_history_days :173-179 → 90); the warehouse workspace starts at Premium (max_warehouses :124-130 returns 0 below Premium, and allows_workspace_type denies the warehouse type below it); the five role presets named in the settings page are pemilik/admin/manajer/staf/auditor; reinstate-by-email with a 6-digit recovery code and a 24-hour rotation throttle are both real (apps/license-server/activate.go:73 window: 24 * time.Hour; desktop_link_email.go:7,109 "a 6-digit code"); every internal link the page carries resolves to a real sibling page (terminals, location, workspaces, quickstart, first-day, activation, installation, setup-wizard, first-sale, inventory, licensing, user-roles). · NOT re-measured: a live fresh-install walkthrough and the wizard's own screen copy. -->

## Apa itu kasir.mu?

kasir.mu adalah platform kasir (POS) offline-first untuk kafe, restoran, dan
ritel. Semua fitur tetap berjalan tanpa koneksi internet — transaksi, shift,
stok, dan pengaturan ditulis ke database lokal lebih dulu, lalu tersinkron ke
cloud begitu koneksi kembali.

Tersedia untuk macOS di Apple Silicon saat ini, dengan Windows, Linux, dan
Android dalam perjalanan, dan langsung mendukung bahasa Inggris dan Bahasa
Indonesia.

## Apa yang membuatnya berbeda

- **Offline-first** — koneksi yang hilang tidak pernah memblokir transaksi.
  Tetap bekerja tanpa koneksi sama sekali, dan semuanya menyusul saat Anda
  kembali online.
- **Native QRIS** — terima pembayaran QR Indonesia secara native, dan catat
  tender kartu yang Anda selesaikan di mesin Anda sendiri, disesuaikan untuk
  pasar Indonesia.
- **Ruang Kerja** — satu aplikasi, banyak peran: kasir untuk ritel atau
  layanan meja, layar dapur, inventaris, dan admin dalam satu instalasi.
- **Sinkron cloud** — semua register melihat produk, harga, dan stok yang
  sama, dengan tenant yang terisolasi per akun.

## Yang bisa Anda lakukan

- **Menjual** — transaksi ritel atau layanan meja, terima tunai dan
  pembayaran QRIS, dan bagi hari menjadi shift kasir dengan jejak audit
  lengkap.
- **Mengelola stok** — inventaris dengan gudang, transfer, stok opname, dan
  pesanan pembelian.
- **Menjalankan tim** — peran staf dari pemilik hingga auditor, rekonsiliasi
  shift, dan log audit.
- **Memutuskan dengan data** — dasbor penjualan harian, laporan penjualan,
  menu engineering, dan analitik.
- **Berkembang** — loyalitas, kartu hadiah, promosi, kiosk layanan mandiri,
  dan topologi multi-lokasi.

## Perangkat keras & perangkat

kasir.mu bekerja dengan perangkat keras yang sudah ada di kasir: pemindai
barcode, printer struk, laci kas, dan layar pelanggan (pole display). Perangkat
dikelola sebagai terminal — daftarkan, ikat ke lokasi dan ruang kerja, lalu
sesuaikan fitur per perangkat. Lihat [Terminal](../terminals/) dan
[Lokasi & Topologi](../location/).

## Paket & harga

kasir.mu **gratis selamanya** untuk memulai — satu lokasi, satu register, dan
riwayat penjualan 3 bulan. Paket berbayar menambahkan lebih banyak register, dan
mulai Pro lebih banyak lokasi, plus sinkron cloud dan otomasi;
ruang kerja gudang mulai paket Premium. Lihat [Lisensi & Paket](../licensing/).

## Pilih titik awal Anda

Wizard pengaturan dan pemilih ruang kerja dibangun di sekitar beberapa bentuk
toko. Pilih milik Anda dan dokumentasi sejajar dengan layar yang benar-benar
akan Anda lihat:

- **Toko ritel atau warung** — kisi produk, barcode, stok. Provisi sebagai
  🛒 **Toko**; bekerja di **POS Ritel**. Mulai dari
  [Transaksi Pertama Anda](../first-sale/) dan
  [Inventaris & Gudang](../inventory/).
- **Restoran atau kafe** — kategori menu, meja, dapur. Provisi sebagai
  🍽️ **Restoran atau kafe**; bekerja di **POS Restoran**, dan tambahkan
  **Layar Dapur** saat juru masak butuh antrean tiket. Mulai dari
  [Transaksi Pertama Anda](../first-sale/) dan [Ruang Kerja](../workspaces/).
- **Gudang atau back office** — stok masuk/keluar dan laporan. Ruang kerja
  **Gudang** adalah ruang kerja Premium ke atas: di paket Gratis wizard
  tidak menawarkannya dan ruang kerjanya tidak bisa dibuka. Ruang ini
  mencakup produk, level stok, bundel, dan laporan inventaris; manajer
  bekerja dari **Admin**. Mulai dari
  [Inventaris & Gudang](../inventory/).

Tidak yakin? Jalur [Mulai Cepat](../quickstart/) berlaku untuk semua bentuk
— jalur ini memprovisi salah satu di atas, menambah produk uji, dan menghitung
transaksi uji terlepas dari pilihan Anda.

### Hanya mencoba-coba?

Mengunduh untuk mencoba, tanpa konter sungguhan untuk dipakai — itulah jalur
[Mulai Cepat](../quickstart/), dan jalur ini tidak mengikat apa pun: paket
gratis dimulai saat peluncuran tanpa kartu, tanpa biaya, dan tanpa pengaturan
yang tidak bisa Anda bersihkan nanti. Wizard menawarkan mode tertaut akun
sebagai bawaan — pilih **Offline saja** di wizard bila Anda ingin bekerja
tanpa akun —
tambahkan dua produk uji, hitung satu transaksi uji, dan Anda sudah melihat
seluruh putarannya — penjualan, struk, dan penghitungan shift semuanya
berjalan seperti sungguhan. Saat siap, [Aktivasi](../activation/) dan
sinkron cloud mengubahnya menjadi register yang hidup.

## Mulai dari sini

Terburu-buru? [Mulai Cepat](../quickstart/) membawa Anda dari unduhan ke
kasir yang siap dihitung dalam sekitar 15 menit.

1. [Pasang kasir.mu](../installation/) di Mac dengan Apple Silicon — paket
   gratis dimulai saat peluncuran pertama, tanpa kartu dan tanpa biaya. Anda
   dapat memilih **Offline saja** di wizard bila tidak ingin menautkan akun.
   Windows, Linux, Android, dan Mac Intel segera hadir; belum ada unduhan
   untuk platform tersebut.
2. Jalankan [Wizard Pengaturan](../setup-wizard/) — akun (atau offline
   saja), jenis toko, login owner.
3. [Aktifkan kunci lisensi](../activation/) saat siap membuka lebih banyak
   register, sinkron cloud dan, mulai Pro, lokasi tambahan.
4. [Transaksi pertama Anda](../first-sale/) dari ruang kerja yang Anda
   butuhkan — [Ruang Kerja](../workspaces/) mencakup POS Ritel, POS
   Restoran, Layar Dapur, dan Gudang — bahkan tanpa internet.

Akan buka hari ini? Daftar periksa [Hari Pertama Beroperasi](../first-day/)
mencakup verifikasi perangkat, pembukaan shift, dan penyerahan konter
kepada staf.

## Instal ulang atau terkunci?

Register baru, disk direset, atau aplikasi meminta **kode pemulihan**? Itu
normal dan aman: mengaktifkan ulang dengan email + kunci lisensi tetap
menjalankan POS, dan kode 6 digit dari email Anda memulihkan manajemen
lisensi. Setiap rotasi kunci juga mengirim pemberitahuan email, maksimal
sekali per 24 jam. Lihat [Instal ulang atau pemulihan lisensi](../activation/#instal-ulang-atau-pemulihan-lisensi).

## Cara dokumentasi disusun

- **Memulai** — instal, aktivasi, transaksi pertama Anda, dan pilih ruang
  kerja tempat Anda bekerja.
- **Panduan** — alur kerja harian: pembayaran, shift, inventaris, lokasi,
  terminal, dan cara mode offline serta sinkron cloud menjaga Anda tetap
  berjalan.
- **Referensi** — lisensi, paket, pengaturan, dan [Glosarium](../glossary/) istilah POS.

## Mendapatkan bantuan

Buntu? Halaman [dukungan](../../support/) menghubungkan Anda ke tim, dan
dokumentasi lainnya mencakup aktivasi, pembayaran, sinkron, dan lainnya.

Setelah konter berjalan, [Pengaturan & Data](../settings/) adalah peta semua
layar konfigurasi dalam satu tempat.

---

Lanjut membaca · **Berikutnya:** [Mulai Cepat](../quickstart/) — jalur 15 menit menuju konter siap pakai.

<!--
> last audited 09-12-26 by docs-auditor
-->
