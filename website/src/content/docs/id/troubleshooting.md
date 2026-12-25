---
title: Pemecahan Masalah
description: "Atasi masalah umum kasir.mu sendiri: antrean sinkron macet, printer tidak mencetak, aktivasi lisensi ditolak, kode masuk tidak tiba, pembayaran tertunda."
category: guides
order: 9
updated: "2026-12-25"
---

Sebagian besar masalah kasir.mu masuk ke lima kelompok. Masing-masing di
bawah ini mengikuti pola yang sama: gejala yang Anda lihat, penyebab yang
paling mungkin, langkah perbaikan, dan kapan sebaiknya
[menghubungi dukungan](../../support/). Penjualan Anda tetap berjalan
secara lokal melewati hampir semua masalah ini — kasir.mu dirancang
offline-first, jadi masalah jaringan atau cloud seharusnya tidak pernah
menghentikan kasir.

## Antrean sinkron macet atau terus bertambah

**Gejala.** Layar Antrian Offline menunjukkan item tertunda yang tidak
berkurang, atau hasil "Sinkronisasi gagal" setelah **Sinkron Semua**.

**Penyebab yang mungkin.** Kasir tidak terhubung ke internet; paket Gratis
(layar menampilkan "Sinkronisasi cloud memerlukan paket berbayar" —
penjualan lokal tetap berjalan, hanya tidak tersinkron); atau item tertentu
yang terus ditolak server hingga akhirnya masuk karantina setelah gagal
berulang kali.

**Perbaikan.**

1. Pastikan kasir bisa mengakses internet, lalu buka layar Antrian Offline
   (peran manajer) dan baca **Sinkronisasi terakhir** serta **Tertunda
   terlama** — dari situ terlihat apakah sinkronisasi pernah berhasil di
   kasir ini dan seberapa lama antreannya menumpuk.
2. Ketuk **Sinkron Semua**. Antrean dikirim menurut prioritas (penjualan
   dan pembatalan dulu, lalu stok, lalu pengaturan), jadi tumpukan besar
   bisa memakan waktu; baris hasil menunjukkan berapa item tersinkron dan
   berapa yang gagal.
3. Jika item berada di **Item Jarak Jauh Terkarantina**, perbaiki dulu
   penyebabnya, lalu **Antre Ulang** item tersebut. Item keluar yang macet
   bisa dihapus dari layar yang sama, tetapi jadikan itu pilihan terakhir —
   penjualan yang dihapus tidak akan pernah sampai ke cloud.
4. Pada paket Gratis, solusinya adalah meningkatkan paket; tidak ada yang
   rusak untuk diperbaiki.

**Hubungi dukungan** jika item terus gagal pada paket berbayar dengan
koneksi yang berfungsi, dan sertakan teks **Kesalahan Terakhir** dari layar
antrean. Lihat [Mode Offline-First](../offline-mode/) dan
[Sinkron Cloud](../cloud-sync/) untuk cara kerja antrean yang
seharusnya.

## Printer tidak mencetak

**Gejala.** Struk atau tagihan tidak keluar, dan aplikasi menampilkan pesan
bahwa tidak ada yang tercetak dan meminta Anda memeriksa printer sudah
diatur dan bisa dijangkau. Untuk tiket dapur atau bar pesannya berbeda:
pesanan terkirim, tetapi tiketnya tidak tercetak.

**Penyebab yang mungkin.** Printer mati, kehabisan kertas, atau tidak bisa
dijangkau di alamat yang tersimpan di pengaturan; atau rincian koneksi yang
tersimpan (alamat IP, alamat Bluetooth, ukuran kertas) tidak lagi cocok
dengan printer di depan Anda.

**Perbaikan.**

1. Periksa daya dan kertas terlebih dahulu — penyebab sepele adalah yang
   paling sering.
2. Di pengaturan workspace, buka bagian **Printer** dan pastikan jenis
   koneksi serta alamatnya cocok dengan printer. Printer dapur memiliki
   bagiannya sendiri pada workspace restoran.
3. Gunakan **Uji Cetak** pada kartu pengaturan Store POS. Uji cetak
   memakai pengaturan terakhir yang disimpan, jadi simpan dulu setiap
   perubahan sebelum menguji.
4. Jika pesanan berhasil tetapi hanya tiket dapur/bar yang gagal, penjualan
   itu sendiri aman — cetak ulang setelah printer bisa dijangkau lagi.

**Hubungi dukungan** jika Uji Cetak gagal padahal printer menyala, berisi
kertas, dan berada di alamat yang tersimpan. Beri tahu kami jenis koneksi
dan ukuran kertas yang Anda atur. Mengatur printer dari awal dibahas di
[Pengaturan Printer](../printer-setup/).

## Aktivasi lisensi ditolak

**Gejala.** Aktivasi atau pemulihan menolak kunci atau kode Anda. Pemulihan
bisa menjawab kode pemulihan tidak valid atau kedaluwarsa, dan percobaan
berulang bisa terkena penolakan karena terlalu banyak percobaan untuk
kunci tersebut.

**Penyebab yang mungkin.** Kunci salah ketik (kunci terdiri dari empat
kelompok — pastikan Anda menyalin kunci secara utuh, bukan separuhnya);
kode pemulihan 6 digit yang sudah kedaluwarsa; atau batas rotasi kunci
manajemen: rotasi terjadi paling banyak sekali per 24 jam, jadi pemulihan
kedua pada hari yang sama memang ditolak sesuai rancangan.

**Perbaikan.**

1. Masukkan kembali kunci persis seperti yang tampil di halaman akun Anda,
   keempat kelompoknya.
2. Untuk pemulihan, minta kode 6 digit baru dan segera masukkan; kode
   memiliki masa berlaku, dan kode lama akan terus gagal.
3. Jika Anda baru saja memulihkan, tunggu — batas rotasi 24 jam adalah
   pengaman, bukan kerusakan. Sementara itu aplikasi tetap berjalan offline
   melewati tanggal kedaluwarsa ditambah masa tenggang.
4. Pindah kasir atau instal ulang? Email dan kunci yang sama akan
   mengaktifkan kembali dan mengembalikan langganan Anda yang sudah ada;
   lihat [Aktivasi Lisensi](../activation/).

**Hubungi dukungan** jika kunci yang benar dengan kode baru tetap ditolak,
atau jika Anda menerima pemberitahuan rotasi atau kode pemulihan yang tidak
Anda minta — itu bisa berarti orang lain memegang kunci Anda. Masuk,
cabut perangkat yang tidak dikenal di halaman akun, lalu hubungi kami.

## Kode masuk tidak tiba

**Gejala.** Anda meminta kode sekali pakai di situs web tetapi tidak ada
yang tiba, atau kode yang Anda masukkan ditolak karena tidak valid atau
kedaluwarsa.

**Penyebab yang mungkin.** Email masuk ke folder spam; alamat salah ketik;
atau Anda meminta beberapa kode dan memasukkan yang lama — hanya kode
terbaru yang berlaku. Permintaan berulang juga dibatasi demi keamanan.

**Perbaikan.**

1. Periksa kotak masuk dan folder spam untuk alamat yang Anda ketik —
   halaman masuk menampilkan alamat tujuan pengiriman kode.
2. Tunggu masa jeda kirim ulang, lalu gunakan **Kirim ulang kode** sekali
   dan masukkan kode terbaru itu.
3. Jika permintaan mulai ditolak, berhenti dan tunggu beberapa menit;
   batas itu melindungi akun Anda, dan permintaan tambahan memperpanjang
   penantian.
4. Masuk dengan kata sandi tetap tersedia jika Anda sudah mengaturnya.

**Hubungi dukungan** jika tidak ada kode yang tiba setelah kirim ulang ke
alamat yang benar dan folder spam sudah diperiksa.

## Pembayaran tertunda

**Gejala.** Setelah checkout akun Anda menampilkan "Pembayaran tertunda",
atau checkout menyatakan pembayaran Anda tertunda dan meminta Anda
menyelesaikannya mengikuti instruksi yang ditampilkan.

**Penyebab yang mungkin.** Metode pembayaran belum selesai diproses —
pembayaran transfer bank dan e-wallet bisa tertunda sampai Anda
menyelesaikan instruksinya (misalnya membayar virtual account) atau
penyedia mengonfirmasi. Ini adalah status, bukan kegagalan.

**Perbaikan.**

1. Selesaikan pembayaran mengikuti instruksi dari checkout jika belum.
2. Muat ulang halaman akun Anda nanti untuk memeriksa apakah sudah selesai;
   petunjuk tertunda menyatakan hal yang sama. Jangan membayar dua kali
   untuk paket yang sama selagi pembayaran tertunda.
3. Jika Anda mengabaikan instruksinya, biarkan pembayaran tertunda itu
   kedaluwarsa sebelum memulai checkout baru.

**Hubungi dukungan** jika uang sudah keluar dari akun Anda tetapi paket
masih tertunda setelah dimuat ulang, dan sertakan waktu serta metode
pembayaran — jangan pernah menyertakan nomor kartu atau kredensial bank,
yang tidak kami kumpulkan.
