---
title: "Cara Bayar Split Payment di Kasir: Tunai, QRIS, dan Kartu"
description: "Terima split payment satu transaksi — tunai, QRIS, kartu — tiap pembayaran tercatat terpisah agar laci dan laporan cocok."
target: "cara split payment kasir tunai qris kartu satu tagihan"
commercialParent: "pricing"
pair: "split-payments-small-shop"
updated: "2026-12-26"
order: 28
---

Pelanggan membawa uang tunai Rp60.000 untuk tagihan Rp185.000 dan ingin sisanya lewat QRIS. Meja lain berisi empat orang ingin patungan rata, dua kartu dan dua tunai. Split payment adalah pembeda antara checkout yang mulus dan negosiasi canggung di kasir — asal catatannya tetap rapi. Satu transaksi yang dibayar tiga cara harus tetap cocok sebagai satu transaksi, dengan tiap pembayaran terlihat sendiri-sendiri.

## Langkah 1: Satu Transaksi, Beberapa Pembayaran

Model yang bersih itu sederhana: transaksi punya satu total, dan pembayaran adalah catatan terpisah terhadap total itu. Tiap pembayaran membawa metode dan nominalnya sendiri, jadi tunai Rp60.000 plus QRIS Rp125.000 duduk di transaksi Rp185.000 yang sama, bukan menjadi dua transaksi palsu. Laporan lalu menjawab dua pertanyaan dengan benar — omzet menghitung transaksi sekali, sedangkan ekspektasi laci kas hanya menghitung pembayaran tunai.

Pemisahan itulah yang membuat rekonsiliasi akhir hari bekerja. Laci harus berisi pembayaran tunai, settlement QRIS harus cocok dengan pembayaran QRIS, dan kedua angka tidak saling mengotori. Toko yang mencatat split sebagai satu pembayaran "campuran" kehilangan pemeriksaan itu sepenuhnya.

## Langkah 2: Catat Status Pembayaran dengan Jujur

Tidak semua pembayaran final begitu dicatat. Uang tunai di laci langsung lunas. Pembayaran elektronik hanya sekuat konfirmasinya: QRIS atau kartu dengan referensi gateway terkonfirmasi, sedangkan yang dicatat tanpa bukti pendukung harus tetap terlihat belum terkonfirmasi sampai settlement membuktikannya. Pembayaran tunda — open bill, bayar nanti, kredit — statusnya menunggu, bukan uang di tangan.

Menjaga status-status itu tetap berbeda melindungi pembukuan. Split dengan separuh tunai lunas dan separuh QRIS belum terkonfirmasi adalah keadaan normal dan jujur; berpura-pura keduanya sama final adalah cara selisih kecil menjadi misteri akhir bulan. Kunci idempotensi pada pembayaran gateway juga penting: jika kasir mengulang pembayaran yang timeout, pengulangan itu tidak boleh menagih pelanggan dua kali.

## Langkah 3: Contoh — Meja Empat Orang

Empat teman, tagihan Rp320.000, patungan rata Rp80.000 per orang: dua tunai, dua QRIS. Transaksi mencatat empat pembayaran Rp80.000 — dua tunai lunas, dua elektronik. Ekspektasi laci naik Rp160.000, ekspektasi settlement QRIS Rp160.000, dan total transaksi tetap Rp320.000 dihitung sekali di omzet.

Jika satu pembayaran QRIS gagal di tengah split, hanya pembayaran itu yang dibatalkan atau diulang; tiga lainnya tetap berdiri. Itulah keunggulan operasional dibanding memecah pesanan menjadi empat transaksi, yang akan merusak total meja, alur dapur, dan promo apa pun yang berlaku untuk seluruh tagihan.

## Langkah 4: Tetapkan Aturan Sebelum Jam Sibuk

Putuskan aturan rumah di muka: nominal split minimum, apakah split boleh pada tagihan berdiskon, dan siapa yang boleh membatalkan pembayaran. Latih kasir menyebutkan sisa tagihan dengan keras setelah tiap pembayaran — "Rp80.000 diterima, sisa Rp240.000" — karena kebanyakan kesalahan split adalah aritmetika di bawah tekanan antrean, bukan kegagalan sistem.

Refund mengikuti pembayaran, bukan transaksi: transaksi split yang dikembalikan ke metode asal menjaga laci dan settlement tetap jujur, sedangkan mengembalikan semuanya tunai diam-diam mengubah omzet elektronik menjadi uang laci.

## Di Mana kasir.mu Cocok

kasir.mu mencatat tiap pembayaran sebagai catatan sendiri terhadap transaksi, lengkap dengan metode, nominal, referensi gateway, dan status — tunai lunas, tunda menunggu, elektronik terkonfirmasi hanya dengan bukti pendukung. Saat ini aplikasi berjalan sebagai pilot belum ditandatangani di macOS (Apple Silicon); Windows dan Android segera hadir. Padukan dengan [panduan QRIS](/id/panduan/cara-pakai-qris-di-kasir/) dan [panduan kelola meja](/id/panduan/cara-kelola-meja-open-bill-kafe/) kami; lihat [harga](/id/pricing/) untuk detail paket.
