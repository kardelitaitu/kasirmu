---
title: Glosarium
description: "Definisi sederhana istilah POS yang dipakai kasir.mu: SKU, HPP, QRIS, kasbon, stok opname, KDS, shift, tender, dan lainnya."
category: reference
order: 5
updated: "2026-12-25"
---

Perangkat lunak kasir meminjam kata dari ritel, akuntansi, dan praktik
toko di Indonesia. Halaman ini mendefinisikan istilah yang dipakai
kasir.mu, dalam arti yang dipakai aplikasi, agar label di layar tidak
perlu ditebak.

## Produk dan stok

- **SKU** (stock keeping unit) — kode buatan Anda sendiri untuk satu
  item atau varian yang dijual, misalnya `KOPI-250`. Berbeda dengan
  barcode, kode ini Anda yang menentukan; kasir.mu memakainya di
  pencarian, laporan, dan ekspor. Bundel memiliki **SKU Bundel**
  tersendiri.
- **Barcode** — kode tercetak yang dibaca pemindai, biasanya EAN-13
  dari produsen. kasir.mu menyimpan barcode per produk dan per varian,
  lalu mencari itemnya saat dipindai.
- **Varian** — satu versi produk yang berbeda ukuran, rasa, atau
  sejenisnya, dengan harga, stok, SKU, dan barcode tersendiri.
- **Bundel** — beberapa item yang dijual bersama sebagai satu baris
  dengan satu harga, misalnya paket makanan. Stok tetap berkurang dari
  tiap item komponennya.
- **HPP** (harga pokok penjualan, COGS) — biaya barang yang Anda jual,
  baik dibeli maupun dibuat sendiri. Di kasir.mu, HPP satuan dicatat
  saat penjualan terjadi, jadi laporan margin tetap benar meski harga
  pemasok berubah.
- **Margin** — harga jual dikurangi HPP, sering ditampilkan sebagai
  persentase dari harga jual. Margin bukan laba: sewa, gaji, dan biaya
  operasional lain masih harus dibayar darinya.
- **Stok opname** — menghitung barang yang benar-benar ada di rak lalu
  mengoreksi stok tercatat agar sesuai. kasir.mu mencatat koreksinya
  sebagai pergerakan stok opname, jadi selisihnya tetap dapat diaudit.
  Lihat [Inventaris & Gudang](../inventory/).

## Pembayaran dan pelanggan

- **QRIS** — kode QR pembayaran standar Indonesia. Satu kode menerima
  pembayaran dari aplikasi bank atau dompet digital mana pun yang
  berpartisipasi.
- **QRIS statis** — satu kode tercetak untuk toko; pelanggan mengetik
  nominalnya. **QRIS dinamis** — kode baru tiap penjualan dengan
  nominal sudah terisi, jadi tidak ada yang bisa salah ketik. Lihat
  [Pembayaran & QRIS](../payments/).
- **Tender** — cara pembayaran diterima: tunai, QRIS, kartu, transfer,
  dan sebagainya. Laporan mengelompokkan uang menurut tender agar laci
  kas dapat dicocokkan dengan tiap jalur pembayaran.
- **Kasbon** (piutang) — penjualan yang barangnya dibawa pulang
  sekarang dan dibayar nanti. kasir.mu mencatat saldo per pelanggan,
  mencatat pelunasannya, dan dapat menghapus piutang yang tidak akan
  tertagih.
- **Tagihan terbuka** (open bill) — pesanan yang dibiarkan belum
  dibayar sementara pelanggan terus menambahnya, khas layanan meja.
  **Tahan pesanan** (hold order) memarkir pesanan agar kasir dapat
  melayani pelanggan berikutnya lebih dulu.

## Konter dan dapur

- **Shift** — satu rentang kerja kasir di satu register, dari membuka
  laci dengan modal awal yang dihitung sampai menutupnya. Satu shift
  terbuka per kasir membuat uang selalu dapat dipertanggungjawabkan.
  Lihat [Shift & Rekonsiliasi](../shifts/).
- **Tunai diharapkan** (expected cash) — isi laci yang seharusnya ada
  saat tutup: modal awal, ditambah penjualan tunai dan pelunasan
  kasbon yang diterima tunai, dikurangi pengembalian tunai dan
  pengeluaran kas.
- **Selisih** (variance) — tunai terhitung dikurangi tunai diharapkan.
  Positif berarti lebih, negatif berarti kurang; keduanya dicatat,
  bukan disembunyikan.
- **Pengeluaran kas** (payout) — uang tunai yang diambil dari laci
  selama shift untuk keperluan usaha, misalnya membayar pemasok atau
  setor ke brankas, dicatat dengan nominal dan alasan agar tunai
  diharapkan tetap jujur.
- **KDS** (Kitchen Display System) — layar dapur yang mengantrekan
  tiket pesanan sebagai menunggu, disiapkan, siap, dan disajikan,
  menggantikan tiket cetak. Di kasir.mu ini adalah ruang kerja
  **Layar Dapur**.
- **Ruang kerja** (workspace) — fungsi satu layar: POS Ritel, POS
  Restoran, Layar Dapur, Gudang, atau Admin. Satu instalasi dapat
  menjalankan beberapa. Lihat [Ruang Kerja](../workspaces/).
- **Terminal / register** — satu perangkat yang menjalankan kasir.mu
  di konter. Terminal diikat ke lokasi dan ruang kerja serta dapat
  memiliki pengaturan fiturnya sendiri. Lihat [Terminal](../terminals/).

## Sinkron dan lisensi

- **Offline-first** — penjualan, shift, stok, dan pengaturan ditulis
  ke basis data lokal lebih dulu lalu disinkronkan saat koneksi
  kembali, jadi gangguan jaringan tidak pernah menghentikan transaksi.
  Lihat [Mode Offline-First](../offline-mode/).
- **Antrean sinkron** (sync queue) — perubahan yang menunggu diunggah.
  Antrean yang macet berarti register memiliki pekerjaan yang belum
  dilihat cloud; penjualan tetap berjalan.
- **Masa tenggang** (grace period) — jendela setelah paket berbayar
  kedaluwarsa di mana aplikasi tetap bekerja selagi pembayaran
  diurus, sebelum fitur berbayar dimatikan. Lihat
  [Lisensi & Paket](../licensing/).
- **Kode pemulihan** (recovery code) — kode email 6 digit yang
  memulihkan pengelolaan lisensi setelah instal ulang atau register
  hilang.
