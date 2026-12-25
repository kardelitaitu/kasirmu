---
title: Inventaris & Gudang
description: "Pantau stok lintas gudang di kasir.mu: level stok, penyesuaian, stok opname, batas peringatan, transfer, pesanan pembelian, dan riwayat pergerakan."
category: guides
order: 3
updated: "2026-12-08"
---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 minor, parity) · PARITY FIX: the English twin gained a reachability parenthetical on 2026-10-11 (the Inventory Transaction Log is part of the app but is not reachable from any navigation menu) and this page did not, so the pair diverged on the one sentence a reader would act on — the id page still told a reader the log exists without saying they cannot open it. Added in the same register as the sentence it follows. · Superseded 2026-09-09 stamp preserved below as plain quoted text (delimiters stripped so it cannot nest):

Audit stamp: 2026-09-09 · DSH · status: ACCURATE AFTER REPAIR (1 finding) · Indonesian counterpart of en/inventory.md, same single finding repaired: the transaction-log enumeration was extended to all seven movement types the screen actually covers (TransactionLogScreen.tsx:173-179), using the app's own id labels from inventory.id.ftl:140-146 — Penjualan, Void, Refund, Transfer, PO Diterima, Stok Opname, Penyesuaian Manual. The log screen itself was registered nowhere in ui/src on 2026-09-09 (unreachable from navigation) and the page said so at the time; flagged as app-side drift, not deleted. RE-MEASURED 2026-10-27: it IS reachable now — `inventory/register.tsx:39` registers `route: 'inventory-log'`, so the en page's stamp was corrected the same day and this note kept in step with it. · All other claims verified and left alone (full evidence list in the en/inventory.md stamp): alasan penyesuaian persis inventory.id.ftl:54-59, shift stok dengan placeholder "e.g., Night shift count" (inventory.ftl:74-75), filter status opname (api/inventoryCounts.ts:9), ambang per lokasi dengan fallback Global (Semua Lokasi) dan aktif/nonaktif terpisah (ThresholdConfigScreen.tsx:152-155,203,279-280), audit transit dengan tanda terlambat (TransitAuditScreen.tsx:68-112), pembatalan transfer mengembalikan stok (stock_transfers.rs:666-679), Terima pesanan pembelian masuk stok otomatis (purchasing.id.ftl:74 po-action-receive = Terima; purchase_orders.rs:395-470), Laporan Stok = nav-inventory-report (shared.id.ftl:261) dengan kolom stok/ambang/harga/biaya/margin/nilai stok cetak+CSV (inventory.ftl:57-65). · Replacement sentence composed from the page's own patterns; rest untouched. -->

## Level stok

Stok dilacak per produk per lokasi (gudang atau register). Transaksi mengurangi
stok secara otomatis, dan setiap register melayani dari lokasi yang
ditetapkan. Pemilih lokasi mengganti tampilan saat ini, sehingga level selalu
terbaca sesuai konteks.

## Penyesuaian

Penyesuaian stok berjalan dalam dua langkah: pilih produk, lalu pilih alasan —
**Isi ulang** (pengiriman pemasok), **Koreksi stok opname**, **Retur
pelanggan**, **Rusak / kedaluwarsa**, **Penghapusan / kedaluwarsa**,
**Transfer ke lokasi lain**, atau alasan kustom — dan masukkan perubahannya.
Setiap penyesuaian menulis entri buku besar pergerakan, sehingga setiap
perubahan dapat ditelusuri kembali ke siapa, kapan, dan mengapa.

## Stok opname

Stok opname merekonsiliasi sistem dengan jumlah fisik di rak. Mulai **shift
stok** (misalnya `Night shift count`), hitung, dan koreksi tercatat terhadap
shift tersebut. Opname terdaftar dengan filter status, dan masing-masing
membuka tampilan detail dengan riwayatnya, sehingga selisih yang ditemukan
belakangan tetap dapat dijelaskan.

## Batas stok dan peringatan

Peringatan stok rendah menandai produk di bawah ambang batasnya. Batas
dikonfigurasi per lokasi, dengan fallback **Global (Semua Lokasi)** untuk
produk tanpa pengaturan khusus lokasi, dan setiap batas dapat diaktifkan atau
dinonaktifkan secara terpisah.

## Transfer dan transit

Stok berpindah antar lokasi sebagai transfer yang tercatat. Item dalam transit
diaudit dengan sumber, tujuan, jumlah, dan waktu kirimnya; transit yang
terlambat ditandai agar tidak ada yang hilang di antara rak. Transfer yang
keliru dapat **dibalik**, mengembalikan stok ke lokasi asalnya.

## Pesanan pembelian

Pengisian ulang melalui pemasok melewati pesanan pembelian: kelola pemasok,
buat pesanan dengan pemasok dan tanggal pesanan, lalu **Terima** saat
pengiriman tiba — jumlah yang diterima masuk ke stok secara otomatis.

## Rutinitas kegawatan stok mingguan

Menghitung dengan cara alur di atas menyatu, berurutan:

1. **Rencanakan opname.** Buat stok opname dan buka **shift stok** (karena
   opname mencatat *siapa* dan *kapan*). Beri nama shift — `Night shift
   count` cukup untuk toko satu pemilik.
2. **Hitung rak.** Hitung secara fisik, lalu masukkan jumlah yang ada.
   Tahap ini hanya mencatat; belum ada yang terjual atau berpindah.
3. **Rekonsiliasikan opname.** Tutup shift. Koreksi antara sistem dan
   rak ditulis terhadap shift sebagai entri buku besar pergerakan, sehingga
   selisih di kemudian hari tetap bisa dijelaskan — filter status dan
   riwayat detail memungkinkan Anda membuka kembali opname mana pun.
4. **Sesuaikan hal yang bukan opname.** Kehilangan, kerusakan, dan retur
   pelanggan pakai **penyesuaian** manual dengan alasannya (Rusak /
   kedaluwarsa, Penghapusan / kedaluwarsa, Retur pelanggan…), bukan opname.
5. **Isi ulang dulu, baru pesan lagi.** **Terima** pesanan pembelian Anda
   agar jumlah baik masuk ke stok yang dapat dijual, lalu jalankan
   **Laporan Inventaris** untuk melihat peringatan batas stok baru yang
   muncul.

Dilakukan mingguan, putaran ini menjaga sistem tetap dekat dengan rak
sehingga satu angka buruk dapat ditelusuri dan bukannya menggunung.

## Laporan dan buku besar pergerakan

**Laporan Stok** menampilkan stok, batas, harga satuan dan biaya, margin,
serta nilai stok per produk, dan dapat dicetak atau diekspor sebagai CSV.
**Log Transaksi Stok** adalah buku besar di balik semuanya, mencakup
penjualan, void, refund, transfer, penerimaan pesanan pembelian (PO
Diterima), stok opname, dan penyesuaian manual — dari mana stok berasal dan
ke mana perginya. Log ini punya layarnya sendiri: **Log Transaksi**, di bagian
Inventaris pada menu, di balik izin `inventory:view` yang sama dengan bagian lain
halaman ini.


<!--
### Diverifikasi ulang 2026-12-08 — log-nya sudah bisa dijangkau, halaman ini masih menyembunyikannya

Hampir semua klaim di halaman ini diturunkan ulang dan tetap berlaku. Enam alasan penyesuaian plus
alasan kustom adalah key `inv-reason-restock` (`shared-ui/locales/inventory.ftl:40`) sampai
`inv-reason-other` (`shared-ui/locales/inventory.ftl:46`). Fallback batas stok adalah opsi
`inv-threshold-global-opt` (`shared-ui/locales/inventory.ftl:152`). Penerimaan pesanan pembelian
berjalan lewat `receive_purchase_order` (`crates/kasirmu-bridge/src/purchasing.rs:483`) dan
`receive_purchase_order_with_lines` (`crates/kasirmu-bridge/src/purchasing.rs:498`). Afordansi
cetak/CSV pada laporan memang yang disebut halaman ini.

**Koreksinya.** Halaman ini ditutup dengan memberitahu pembaca bahwa Log Transaksi "tidak dapat
dijangkau dari menu navigasi mana pun". Itu benar saat ditulis dan berhenti benar ketika putaran 161
mendaftarkan rute *dan* entri menu untuknya: `registerInventoryFeature` mendaftarkan halaman
`inventory-log` lalu `registerNavItem` untuk rute yang sama, `label: 'Transaction Log'`,
`i18nKey: 'nav-inventory-log'`, `section: 'inventory'`
(`ui/src/features/inventory/register.tsx:38` dan `:40-48`). Kunci menunya sendiri
`nav-inventory-log` (`shared-ui/locales/shared.ftl:336`), dan kembarannya dalam bahasa Indonesia
`nav-inventory-log` ada di `shared-ui/locales/shared.id.ftl:301`. Komentar kode di atas pendaftaran itu menyatakannya:
"this was a missing route, not a shell asymmetry". Tanda kurungnya dihapus dan kalimatnya kini
menyebut di mana layar itu berada. Perlu dicatat bahwa giliran 2026-10-11 justru yang menyebarkan
klaim basi ini — ia *menambahkan* tanda kurung itu ke twin ini demi paritas, dengan alasan itu
"satu-satunya kalimat yang akan ditindaklanjuti pembaca".

<!- -
> last audited 08-12-26 by docs-auditor
-->
