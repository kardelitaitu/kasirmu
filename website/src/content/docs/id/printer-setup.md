---
title: Pengaturan Printer
description: "Atur printer struk atau dapur kasir.mu: koneksi USB, Bluetooth, jaringan, atau serial, kertas 58 atau 80 mm, uji cetak, dan laci kas."
category: guides
order: 10
updated: "2026-12-25"
---

kasir.mu mencetak struk dan tiket dapur pada printer thermal. Setiap ruang
kerja memiliki pengaturan printernya sendiri, jadi kasir di konter dan layar
dapur dapat mencetak dengan caranya masing-masing. Halaman ini memandu Anda
menghubungkan printer, memilih kertas, dan membuktikannya bekerja dengan uji
cetak. Jika printer yang sebelumnya bekerja tiba-tiba berhenti, mulai dari
[Penyelesaian Masalah](../troubleshooting/) saja.

## Yang dapat dihubungkan

Printer struk dan printer dapur diatur terpisah. Ruang kerja restoran
mendapatkan keduanya: printer struk untuk pelanggan, dan printer dapur untuk
tiket pesanan (perutean dapur memerlukan paket dengan Kitchen Display
aktif). Pilihan **Koneksi** sama untuk keduanya:

- **Deteksi Otomatis** — biarkan kasir.mu menemukan printernya.
- **USB** — printer yang terhubung ke kasir.
- **Bluetooth SPP (Nirkabel)** — pasangkan printer terlebih dahulu, lalu
  pilih dari daftar perangkat terpasang atau masukkan **Alamat MAC
  Bluetooth**-nya.
- **Jaringan / Ethernet** — masukkan **IP / Host Printer**, misalnya
  `192.168.1.100:9100`. Port-nya 9100 kecuali Anda menulis port lain setelah
  titik dua.
- **Serial / COM** — masukkan **Port / Jalur Perangkat**, misalnya `COM3`
  di Windows atau `/dev/ttyUSB0` di Linux.
- **Nonaktif** — tidak ada pencetakan dari ruang kerja ini.

## Mengatur printer struk

1. Nyalakan printer, isi kertas, dan hubungkan (kabel, pemasangan, atau
   jaringan) sebelum membuka pengaturan — Deteksi Otomatis dan daftar
   Bluetooth terpasang hanya dapat menawarkan yang sudah terlihat oleh
   kasir.
2. Buka pengaturan ruang kerja dan cari kartu **Pengaturan Struk & Printer**
   ("Konfigurasi tata letak struk dan koneksi perangkat printer").
3. Di bagian printer, atur **Koneksi** dan isi kolom alamat yang muncul:
   alamat MAC untuk Bluetooth, IP/host untuk jaringan, port/jalur untuk
   serial.
4. Atur **Ukuran Kertas** sesuai rol di printer: **80 mm (Standar)** atau
   **58 mm (Ringkas)**. Tata letak mengikuti kertas — 80 mm mencetak
   sekitar 48 kolom, 58 mm sekitar 32 — jadi pengaturan yang salah tampak
   sebagai baris yang terpotong atau meluber, bukan sebagai error.
5. **Simpan.** Uji cetak selalu memakai pengaturan yang terakhir disimpan;
   jika Anda menguji dengan perubahan yang belum disimpan, kasir.mu
   memperingatkan bahwa tata letak draf bukan yang akan tercetak.
6. Tekan **Uji Cetak**. "Struk uji coba berhasil dikirim ke printer" berarti
   pekerjaan cetak sampai ke printer; periksa kertasnya — tepi bersih dan
   kolom terbaca — sebelum penjualan pertama Anda.

## Printer dapur (ruang kerja restoran)

Printer dapur memiliki **Koneksi Printer Dapur** dan kolom alamatnya sendiri,
terpisah dari printer struk, serta tombol **Cetak Uji Tiket Dapur** sendiri —
"Kirim tiket sampel ke printer dapur untuk memverifikasi pemotongan kertas
dan perutean jaringan". Gunakan aturan ukuran kertas yang sama seperti di
atas. Jika pesanan tersimpan tetapi tiket tidak tercetak, penjualannya sendiri
aman; lihat [Penyelesaian Masalah](../troubleshooting/).

## Laci kas

Laci kas yang terhubung ke port laci pada printer struk terbuka oleh pulsa
tendangan yang dikirim melalui printer tersebut — tidak ada koneksi terpisah
yang perlu diatur. **Uji Coba Laci Kas** mengirim pulsa tersebut. Jika laci
tetap tertutup, periksa dulu kabelnya ke printer, lalu pastikan printer struk
sendiri berhasil uji cetak.

## Jika tidak mencetak

- **Tidak ada sama sekali** — periksa daya dan kertas terlebih dahulu, lalu
  pastikan jenis koneksi dan alamat yang tersimpan masih cocok dengan printer
  di depan Anda. Printer jaringan yang IP-nya berubah adalah kasus klasik.
- **Pesan bahwa tidak ada yang tercetak** — alamat yang tersimpan tidak
  menjawab. Periksa kembali, simpan, lalu Uji Cetak lagi.
- **Bluetooth tidak bisa disimpan** — "Alamat MAC Bluetooth wajib diisi"
  berarti kolom alamat kosong; pilih perangkat terpasang atau ketik MAC-nya.
- **Baris terpotong atau meluber** — Ukuran Kertas tidak cocok dengan rol.
- **Uji cetak tampak benar, struk asli tidak** — Anda menguji pengaturan yang
  belum disimpan. Simpan, lalu uji lagi.

Masih macet setelah Uji Cetak dengan pengaturan tersimpan gagal padahal
printer menyala, terisi kertas, dan berada di alamat yang tersimpan?
[Hubungi dukungan](../../support/) dengan jenis koneksi dan ukuran kertas
yang Anda atur — pasangan informasi itu menjawab sebagian besar pertanyaan
pertama.
