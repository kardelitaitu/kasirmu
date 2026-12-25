---
title: Terminal
description: "Daftarkan dan konfigurasikan terminal kasir.mu: binding perangkat, pengesampingan fitur, preferensi, status terminal, diagnostik, dan topologi."
category: guides
order: 5
updated: "2026-12-08"
---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · Re-audit of the Indonesian Terminals page, checked against the tree in its own right rather than as a copy of the English page. NO DRIFT FOUND, and notably the one defect the English twin carried is absent here: the English page said "Settings → System → System Diagnostics" while this page already reads **Pengaturan → Diagnostik Sistem**, which is correct — the settings sidebar is one flat 14-item list (SettingsNavTree.tsx:41-202) with no "System" group. Re-verified where the page's pointers lead: Settings → System Diagnostics is the `system-diagnostics` nav entry (:194-195), the Terminals screen is registered in the Tools section (terminals/register.tsx, section: 'tools', requiredRole: 'manager'), and the terminal model — name plus device identifier, device binding to a store and workspace instance, per-terminal sound/dark-mode/auto-zero, and the five override groups — matches FEATURE_GROUPS (TerminalManagementScreen.tsx:40) and the terminals commands. · NOT re-measured: a live register/deactivate/delete round-trip and a device binding honoured on a real boot. · Superseded 2026-09-09 stamp preserved below as plain te

STAMP MERGED INTO THIS ONE — superseded stamp(s) kept verbatim as plain text (delimiters stripped so they cannot nest):

Audit stamp: 2026-09-09 · DSH · status: ACCURATE AFTER REPAIR (1 finding) · Indonesian counterpart of en/terminals.md, same single finding repaired: "Buka layar Terminal" — Terminal berada di bagian Alat navigasi utama, bukan di Pengaturan (ui/src/features/terminals/register.tsx:8-16, section: 'tools'; nav-terminals = Terminal shared.id.ftl:249; nav-section-tools = Alat shared.id.ftl:234). · All other claims verified and left alone (full evidence list in the en/terminals.md stamp): pengenal perangkat hostname/MAC (terminals.ftl:18-19), peran manajer (register.tsx:8), kunci rahasia bersama opsional (terminals.ftl:20), metadata JSON, nonaktif/dihapus permanen (isActive, deleteTerminalScoped), pewarisan fitur paket + Setel ulang semua pengesampingan (TerminalManagementScreen.tsx:403,835-837), lima kelompok pengesampingan persis (FEATURE_GROUPS :38-96), preferensi volume suara/mode gelap/nolkan otomatis timbangan (api/settings.ts:110,116-118), binding ke toko + instance ruang kerja dengan kembali ke pemilih, dasbor multi-toko Terminal Aktif/Daring/Total (multi-store-stat-* multi-location.id.ftl:4-6), tampil di editor topologi dan tersinkron saat terhubung kembali. Label Terima for receiving (purchasing.id.ftl:74) and POS Toko / Tampilan Dapur for bindings use the app's own id labels. · Replacement sentence mirrors the page's own patterns; rest untouched. -->

## Apa itu terminal

Terminal — register yang Anda lihat di topologi — adalah perangkat yang
menjalankan kasir.mu: register kasir, tablet, atau layar dapur. Setiap terminal
punya nama dan pengenal perangkat (hostname atau alamat MAC) yang **Anda isi
sendiri** — tidak terdeteksi otomatis, dan pendaftaran ditolak tanpanya.
Mengelola terminal memerlukan peran manajer.

## Mendaftarkan terminal

Buka layar Terminal dari bagian Alat pada navigasi utama, lalu daftarkan
perangkat. Beri nama yang mudah dibaca
("Kasir Depan") dan pengenal perangkat (wajib — formulir ditolak sampai Anda
mengisinya), serta opsional kunci rahasia bersama
untuk autentikasi sinkron dan metadata JSON. Terminal dapat dinonaktifkan
atau dihapus kemudian; penghapusan bersifat permanen.

## Pengesampingan fitur

Secara bawaan, terminal mewarisi semua fitur yang diaktifkan paket Anda.
Pengesampingan memaksa fitur aktif atau nonaktif hanya untuk satu perangkat.
Pengesampingan dikelompokkan sesuai cara aplikasi mengaturnya:

- **Penjualan** — ritel, restoran, mesin diskon dan pajak, promosi, bundel
  produk, loyalitas, layar dapur, dan manajemen meja
- **Pembayaran** — tunai, kartu, dan multi-mata uang
- **Inventaris & Produk** — pelacakan inventaris, varian produk, kategori,
  dan pemindaian barcode
- **Perangkat Keras** — pencetakan struk, laci kas, tampilan pelanggan, dan
  pembaca NFC
- **Staf & Keamanan** — login staf, peran staf, manajemen shift, dan
  log audit
- **Sistem** — sinkron cloud, multi-toko, dan sakelar sistem lainnya

Contoh penggunaan: nonaktifkan pembayaran kartu di kiosk layanan mandiri,
atau nyalakan layar dapur untuk satu layar. Setel ulang semua pengesampingan
untuk mengembalikan terminal ke bawaan paket.

## Preferensi terminal

Setiap terminal menyimpan preferensinya sendiri: **volume suara**, **mode
gelap**, dan **nolkan otomatis timbangan saat boot**. Ini mengikuti
perangkat, bukan pengguna yang masuk, sehingga kasir dan layar dapur masing-
masing berperilaku sesuai kebutuhan lokasinya.

## Binding perangkat

Ikat terminal ke lokasi dan instance ruang kerja agar perangkat langsung membuka
layar itu alih-alih pemilih — layar dapur yang selalu Tampilan Dapur, kasir
yang selalu POS Ritel. Menghapus binding mengembalikan perangkat ke pemilih
ruang kerja.

## Status terminal

Dasbor multi-lokasi melacak terminal **aktif**, **daring**, dan **total** serta
menampilkan status terminal per lokasi, sehingga Anda dapat melihat sekilas
perangkat mana yang aktif dan bekerja. Perangkat melapor saat terhubung
kembali, dan terminal yang lama offline terlihat di sini sebelum menyebabkan
kejutan di kasir.

## Diagnostik

**Pengaturan → Diagnostik Sistem** menampilkan alasan setiap fitur
terbuka atau terkunci untuk Anda saat ini — gerbang yang sama yang
memberlakukan aplikasi, dengan alasan yang disebutkan. Layarnya hanya-baca
dan bekerja offline. Jika sebuah fitur diam atau tidak tersedia di perangkat,
mulai dari sana: layar itu akan menyebut gerbang yang memblokirnya daripada
membiarkan Anda menebak.

Dua lubang yang perlu diwaspadai sejak awal:

- **Uji cetak memakai tata letak yang terakhir disimpan.** Tombol uji cetak ada di
  kartu pengaturan **POS Toko**, di bawah *Tindakan Perangkat Keras* — bukan di
  kartu POS Restoran, yang tidak punya uji cetak. Tombol itu mencetak pengaturan
  struk *tersimpan* Anda (perintahnya membaca ulang dari basis data toko saat
  mencetak), jadi simpan draf dulu atau ujinya menampilkan yang lama.
- **Terminal yang tampak offline** (printer diam, tanpa sinyal) hampir
  selalu butuh terhubung lagi, bukan didaftarkan ulang. Periksa nama terminal
  dan pengenal perangkatnya (hostname atau MAC) serta status daring/aktifnya
di dasbor sebelum menghapus dan menambahkannya lagi.

## Terminal dalam topologi

Terminal muncul di editor topologi bersama lokasi dan gudang, dan tata letak
tersinkron ke setiap perangkat saat terhubung kembali. Lihat
[Lokasi & Topologi](../location/) dan [Ruang Kerja](../workspaces/).


<!--
### Diverifikasi ulang 2026-12-08 — dua koreksi kecil dan daftar koordinat yang lapuk

**Dikoreksi (kecil, kedua bahasa).** (1) Lubang uji cetak mengarahkan pembaca ke pengaturan struk
*POS Restoran*. Hanya ada satu tombol uji cetak di aplikasi dan letaknya di kartu **POS Toko** di
bawah *Tindakan Perangkat Keras*; kartu POS Restoran tidak punya. Mekanisme yang dijelaskan halaman
ini benar — perintahnya membaca ulang pengaturan struk dari basis data toko saat mencetak, jadi draf
yang belum disimpan bukan yang tercetak — tetapi tempatnya salah, dan itulah satu-satunya bagian yang
dipakai pembaca. (2) "Override dikelompokkan sebagaimana aplikasi mengelompokkannya" diikuti lima
butir; `FEATURE_GROUPS` punya **enam** grup. *Staf & Keamanan* dan *Sistem* digabung jadi satu butir,
jadi halaman ini kini mencantumkan keenamnya beserta anggotanya.

**Koordinat yang sudah bergeser.** `FEATURE_GROUPS` masih di
`ui/src/features/terminals/TerminalManagementScreen.tsx:40`, tetapi tiga kutipan lain di stempel
lama tidak lagi di tempat yang disebut: perintah binding perangkat ada di
`crates/kasirmu-bridge/src/terminals.rs:398` (`get_device_binding_scoped`),
`:872` (`set_device_binding_scoped`), dan `:943` (`clear_device_binding_scoped`), bukan
`:108`/`:226`/`:239`; tiga penghitung dasbor ada di `activeTerminals` `:195` dan `onlineTerminals`
`:196` `ui/src/features/locations/MultiStoreDashboardScreen.tsx` (terminal total adalah
`terminals.length` di markup), bukan `:166-167`; `ONLINE_THRESHOLD_MS = 5 * 60 * 1000` ada di `:19`,
bukan `:18`; dan sidebar pengaturan kini **17** item, bukan 14 seperti hitungan stempel — tetap
daftar datar, dengan `system-diagnostics` tetap entri tingkat atas di `SettingsNavTree.tsx:194`.

**Terverifikasi dan tidak berubah:** terminal masih terdaftar di bagian Tools navigasi utama dengan
`requiredRole: 'manager'` (`ui/src/features/terminals/register.tsx:7-15`); pengenal perangkat masih
wajib dan masih diketik tangan (`validate_not_empty("device_id", …)` di
`crates/kasirmu-bridge/src/terminals.rs`, placeholder "e.g. hostname or MAC address" di
`shared-ui/locales/terminals.ftl:18-19`); shared secret masih opsional dan masih berlabel
"Optional shared secret for sync authentication"; preferensi per terminal (volume suara, mode gelap,
auto-zero saat boot) masih mengikuti perangkat, bukan pengguna; dan binding masih kembali ke pemilih
ruang kerja saat dihapus.

> last audited 08-12-26 by docs-auditor
-->
