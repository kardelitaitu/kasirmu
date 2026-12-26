---
title: "Role dan Izin Staf di Kasir, Tanpa Drama"
description: "Atur role staf kasir dengan benar: izin secukupnya, siapa boleh refund atau ubah harga, dan pemegang role yang mudah diaudit sekilas."
target: "cara atur role izin staf kasir akses"
commercialParent: "pricing"
pair: "staff-roles-permissions-pos"
updated: "2026-12-26"
order: 31
---

Sebagian besar kerugian toko kecil bukan pencurian; melainkan akses yang tidak pernah dibatasi. Semua orang memakai login pemilik, sehingga refund, perubahan harga, dan produk yang terhapus terlihat sama di riwayat — tidak ada yang melakukannya. Role dan izin memperbaikinya dengan memberi setiap orang akses persis sesuai pekerjaannya, atas namanya sendiri.

## Langkah 1: Mulai dari Pekerjaan, Bukan Orang

Daftar pekerjaannya dulu: kasir, kepala shift, manajer, pemilik. Kasir menjual, menerima pembayaran, dan mencetak struk. Kepala shift juga menangani refund dan penutupan shift. Manajer mengubah harga, produk, dan pengaturan pajak. Pemilik melihat laporan dan mengelola staf.

Menulis role berdasarkan pekerjaan berarti karyawan baru mewarisi set izin yang sudah teruji sejak hari pertama, bukan salinan dari orang yang melatihnya — termasuk akses ekstra yang tidak sengaja dimiliki orang itu.

## Langkah 2: Jaga Aksi yang Menyentuh Uang

Empat aksi layak mendapat izin eksplisit, tidak pernah jadi akses bawaan: refund dan void, override harga dan diskon, konfigurasi produk dan pajak, serta pengelolaan staf itu sendiri. Masing-masing mengeluarkan uang atau menulis ulang arti uang, jadi masing-masing harus bisa diberikan terpisah dan terlihat di definisi role.

Selebihnya bisa longgar. Mencari produk, mengecek stok, mencetak ulang struk — gesekan di sana hanya memperlambat antrean. Izin secukupnya adalah soal sisi tajamnya, bukan membuat pekerjaan harian menyebalkan.

## Langkah 3: Satu Orang, Satu Akun

Login bersama menghancurkan akuntabilitas meski role-nya sempurna. Setiap staf masuk sebagai dirinya sendiri, sehingga serah terima shift, refund, dan perubahan harga membawa nama. Saat seseorang keluar, menonaktifkan akunnya mengakhiri aksesnya di mana pun sekaligus — tidak ada kata sandi bersama yang harus diganti dan disebar ulang.

Simpan akun pemilik untuk tugas kepemilikan. Jika pemilik juga bekerja di kasir, akun kasir terpisah untuk pekerjaan kasir menjaga riwayat penjualan harian tetap bersih dan membuat pemakaian login pemilik yang jarang terlihat jelas saat peninjauan.

## Langkah 4: Tinjau Pemegang Role Secara Berkala

Izin bergeser: pemberian sementara untuk minggu stok opname menjadi permanen, kasir yang naik jabatan menyimpan role lama plus yang baru. Tinjau siapa memegang setiap role secara terjadwal — sebulan sekali cukup untuk kebanyakan toko — dan cabut yang tidak lagi cocok dengan pekerjaannya. Peninjauan ini cepat bila sistem bisa mendaftar pemegang role langsung, bukan membuka setiap profil.

Contoh: kafe dengan enam staf menjalankan tiga role. Kasir menjual dan menerima QRIS atau tunai. Kepala shift menambah refund dan penutupan. Pemilik sendiri yang mengubah harga menu dan pajak. Saat refund muncul di riwayat, namanya adalah kepala shift yang menyetujuinya — bahan obrolan, bukan investigasi.

## Kesalahan Umum

Memberi akses manajer untuk satu akhir pekan yang ramai lalu tidak pernah mencabutnya adalah pergeseran klasik. Kebalikannya juga sama: izin begitu ketat sehingga kasir meminjam login kepala shift untuk setiap refund, menciptakan kembali masalah akun bersama di dalam sistem role. Jika aksi harian yang sah membutuhkan login orang lain, definisi role-nya yang salah — perbaiki role-nya, bukan kebiasaannya.

## Di Mana kasir.mu Berperan

Staf, role, dan kunci izin kasir.mu dikelola sebagai catatan terlingkup, dengan pembuatan role dan daftar pemegang role bawaan, sehingga peninjauan akses hanya butuh beberapa menit. Saat ini aplikasi berjalan sebagai pilot belum ditandatangani di macOS (Apple Silicon); Windows dan Android segera hadir. Pasangkan dengan [panduan serah terima shift](/id/panduan/cara-serah-terima-shift-kasir/) dan [panduan multi-cabang](/id/panduan/cara-kelola-kasir-multi-cabang/); lihat [harga](/id/pricing/) untuk detail paket. Tinjauan singkat setiap bulan jauh lebih murah daripada satu refund yang tidak bisa dijelaskan.
