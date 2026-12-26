<!-- Audited — full stamp history: docs/records/audits/legal-id-templates-terms-of-service-audit-stamps.md -->

# Template — Syarat & Ketentuan Layanan Kasir.mu (Merchant Terms of Service)

> **Catatan Penggunaan:** Template ini digunakan sebagai perjanjian standar (*standard merchant agreement*) antara PT [Nama PT Anda] dengan para pemilik toko/merchant yang menggunakan software kasir.mu.
> Dokumen ini wajib dimuat pada halaman pendaftaran situs web `kasir.mu/terms` dan disetujui melalui tombol *"Saya Menyetujui Syarat & Ketentuan"* saat pendaftaran akun toko.

---

## SYARAT DAN KETENTUAN LAYANAN KASIR.MU
**Terakhir Diperbarui: [Tanggal Bulan Tahun]**

Selamat datang di **Kasir.mu**. Layanan ini dioperasikan oleh **PT [Nama PT Anda]** (selanjutnya disebut **"Kasir.mu"**, **"Kami"**, atau **"Perusahaan"**).

Dengan mendaftar, mengakses, mengunduh, atau menggunakan aplikasi kasir (desktop, web, maupun mobile) serta layanan komputasi awan Kasir.mu, Anda (selanjutnya disebut **"Pengguna"** atau **"Merchant"**) menyatakan telah membaca, memahami, dan menyetujui untuk terikat secara hukum oleh Syarat dan Ketentuan ini.

---

### 1. DEFINISI
1. **"Platform Kasir.mu"** adalah ekosistem perangkat lunak kasir (*Point of Sale*) terintegrasi yang mencakup aplikasi lokal (berbasis desktop/tablet/mobile) dan layanan cloud sinkronisasi data transaksi, manajemen inventori, dan laporan keuangan toko.
2. **"Merchant"** adalah badan usaha, perorangan, pemilik toko ritel, kafe, restoran, atau pelaku UMKM yang membuka akun di Platform Kasir.mu untuk menunjang aktivitas kasir tokonya.
3. **"Data Merchant"** adalah seluruh data transaksi penjualan, katalog produk, daftar harga, riwayat stok, dan laporan keuangan yang dimasukkan oleh Merchant ke dalam sistem.

---

### 2. KETENTUAN AKUN & KEAMANAN
1. Merchant wajib memberikan data yang akurat, sah, dan terkini saat pendaftaran akun.
2. Merchant bertanggung jawab penuh atas kerahasiaan kata sandi (*password*) akun serta hak akses staf kasir (*cashier pin/role permissions*).
3. Segala aktivitas transaksi yang dilakukan melalui akun Merchant dianggap sebagai tindakan yang sah dari Merchant yang bersangkutan.

---

### 3. LISENSI PENGGUNAAN PERANGKAT LUNAK (SaaS)
1. Kasir.mu memberikan kepada Merchant lisensi yang bersifat non-eksklusif, tidak dapat dialihkan, dan dapat dibatalkan, semata-mata untuk mengoperasikan sistem kasir internal toko Merchant selama periode langganan aktif.
2. Merchant **DILARANG**:
   * Melakukan rekayasa balik (*reverse engineering*), dekompilasi, atau membongkar kode biner aplikasi kasir.mu;
   * Menyewakan kembali, menjual kembali lisensi akun, atau mendistribusikan ulang perangkat lunak kasir.mu kepada pihak ketiga tanpa persetujuan tertulis;
   * Menggunakan platform untuk aktivitas transaksi barang/jasa ilegal yang dilarang oleh hukum Negara Republik Indonesia.

---

### 4. BIAYA LANGGANAN & PEMBAYARAN
1. Layanan komputasi awan Kasir.mu disediakan dengan skema berlangganan (bulanan atau tahunan) sesuai paket harga yang dipilih Merchant.
2. Pembayaran biaya langganan dilakukan di muka (*prepaid*) melalui kanal pembayaran resmi yang disediakan di platform.
3. **Pengembalian dana (*refund*).** (a) Merchant dapat meminta pengembalian dana penuh atas **pembayaran pertama** untuk suatu paket langganan dalam waktu **14 (empat belas) hari kalender sejak tanggal pembayaran pertama tersebut**, tanpa perlu memberikan alasan. (b) Di luar ketentuan (a), seluruh pembayaran biaya langganan — termasuk pembayaran perpanjangan (*renewal*), pembayaran periode berikutnya, dan pembayaran atas paket yang sama setelah jendela 14 hari berakhir — bersifat final dan **tidak dapat dikembalikan (*non-refundable*)**, kecuali pengembalian diwajibkan oleh peraturan perundang-undangan yang berlaku atau oleh ketentuan penyedia pembayaran yang memproses pembayaran tersebut (termasuk pembatalan atas transaksi ganda atau kesalahan penagihan yang terbukti). (c) Pengembalian dana yang disetujui diproses melalui mekanisme pengembalian dana penyedia pembayaran asal ke metode pembayaran asal, tunduk pada proses, jangka waktu, dan ketentuan penyedia tersebut; Kasir.mu tidak menjamin tanggal dana diterima kembali oleh Merchant. (d) Pembatalan langganan menghentikan perpanjangan berikutnya dan tidak dengan sendirinya menimbulkan hak atas pengembalian dana untuk periode yang telah dibayar, kecuali sebagaimana diatur dalam ayat ini.

   *[RESERVED — COUNSEL/OPERATIONS, do not publish until decided: (i) whether a refund under (a) terminates access immediately or at period end, and license-key revocation on refund; (ii) whether upgrade/downgrade payments and a first payment after a prior refunded subscription count as a new "pembayaran pertama"; (iii) tax-invoice (faktur) correction handling on refunded IDR payments; (iv) whether processor fees are deducted where the processor does not return them.]*

---

### 5. INTEGRASI PEMBAYARAN DIGITAL (DISCLAIMER PIHAK KETIGA)
1. Kasir.mu menyediakan antarmuka teknis (*technical integration*) yang menghubungkan aplikasi kasir dengan mitra Penyelenggara Jasa Pembayaran (PJP) berizin Bank Indonesia (QRIS Dinamis melalui Midtrans, atau EDC bank mitra). Pembayaran biaya langganan diproses melalui Midtrans untuk pembayaran Rupiah dan, apabila diaktifkan, Paddle untuk pembayaran kartu internasional.
2. **Kasir.mu bukan merupakan bank atau lembaga keuangan penampung dana**. Kasir.mu tidak pernah mengendapkan atau menampung dana hasil transaksi penjualan Merchant.
3. Seluruh proses penagihan, *settlement* pencairan dana ke rekening bank toko Merchant, perselisihan transaksi (*chargeback*), atau gangguan jaringan perbankan tunduk sepenuhnya pada syarat dan perjanjian antara Merchant dengan mitra PJP terkait.

---

### 6. OPERASIONAL OFFLINE-FIRST & TANGGUNG JAWAB DATA
1. Platform Kasir.mu didesain dengan arsitektur *offline-first*. Aplikasi kasir lokal dapat mencatat transaksi penjualan meskipun koneksi internet terputus, dan akan melakukan sinkronisasi otomatis (*cloud sync*) saat internet kembali terhubung.
2. Merchant bertanggung jawab untuk memastikan perangkat kasir terhubung ke internet secara berkala guna mencadangkan data ke cloud.
3. Kasir.mu menerapkan standar enkripsi dan keamanan data industri terbaik. Namun demikian, Kasir.mu tidak bertanggung jawab atas kehilangan data lokal yang diakibatkan oleh kerusakan fisik perangkat kasir Merchant, serangan malware pada komputer kasir, atau penghapusan manual oleh staf toko.

---

### 7. BATASAN TANGGUNG JAWAB (LIMITATION OF LIABILITY)
1. Sejauh diizinkan oleh hukum yang berlaku di Indonesia, Layanan Kasir.mu disediakan berdasarkan kondisi *"SEBAGAIMANA ADANYA"* (*AS IS*) dan *"SEBAGAIMANA TERSEDIA"* (*AS AVAILABLE*).
2. Kasir.mu tidak bertanggung jawab atas kerugian tidak langsung, kerugian keuntungan usaha (*loss of profits*), atau gangguan usaha yang timbul akibat:
   * Kegagalan jaringan telekomunikasi seluler / internet penyedia layanan lokal Merchant;
   * Kesalahan input harga atau data stok oleh petugas kasir Merchant;
   * Pemadaman listrik di toko Merchant;
   * Keadaan Kahar (*Force Majeure*) seperti bencana alam, kebakaran, kerusuhan, atau kebijakan pemblokiran darurat dari otoritas pemerintah.
3. Dalam kondisi apa pun, batas tanggung jawab ganti rugi maksimal Kasir.mu kepada Merchant dibatasi sebesar total biaya langganan yang sesungguhnya telah dibayarkan oleh Merchant kepada Kasir.mu dalam jangka waktu 3 (tiga) bulan terakhir.

---

### 8. HUKUM YANG BERLAKU & PENYELESAIAN SENGKETA
1. Syarat dan Ketentuan ini diatur dan ditafsirkan sesuai dengan hukum Negara Republik Indonesia.
2. Setiap perselisihan atau sengketa yang timbul akan diselesaikan secara musyawarah untuk mencapai mufakat. Apabila musyawarah tidak mencapai mufakat dalam waktu 30 (tiga puluh) hari kalender, maka sengketa akan diselesaikan melalui yurisdiksi Pengadilan Negeri di domisili hukum PT [Nama PT Anda].

---

### 9. KONTAK RESMI KAMI
Pertanyaan atau permohonan klarifikasi mengenai Syarat dan Ketentuan ini dapat dikirimkan ke:
* **Email Dukungan**: `legal@kasir.mu` / `support@kasir.mu`
* **Alamat Kantor**: PT [Nama PT Anda], [Alamat Lengkap Perusahaan]

<!-- docs-auditor 2026-10-11 — OPERATOR NOTE (corrected): `support@kasir.mu` is a REAL,
     shipped address — it is a constant at website/src/components/ContactForm.tsx:29,
     asserted by its test suite, and published in website/src/i18n/{en,id}.json — so the
     support half of this line is legitimate as written. `legal@kasir.mu` is the unused
     one: it appears in no code, no i18n file and no server config, and the only
     `@kasir.mu` mail SENDER the software configures is `no-reply@kasir.mu`
     (apps/license-server/smtp_mail.go:146, plus the activate, paddle_webhook and
     password_rotation senders). Provision `legal@` (or edit this line) before
     publishing — an address the operator never created is a promise the contact
     section cannot keep. -->

> last audited 11-10-26 by docs-auditor
