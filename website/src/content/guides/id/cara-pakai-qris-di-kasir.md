---
title: "Cara Pakai QRIS di Kasir Toko & Warung"
description: "Panduan lengkap cara pakai QRIS di kasir toko dan warung. Perbedaan QRIS statis vs dinamis, pencatatan otomatis, biaya MDR, dan cara menghindari nota palsu."
target: "cara pakai QRIS di kasir"
commercialParent: "kasir-qris"
pair: "how-to-accept-qris-at-pos"
updated: "2026-12-26"
order: 6
---

<!-- Audit stamp: 2026-12-08 · docs-auditor · status: VERIFIED (1 wording tightened).
     No factual finding: this page states the same product behaviour as its English twin,
     which was corrected the same day (the "reference tracking" bullet with no field behind
     it is gone from both). Re-checked against the tree for this locale:
     - the manual tender is `qris_manual` (`ui/src/features/sales/PaymentModal.tsx:83`);
     - it shows the location's own static payload via `staticQrisPayload` (`ui/src/features/sales/useLocalPaymentRails.ts:261`);
     - the dynamic path is the two-phase Midtrans charge, first phase `qr_issued` (`ui/src/api/qris-auto.ts:1-12`);
     - the server credential is `midtrans_server_key` (`apps/cloud-server/src/config.rs:100-113`);
     - the end-of-day split the page promises is the report's `totals by method` (`ui/src/features/sales/EodReportScreen.tsx:367`).
     TIGHTENED: "antrean terisolasi" (an isolated queue) is not a thing the code has — a pending
     electronic payment is a queued sale finalisation replayed once the gateway confirms, so the
     sentence now says that.
     The MDR percentages are Bank Indonesia's published tariffs, not a product claim, and are left
     as written.
     VERIFIED AND KEPT: the static-vs-dynamic explanation, the offline caveat (dynamic QRIS needs a
     bank round trip), and "termasuk paket Gratis", which matches the owner ruling recorded in
     `supports_qris` (`website/src/content/pricing/en.ts:155-185`) and must not be reported as drift.
     · Convention note: user-facing Astro page; the footer below is stripped from the built site. -->

Dalam beberapa tahun terakhir, kebiasaan pembayaran konsumen di Indonesia berubah sangat cepat. Dari warung kopi, kedai makan, hingga toko kelontong di permukiman, semakin banyak pembeli yang bertanya: *"Bisa bayar pakai QRIS, Mas?"*. Pelanggan kini terbiasa keluar rumah hanya membawa ponsel pintar tanpa dompet fisik atau uang tunai.

Bagi pemilik usaha kecil, menyediakan opsi pembayaran digital melalui Quick Response Code Indonesian Standard (QRIS) bukan lagi sekadar pelengkap, melainkan penentu apakah pelanggan jadi berbelanja atau batal karena tidak membawa uang pas. Namun, cara menerapkan QRIS di meja kasir sangat menentukan kelancaran operasional toko Anda.

Memahami cara kerja QRIS di sistem kasir—terutama perbedaan antara QRIS statis dan QRIS dinamis—akan melindungi toko Anda dari risiko kecurangan sekaligus mempercepat antrean pelanggan.

## QRIS Statis vs QRIS Dinamis: Apa Bedanya di Meja Kasir?

Banyak pedagang pemula mengira semua QRIS itu sama. Padahal di meja kasir ada dua bentuk implementasi yang sangat berbeda:

### 1. QRIS Statis (Stiker Toko)
Ini adalah bentuk QRIS yang paling umum dijumpai di warung tradisional: selembar stiker akrilik yang dicetak dan ditempel di dekat meja pembayaran. Stiker ini memuat kode identitas toko (NMID) permanen.

- **Cara bayar:** Pelanggan memindai stiker QR, lalu **mengetik sendiri nominal pembayaran** di aplikasi dompet digital atau mobile banking mereka, kemudian menekan tombol transfer.
- **Kelemahan di kasir:** Kasir harus memeriksa layar ponsel pelanggan satu per satu untuk memastikan nominal yang diketik benar dan status transfer berhasil. Kasir juga harus mencatat transaksi tersebut secara manual ke pembukuan atau sistem POS.

### 2. QRIS Dinamis (Terintegrasi Kasir)
Pada QRIS dinamis, kode QR dibuat secara otomatis oleh sistem kasir untuk setiap transaksi belanja. Kode ini ditampilkan di layar monitor kasir, tablet, atau dicetak langsung di lembar tagihan.

- **Cara bayar:** Sistem kasir menjumlahkan total belanjaan (misalnya Rp47.500) dan membuat kode QR unik yang sudah **mengunci nominal tersebut**. Pelanggan cukup memindai dan memasukkan PIN keamanan tanpa perlu mengetik angka rupiah.
- **Kelebihan di kasir:** Begitu dana berhasil ditransfer oleh pembeli, sistem kasir menerima notifikasi penyelesaian (*settlement*) secara instan. Struk kasir otomatis tercetak dan status transaksi langsung ditandai lunas tanpa kasir perlu memeriksa HP pelanggan.

## Bahaya Mengandalkan Stiker QRIS Statis Saat Toko Ramai

Menggunakan stiker QRIS statis memang murah dan mudah di awal, tetapi menyimpan celah keamanan operasional yang berbahaya:

1. **Penipuan Bukti Transfer Palsu (Fake Screenshot):** Modus penipuan paling marak adalah pembeli nakal menunjukkan tangkapan layar transfer palsu yang dibuat melalui aplikasi edit foto. Di jam sibuk saat antrean panjang, kasir yang lelah sering kali hanya melirik sekilas tanpa memverifikasi mutasi rekening.
2. **Salah Ketik Nominal Belanjaan:** Karena pembeli mengetik nominal sendiri, kesalahan manusiawi sering terjadi. Belanjaan senilai Rp85.000 bisa saja salah diketik menjadi Rp58.000 atau Rp8.500. Toko mengalami kerugian selisih kas tanpa disadari hingga rekapitulasi malam hari.
3. **Antrean Kasir Tersendat:** Meminta setiap pelanggan menunjukkan layar ponsel mereka, mencocokkan nama toko, dan menunggu konfirmasi SMS/aplikasi memakan waktu 30–60 detik per pelanggan. Pada jam makan siang atau akhir pekan, jeda ini membuat antrean kasir mengular.

## Cara Menggunakan QRIS Terintegrasi di Kasir Toko

Untuk mengadopsi pembayaran digital yang aman dan cepat, ikuti langkah-langkah standar operasional kasir modern:

### Langkah 1: Input Barang Belanjaan
Kasir memasukkan produk ke keranjang belanja melalui pemindaian barcode atau memilih menu di layar kasir seperti biasa.

### Langkah 2: Pilih Metode Pembayaran QRIS
Di layar checkout, kasir memilih tombol pembayaran QRIS. Sistem kasir akan menghubungi gateway pembayaran untuk menghasilkan kode QR unik dengan nominal belanja terkunci.

### Langkah 3: Pelanggan Memindai Kode QR
Tunjukkan kode QR di layar tablet kasir atau layar khusus pelanggan (*customer facing display*). Pelanggan memindai kode menggunakan aplikasi e-wallet (GoPay, OVO, DANA, ShopeePay) atau mobile banking apa pun (BCA, Mandiri, BRI, BNI).

### Langkah 4: Verifikasi Otomatis dan Cetak Struk
Setelah pelanggan mengonfirmasi pembayaran di ponselnya, gateway pembayaran mengirimkan sinyal konfirmasi ke sistem kasir dalam hitungan detik. Kasir otomatis mencatat penjualan, memotong stok inventaris, dan mencetak struk belanja fisik.

## Berapa Biaya Transaksi QRIS (MDR)?

Bank Indonesia menetapkan tarif *Merchant Discount Rate* (MDR) resmi yang sangat terjangkau bagi usaha mikro dan kecil:

- **Usaha Mikro (UMI):** Transaksi hingga Rp100.000 dikenakan MDR 0% (gratis). Untuk transaksi di atas Rp100.000, tarif MDR dipatok maksimal 0,3%.
- **Usaha Kecil, Menengah, dan Reguler:** Dikenakan tarif standar 0,7%.

Sebagai ilustrasi: jika pelanggan berbelanja senilai Rp50.000 di toko mikro Anda, potongan biaya MDR adalah Rp0. Jika transaksi sebesar Rp150.000, potongan hanya Rp450. Biaya ini jauh lebih murah dibandingkan biaya sewa mesin EDC konvensional atau risiko uang kembalian hilang.

Pastikan Anda memilih sistem kasir yang meneruskan tarif resmi tanpa memungut biaya markup tersembunyi per transaksi.

## Solusi QRIS di kasir.mu: Fleksibel untuk Statis dan Dinamis

Melalui [aplikasi kasir QRIS](/id/kasir-qris/) kasir.mu, pemilik toko tidak dipaksa memilih satu metode saja. Anda mendapatkan fleksibilitas penuh di semua paket, termasuk paket Gratis:

- **Dukungan QRIS Dinamis Terintegrasi:** Terhubung langsung dengan Midtrans untuk menghasilkan QR per transaksi, polling status otomatis, dan pencetakan struk instan tanpa perlu mesin EDC fisik tambahan.
- **Dukungan QRIS Statis (Manual):** Bagi toko yang ingin tetap memakai stiker QR toko fisik yang sudah ada, muatan QR statis lokasi ditampilkan di layar pembayaran dan penjualan dicatat sebagai tender **QRIS Manual**, sehingga rekap tutup kasir harian tetap memisahkan QRIS dari tunai dan kartu.
- **Semua paket, termasuk Gratis:** QRIS dinamis tersedia di semua paket harga, termasuk paket Gratis — kasir di Mac Apple Silicon yang sudah Anda pakai cukup, tanpa perlu sewa mesin EDC.

## QRIS di Warung: Nominal Kecil, Antrean Cepat

Di warung atau toko kelontong, QRIS terasa berbeda dibanding toko besar. Nominal transaksi kecil, antrean nyata di depan meja, dan pemilik sering merangkap jadi kasir. Tiga kebiasaan ini yang membedakan:

- **Biarkan nominal ikut di dalam kode.** Dengan stiker statis, setiap pembeli mengetik nominal sendiri — kesalahan paling umum di warung adalah kurang satu nol pada nominal kecil, dan baru ketahuan saat tutup kasir. Kode dinamis membawa total belanja yang persis, pembeli tinggal konfirmasi.
- **Jadikan stiker sebagai cadangan, bukan sistem utama.** Saat internet putus, stiker statis ditambah pencatatan tender QRIS Manual membuat antrean tetap jalan dan uang QRIS tetap terpisah dari tunai di rekap akhir hari, bukan catatan buku yang dicocokkan dari ingatan.
- **Cocokkan per metode pembayaran saat tutup.** Bandingkan total QRIS hari itu dari kasir dengan aplikasi merchant atau mutasi bank sebelum menghitung uang tunai. Selisih yang ditemukan malam itu juga masih bisa ditelusuri; selisih yang ditemukan akhir bulan tidak.

Karena QRIS dinamis termasuk di semua paket, warung bisa mulai dari paket Gratis dan mempertahankan kebiasaan pembayaran yang sama saat naik ke paket berbayar.

## Apa yang Terjadi Jika Internet Toko Tiba-Tiba Putus?

Salah satu pertanyaan kritis pedagang adalah: *bagaimana jika internet mati saat pelanggan mau bayar QRIS?*

Perlu dipahami bahwa transaksi QRIS pada dasarnya membutuhkan koneksi internet untuk memverifikasi transfer dana antarbank. Namun, arsitektur kasir yang tangguh membedakan antara pembayaran tunai dan pembayaran elektronik. 

Jika internet toko terputus sementara, kasir tetap dapat melayani penjualan tunai tanpa kendala. Untuk pembayaran QRIS yang tertunda, penjualan dicatat sebagai penyelesaian yang menunggu konfirmasi gateway, lalu diselesaikan begitu jaringan pulih dan konfirmasi itu tiba. Pelajari lebih lanjut tentang prinsip kerja sistem tanpa jaringan di panduan kami tentang [aplikasi kasir offline](/id/panduan/aplikasi-kasir-offline/).

Mengintegrasikan QRIS ke sistem kasir toko bukan hanya soal mengikuti tren modern, melainkan tentang membangun sistem pencatatan keuangan yang rapi, aman dari penipuan, dan nyaman bagi pelanggan setia Anda.

Kecepatan pembayaran hanyalah satu hambatan di konter yang ramai; hambatan
lainnya dibahas di [cara mengelola pesanan kafe saat jam sibuk](/id/panduan/cara-kasir-kafe-pesanan-jam-sibuk/).

> last audited 08-12-26 by docs-auditor

Saat tagihan sebagian tunai sebagian QRIS, catat tiap pembayaran terpisah — lihat [panduan split payment](/id/panduan/cara-bayar-split-payment-kasir/) kami.
