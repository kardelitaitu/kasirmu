---
title: "Mengelola Kasir Multi-Cabang Tanpa Kehilangan Kendali"
description: "Kelola dua cabang atau lebih tanpa kehilangan kendali: stok per lokasi, transfer antar cabang, katalog bersama, batas paket, dan kompromi nyatanya."
target: "kasir multi cabang"
commercialParent: "pricing"
pair: "multi-branch-pos-operations"
updated: "2026-12-25"
order: 20
---

Membuka cabang kedua menggandakan lebih dari sekadar sewa. Cara stok, kas, dan harga bisa diam-diam tidak sepakat satu sama lain ikut berlipat — kecuali setiap cabang menjadi lokasi yang berdiri sendiri di sistem Anda, bukan salinan toko pertama dengan spreadsheet-nya sendiri. Disiplin yang bekerja sederhana bunyinya: satu katalog, stok dihitung per lokasi, setiap perpindahan antar cabang tercatat, dan tata letak yang bisa disalin, bukan dibangun ulang.

## Langkah 1: Jadikan Setiap Cabang Satu Lokasi

Beri setiap cabang catatan lokasinya sendiri, dengan kasir, workspace, dan stoknya sendiri. Penjualan di cabang A mengurangi rak cabang A, retur mengembalikan stok ke lokasi asal penjualan, dan hitungan shift milik laci tempat shift itu terjadi. Kalau lokasi tercampur, semua angka sesudahnya — margin, susut, titik pesan ulang — ikut kabur.

Periksa paket Anda sebelum menandatangani sewa. Di kasir.mu kuota lokasi adalah bagian dari tingkatan paket: Gratis dan Plus mencakup satu lokasi, Pro dua lokasi, Premium lima lokasi, dan Enterprise tanpa batas, dengan jumlah kasir per lokasi dibatasi dengan pola yang sama (1, 2, 5, lalu tanpa batas). Gudang atau ruang stok adalah fitur Premium — di bawah Premium jatahnya nol, bukan satu. [Halaman harga](/id/pricing/) memuat batas terkininya; editor topologi menandai apa pun yang melebihi batas sebelum Anda menerapkannya, jadi Anda tahu di meja kerja, bukan di depan pelanggan.

## Langkah 2: Salin Tata Letaknya, Lalu Bandingkan

Cabang kedua sebaiknya mulai sebagai salinan cabang pertama, bukan penemuan baru. Simpan tata letak yang sudah jalan sebagai templat, atau ekspor topologi satu cabang dan impor di lokasi baru: kasir, layar dapur, printer, dan sambungan di antaranya tiba bersamaan. Lalu gunakan tampilan perbandingan untuk melihat persis di mana cabang berbeda — printer yang kurang di sini, kasir tambahan di sana — bukan menemukannya saat jam makan siang.

Perubahan tata letak pantas mendapat jejak audit yang sama seperti uang. Setiap topologi yang diterapkan tercatat siapa yang menerapkan dan kapan; Anda bisa mempratinjau tata letak lama di atas yang sekarang, memulihkannya sebagai draf yang belum tersimpan, dan menyematkan deploy yang sudah terbukti baik agar tidak terhapus pembersihan. Menerapkan tata letak hasil pemulihan tercatat sebagai deploy baru, bukan menulis ulang riwayat, jadi pertanyaan "apa yang berubah hari Selasa" tetap bisa dijawab. Hanya manajer dan pemilik yang bisa menerapkan; yang lain melihat kanvas hanya-lihat.

## Langkah 3: Pindahkan Stok dengan Transfer, Bukan Menghilang

Kebocoran klasik usaha multi-cabang adalah perpindahan stok informal: satu kardus dibawa dari cabang A ke cabang B, tidak tercatat di mana pun, sehingga A terlihat kurang dan B terlihat lebih saat opname. Catat sebagai transfer — baris-baris dengan jumlah, dikirim dari satu lokasi, diterima di lokasi lain. Selama barang di jalan, statusnya dalam perjalanan, belum milik rak mana pun, dan memang itulah kenyataannya.

Penerimaan adalah tempat kejujuran diuji. Hitung yang benar-benar tiba dan catat jumlah diterima per baris, bukan jumlah terkirim: transfer 24 yang tiba 22 harus masuk sebagai 22, dengan selisihnya terlihat sebagai ketidaksesuaian yang perlu dikejar, bukan terserap diam-diam ke dalam stok. Lindungi seluruh alur ini dengan izinnya sendiri — memindahkan stok antar cabang adalah keputusan persediaan, bukan kemudahan kasir — dan batalkan transfer yang tidak akan pernah dikirim, jangan biarkan menggantung dalam perjalanan selamanya.

## Langkah 4: Tetap Jualan Saat Satu Cabang Offline

Cabang gagal sendiri-sendiri: internet satu lokasi putus sementara lokasi lain berdagang normal. Setiap lokasi harus tetap bisa jualan offline dan tersinkron saat koneksi kembali, dengan perangkat menarik topologi terbaru saat tersambung lagi sehingga kasir baru muncul di semua layar tanpa pengaturan manual. Yang tidak bisa dilakukan mode offline adalah membuat stok dua cabang konsisten seketika — transfer yang dikirim saat gangguan hanya seaktual sinkronisasi terakhir, jadi latih staf untuk memeriksa dulu sebelum menjanjikan ke pelanggan bahwa cabang sebelah punya barangnya.

## Batas yang Jujur

Perangkat lunak multi-cabang menghilangkan gesekan pembukuan; ia tidak menghilangkan pengelolaan. Seseorang tetap bertanggung jawab atas selisih transfer, jadwal opname per cabang, dan keputusan apakah harga tetap sama di semua lokasi. Laporan gabungan hanya sebaik disiplin yang mengisinya: kalau satu cabang mencatat transfer dan cabang lain membawa kardus secara informal, angka gabungannya akan menyesatkan Anda dengan penuh percaya diri.

Di kasir.mu, lokasi, kasir, dan gudang dimodelkan dalam editor topologi visual dengan templat per cabang, perbandingan, dan riwayat deploy; stok dilacak per lokasi, transfer berjalan kirim/terima dengan pelacakan dalam perjalanan dan jumlah diterima per baris di balik izin `inventory:transfer`, dan batas paket ditegakkan sebelum tata letak diterapkan. Lihat [fitur](/id/features/) untuk alat lokasinya dan [harga](/id/pricing/) untuk batas tiap tingkatan. Mulai cabang kedua sebagai salinan, catat setiap kardus yang berpindah, dan toko kedua tetap menjadi cabang — bukan usaha kedua yang kebetulan Anda miliki.

Memindahkan stok antar cabang? Lihat [panduan transfer stok](/id/panduan/cara-transfer-stok-antar-toko/) kami.
