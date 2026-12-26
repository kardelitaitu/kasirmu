---
title: "Cara Hitung Omzet dan Laba Harian Usaha Kecil"
description: "Panduan cara hitung omzet harian, laba kotor, dan laba bersih usaha kecil. Perbedaan omzet vs profit, rumus HPP, beban operasional, dan margin kasir."
target: "cara hitung omzet harian"
commercialParent: "pricing"
pair: "calculate-daily-business-profit"
updated: "2026-12-08"
order: 11
---

<!-- Audit stamp: 2026-12-08 · docs-auditor · status: CORRECTED · PENDAMPING id — temuan yang sama dengan versi EN (audit 2026-12-08): tidak ada pengaman margin negatif di produk. Diskon hanya divalidasi rentang 0–100% (`crates/kasirmu-bridge/src/pos/cart.rs:61-66`) dan dijaga izin SALES_DISCOUNT, yang mengatur SIAPA yang boleh memberi diskon, bukan seberapa dalam terhadap harga modal; `crates/kasirmu-reporting/src/margin.rs:59-63` justru mendokumentasikan margin negatif sebagai hasil normal penjualan di bawah modal. Butir kini menyatakan yang benar-benar ada dan menegaskan bahwa baris di bawah modal DILAPORKAN, bukan ditolak. · Catatan konvensi: halaman Astro untuk pengguna; footer di bawah dihapus dari situs hasil build oleh `website/src/plugins/rehype-strip-audit-footer.mjs`. -->

Banyak pemilik warung, kios ritel, atau kedai makanan terjebak dalam ilusi visual yang berbahaya: laci kasir penuh dengan uang tunai ratusan ribu hingga jutaan rupiah setiap sore, pesanan selalu ramai, dan pelanggan terus berdatangan. Namun, saat jatuh tempo membayar sewa tempat, membeli stok barang dagangan ke distributor, atau membayar tagihan listrik bulanan, saldo tabungan justru kosong.

Kondisi ini dikenal di kalangan pengusaha sebagai fenomena "ramai pembeli tapi tekor". Akar permasalahannya hampir selalu sama: pedagang menyamakan antara **omzet** (total uang masuk) dengan **keuntungan bersih** (uang yang benar-benar menjadi hak milik pemilik usaha).

Memahami cara hitung omzet harian secara akurat dan membedakannya dari laba kotor serta laba bersih adalah keahlian finansial nomor satu yang menentukan kelangsungan bisnis kecil Anda. Panduan ini menguraikan rumus perhitungan matematis, simulasi studi kasus harian, dan cara memantau margin keuntungan tanpa pusing kalkulator manual.

## Perbedaan Mendasar: Omzet vs Laba Kotor vs Laba Bersih

Sebelum memegang kalkulator, Anda wajib memisahkan tiga tingkatan angka keuangan berikut:

### 1. Omzet (Gross Revenue / Pendapatan Kotor)
Omzet adalah seluruh jumlah uang yang diterima toko dari transaksi penjualan produk atau jasa dalam periode tertentu, sebelum dikurangi biaya apa pun. Jika hari ini Anda menjual 50 porsi makanan seharga Rp20.000, maka omzet harian Anda adalah Rp1.000.000. Angka ini belum mencerminkan keberhasilan finansial karena Anda belum memperhitungkan modal bahan baku.

### 2. Laba Kotor (Gross Profit)
Laba kotor adalah sisa uang penjualan setelah dikurangi dengan biaya langsung untuk memperoleh atau memproduksi barang tersebut. Biaya langsung ini disebut sebagai **Harga Pokok Penjualan (HPP)** atau *Cost of Goods Sold* (COGS).

$$\text{Laba Kotor} = \text{Omzet Harian} - \text{HPP (Harga Pokok Penjualan)}$$

### 3. Laba Bersih (Net Profit)
Laba bersih adalah uang riil yang tersisa setelah laba kotor dikurangi dengan seluruh biaya operasional toko (*operating expenses* / OPEX). Inilah keuntungan sejati yang dapat Anda kantongi sebagai gaji pemilik (*owner's draw*) atau diputar kembali sebagai modal ekspansi usaha.

$$\text{Laba Bersih} = \text{Laba Kotor} - \text{Biaya Operasional Harian}$$

## Rumus dan Langkah Menghitung HPP (Harga Pokok Penjualan)

Komponen paling krusial dalam menghitung keuntungan harian adalah menentukan HPP setiap barang secara presisi:

- **Bagi Toko Kelontong / Minimarket:** HPP adalah harga beli barang per satuan dari distributor atau agen grosir, ditambah ongkos kirim per unit. Jika Anda membeli 1 dus mie instan (isi 40 bungkus) seharga Rp110.000 dan dijual eceran Rp3.500 per bungkus, maka HPP per bungkus adalah Rp2.750. Laba kotor per bungkus adalah $\text{Rp3.500} - \text{Rp2.750} = \text{Rp750}$.
- **Bagi Kafe / Kuliner:** HPP dihitung dari resep bahan baku (*bill of materials*). Misalnya, satu cangkir kopi susu membutuhkan bubuk kopi (Rp3.000), susu UHT (Rp4.000), sirup gula aren (Rp1.000), serta gelas cup dan sedotan plastik (Rp1.500). Total HPP per cangkir adalah Rp9.500.

## Mengalokasikan Biaya Operasional Harian (Prorata OPEX)

Biaya operasional seperti gaji karyawan, tagihan listrik, internet, air, dan sewa tempat biasanya dibayar bulanan. Untuk mengetahui laba bersih harian yang akurat, Anda harus mengonversi biaya bulanan tersebut menjadi beban harian (*daily prorated expense*):

$$\text{Biaya Operasional Harian} = \frac{\text{Total Biaya Operasional Bulanan}}{\text{Jumlah Hari Buka Toko dalam Sebulan}}$$

Sebagai simulasi sederhana toko yang buka 30 hari dalam sebulan:
- Sewa kios: Rp1.500.000 / bulan
- Listrik & air: Rp600.000 / bulan
- Gaji 1 staf kasir: Rp2.100.000 / bulan
- Biaya kebersihan & lain-lain: Rp300.000 / bulan
- **Total Beban Bulanan:** Rp4.500.000
- **Beban Operasional Harian:** $\text{Rp4.500.000} \div 30 = \text{Rp150.000 per hari}$.

## Simulasi Studi Kasus: Menghitung Keuntungan Riil Harian

Mari kita terapkan seluruh rumus di atas pada sebuah kedai kopi kecil dalam satu hari penjualan:

1. **Omzet Penjualan:** Toko menjual 80 cangkir kopi dengan harga rata-rata Rp22.000.  
   $$\text{Omzet Harian} = 80 \times \text{Rp22.000} = \text{Rp1.760.000}$$
2. **Total HPP:** Rata-rata modal bahan baku per cangkir adalah Rp9.500.  
   $$\text{Total HPP} = 80 \times \text{Rp9.500} = \text{Rp760.000}$$
3. **Hitung Laba Kotor:**  
   $$\text{Laba Kotor} = \text{Rp1.760.000} - \text{Rp760.000} = \text{Rp1.000.000}$$  
   *Gross Margin:* $(\text{Rp1.000.000} \div \text{Rp1.760.000}) \times 100\% = 56,8\%$.
4. **Hitung Laba Bersih Harian:** Kurangi dengan beban operasional harian (Rp150.000).  
   $$\text{Laba Bersih} = \text{Rp1.000.000} - \text{Rp150.000} = \text{Rp850.000}$$

Dari perhitungan di atas, pemilik kedai tahu pasti bahwa dari omzet Rp1.760.000 hari itu, laba bersih yang sesungguhnya dihasilkan adalah Rp850.000, bukan Rp1.760.000. Menghubungkan perhitungan laba ini dengan pencocokan fisik uang laci sangat penting; Anda dapat membaca SOP tutup kasir di panduan kami tentang [cara membuat laporan penjualan toko](/id/panduan/cara-membuat-laporan-penjualan-toko/).

## Mengapa Perhitungan Manual Sering Menipu Pemilik Toko?

Menghitung HPP dan laba bersih dengan buku kas tulis tangan atau lembar Excel memiliki risiko besar:
1. **Lupa Mencatat Barang Rusak atau Kadaluwarsa:** Barang dagangan yang basi atau bocor sering kali dibuang begitu saja tanpa dicatat sebagai kerugian modal HPP.
2. **Margin Produk yang Beragam:** Toko ritel menjual ratusan item dengan margin berbeda-beda (ada barang ber-margin 5%, ada yang 40%). Menghitung rata-rata kasar sering kali menghasilkan angka laba fiktif. Untuk toko minimarket, pastikan Anda menerapkan strategi inventaris yang benar sesuai panduan [cara mengelola stok toko](/id/panduan/cara-mengelola-stok-toko/).
3. **Waktu Terbuang Percuma:** Menghabiskan waktu 1–2 jam setiap malam hanya untuk mengalikan harga beli dan harga jual satu per satu.

## Otomasi Laba dan Transparansi Biaya Bersama kasir.mu

Sistem kasir modern kasir.mu dirancang agar pengusaha kecil mendapatkan visibilitas laba secara otomatis:
- **Laporan Laba Kotor Otomatis:** Setiap kali transaksi selesai, sistem langsung menghitung laba kotor berdasarkan HPP yang tersimpan di master produk.
- **Kendali Diskon, Bukan Batas Harga Modal:** Diskon dibatasi 0–100% dan dijaga oleh izin diskon yang Anda tetapkan per peran staf, sehingga hanya orang yang Anda izinkan yang bisa memberi diskon. Kasir tidak menolak penjualan di bawah harga modal — sebaliknya setiap baris yang dijual di bawah modal ditandai margin negatif di laporan, sehingga kerugiannya terlihat, bukan tersembunyi.
- **Biaya Langganan Terjangkau dan Transparan:** Menjaga beban operasional toko Anda tetap rendah. Paket Gratis kami tidak memungut biaya bulanan, sedangkan paket Berbayar dirancang dengan biaya tetap yang sangat hemat tanpa potongan persentase tersembunyi. Anda dapat memeriksa rincian lengkapnya di halaman [biaya langganan kasir.mu](/id/pricing/).

Dengan memisahkan omzet dari laba bersih, disiplin mencatat HPP modal, dan memanfaatkan otomasi sistem kasir, Anda dapat mengelola arus kas toko secara sehat dan memastikan bisnis kecil Anda tumbuh di atas fondasi keuangan yang kokoh.

Untuk kafe, sisi HPP dimulai dari resep: panduan [cara hitung HPP menu kafe](/id/panduan/cara-hitung-hpp-menu-kafe/) mengerjakan contoh latte dari harga bahan sampai target persentase food cost.

Laba harian adalah kebiasaannya; laporan bulanan adalah putusannya. [Panduan laporan laba rugi sederhana](/id/panduan/cara-membuat-laporan-laba-rugi-sederhana/) menyusun pendapatan, HPP, dan beban operasional sebulan menjadi satu halaman.

Setelah margin harian terlihat, program loyalitas bisa dihitung dari angka itu, bukan ditebak: lihat [program poin member](/id/panduan/cara-membuat-program-poin-member/).

> last audited 08-12-26 by docs-auditor

Pajak yang dipungut bukan laba — atur tarif dengan rapi dulu lewat [panduan atur pajak kasir](/id/panduan/cara-atur-pajak-kasir/) kami.
