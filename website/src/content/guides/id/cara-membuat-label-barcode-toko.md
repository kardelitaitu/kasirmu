---
title: "Label Barcode untuk Toko Kecil: Kode, Cetak, dan Pindai"
description: "Siapkan label barcode di toko kecil: beri kode produk, labeli barang tanpa barcode, pilih pemindai, dan pindai barang langsung masuk ke penjualan."
target: "label barcode toko"
commercialParent: "pricing"
pair: "barcode-labels-small-shop"
updated: "2026-12-25"
order: 16
---

Barcode mengubah proses kasir dari mengetik dan menebak menjadi satu bunyi bip. Bagi toko kecil, pekerjaan terbesarnya justru sebelum pemindaian pertama: setiap produk butuh kode, barang tanpa barcode tercetak butuh label, dan kasir harus mengenali kode itu saat masuk. Panduan ini membahas penyiapannya secara jujur — termasuk di mana printer label berperan dan di mana tidak.

## Mulai dari Kode yang Sudah Ada

Sebagian besar barang kemasan sudah membawa barcode pabrik, umumnya EAN-13 (kode 13 digit pada produk ritel Indonesia). Pakai apa adanya: masukkan atau pindai sekali ke kolom barcode produk, dan kode yang sama berlaku selamanya. Di kasir.mu, produk dan setiap variannya bisa memiliki barcode sendiri, dan pencarian di kasir menerima nama, SKU, atau barcode — jadi kode yang dipindai menemukan varian yang tepat, bukan sekadar keluarga produknya.

Dua aturan menjaga katalog tetap rapi:

1. **Satu kode, satu barang.** Jangan pernah memakai ulang kode untuk produk lain, bahkan setelah produk pertama tidak dijual lagi. Label lama di rak akan menemukan barang yang salah.
2. **Varian punya kode sendiri.** Kemasan 250 g dan 500 g, atau warna merah dan biru, adalah stok yang berbeda. Jika pabrik mencetak kode berbeda, simpan masing-masing pada variannya; jika tidak, beri kode internal (di bawah).

## Barang Tanpa Barcode: Kode Internal dan Label

Makanan segar, barang kemasan ulang, roti, dan produk buatan toko tidak punya kode pabrik. Beri kode internal sebagai gantinya — nomor pendek yang toko Anda kendalikan. Skema sederhana sudah cukup: awali kode internal dengan awalan yang tidak akan pernah muncul pada barang pemasok, lalu nomor urut (misalnya `900001`, `900002`). Simpan daftarnya; data produk di kasir adalah daftar itu, karena kodenya tersimpan pada produk.

Mencetak label fisiknya adalah pekerjaan terpisah. Printer label khusus dengan perangkat lunak labelnya mencetak lembaran atau gulungan stiker berisi kode, nama produk, dan harga; Anda tempelkan satu pada tiap barang atau tepi rak. Pahami pembagian tugasnya: kasir.mu menyimpan dan memindai kode, sedangkan desain dan cetak label dilakukan di perangkat lunak printer label. Label tepi rak (satu per produk, dipindai atau diketik di kasir) lebih murah daripada stiker per barang dan cocok untuk barang yang tempatnya tetap.

Tips label yang praktis:

- Cetak nomor yang terbaca manusia di bawah garis barcode, agar label rusak tetap bisa diketik manual.
- Uji pindai satu label dari tiap cetakan sebelum menempel lima puluh.
- Label matte lebih andal dipindai daripada yang mengkilap di bawah lampu toko yang terang.
- Untuk barang timbangan, labeli raknya, bukan tiap potongnya, dan masukkan berat di kasir.

## Memilih dan Menghubungkan Pemindai

Pemindai genggam USB adalah pilihan standar toko kecil: ia berperilaku seperti papan ketik, mengetikkan kode diikuti Enter, sehingga langsung bekerja dengan kolom barcode di kasir tanpa pengaturan khusus. Pemindai Bluetooth cocok untuk meja kasir yang kabelnya akan melintasi area kerja; pasangkan dulu pemindai dengan komputer, setelah itu cara mengetiknya sama. Ujiannya sederhana: fokuskan pencarian barcode di kasir, pindai satu produk, dan barang itu harus muncul di penjualan. Jika tidak terjadi apa-apa, biasanya pemindai berada di mode yang salah — kebanyakan disertai lembar konfigurasi untuk berpindah antara mode papan ketik dan serial; mode papan ketik adalah yang Anda butuhkan.

## Memindai di Kasir, dan Saat Gagal

Dengan kode tersimpan, proses kasir menjadi pindai, bip, barang berikutnya. Stok berkurang bersama penjualan, jadi disiplin barcode juga disiplin inventaris: barang yang terjual tanpa dipindai (diketik sebagai harga umum) membuat jumlah stoknya salah.

Saat pemindaian tidak menemukan apa-apa, kasir memberi tahu bahwa tidak ada produk yang cocok dengan barcode itu. Itu celah katalog, bukan kerusakan pemindai: tambahkan kode ke produknya (atau buat produknya), lalu pindai lagi. Hindari jalan pintas menjualnya sebagai barang lain-lain — catatan stok dan margin produk itu diam-diam berhenti akurat.

Untuk gambaran stok yang lebih luas yang diisi oleh pemindaian, lihat [harga kasir.mu](/id/pricing/) untuk paketnya, panduan [mengelola stok toko](/id/panduan/cara-mengelola-stok-toko/), dan untuk perangkat di sekitar pemindai, [perangkat kasir toko](/id/panduan/perangkat-kasir-toko/).

Perangkat meja kasir lain yang urutan pemasangannya penting adalah printer: [cara setting printer thermal kasir](/id/panduan/cara-setting-printer-thermal-kasir/) membahas 58mm vs 80mm serta USB, LAN, dan Bluetooth.

Untuk ukuran, warna, dan rasa di bawah satu produk induk, lihat [panduan varian produk](/id/panduan/cara-atur-varian-produk-ukuran-warna/).
