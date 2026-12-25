<!-- Audited — full stamp history: docs/records/audits/legal-id-templates-privacy-policy-audit-stamps.md -->

# Template — Kebijakan Privasi Kasir.mu (Privacy Policy compliant with UU PDP 27/2022)

> **Catatan Penggunaan:** Template ini disusun sesuai kepatuhan **UU No. 27 Tahun 2022 tentang Perlindungan Data Pribadi (UU PDP)** dan regulasi Kominfo.
> Wajib dipublikasikan pada situs web `kasir.mu/privacy` dan aplikasi mobile/desktop kasir.

---

## KEBIJAKAN PRIVASI KASIR.MU
**Terakhir Diperbarui: [Tanggal Bulan Tahun]**

**PT [Nama PT Anda]** (selanjutnya disebut **"Kasir.mu"**, **"Kami"**, atau **"Perusahaan"**) berkomitmen penuh untuk melindungi dan menghormati hak privasi serta Data Pribadi dari seluruh pengguna, pemilik toko (*Merchant*), kasir, dan pelanggan akhir (*Customer*) sesuai dengan ketentuan **Undang-Undang Republik Indonesia Nomor 27 Tahun 2022 tentang Perlindungan Data Pribadi (UU PDP)**.

Kebijakan Privasi ini menjelaskan bagaimana Kami mengumpulkan, menggunakan, menyimpan, memproses, dan melindungi Data Pribadi yang diperoleh melalui ekosistem aplikasi kasir (desktop, mobile, tablet) dan layanan komputasi awan (*cloud*) Kasir.mu.

---

### 1. DATA PRIBADI YANG KAMI KUMPULKAN
Kami mengumpulkan kategori data berikut sehubungan dengan penggunaan layanan:

1. **Data Identitas Merchant (Pemilik Usaha)**:
   * Nama lengkap pemilik toko / penanggung jawab badan usaha;
   * Alamat surat elektronik (*email*) aktif;
   * Nomor telepon seluler / WhatsApp aktif;
   * Nama dan alamat fisik lokasi gerai toko / gerai usaha;
   * Nomor Induk Kependudukan (NIK) atau Nomor Pokok Wajib Pajak (NPWP) jika diperlukan untuk verifikasi identitas akun bisnis atau kepatuhan faktur pajak.
2. **Data Operasional Transaksi Kasir**:
   * Katalog produk, rincian harga, jumlah stok barang;
   * Riwayat pencatatan transaksi penjualan kasir;
   * Metode pembayaran yang dipilih konsumen (Tunai, QRIS, Kartu Debit/Kredit).
3. **Data Pelanggan Akhir Toko (*End-Customer*)**:
   * Nomor telepon seluler atau nama pelanggan yang diinput oleh petugas kasir semata-mata atas permintaan/persetujuan pelanggan untuk keperluan pengiriman **struk nota digital via WhatsApp / SMS / Email**.
4. **Data Teknis dan Perangkat Kasir**:
   * Alamat Protokol Internet (IP Address), tipe perangkat keras (hardware kasir/tablet), versi sistem operasi, dan log kegagalan sistem (*crash/error logs*) untuk keperluan pemeliharaan stabilitas sistem.

---

### 2. DASAR HUKUM DAN TUJUAN PEMROSESAN DATA
Sesuai Pasal 20 UU PDP, Kami memproses Data Pribadi berdasarkan persetujuan sah yang eksplisit, pelaksanaan kewajiban perjanjian (*contractual necessity*), dan pemenuhan kewajiban hukum.

Tujuan pemrosesan mencakup:
1. Menyediakan fungsi inti aplikasi kasir, sinkronisasi basis data antar-perangkat, dan pencadangan data cloud;
2. Mengautentikasi hak akses masuk (*login*) pengguna dan mencegah akses tidak sah;
3. Mengirimkan notifikasi tagihan langganan, pembaruan versi perangkat lunak, dan bantuan teknis layanan pelanggan;
4. Menyalurkan data pemrosesan pembayaran secara aman ke mitra Penyelenggara Jasa Pembayaran (PJP) berizin Bank Indonesia;
5. Memenuhi kewajiban penyimpanan data pembukuan dan perpajakan sesuai peraturan perundang-undangan Republik Indonesia.

---

### 3. JAMINAN TIDAK MENJUAL DATA PRIBADI
> [!IMPORTANT]
> **Komitmen Mutlak Kasir.mu**:
> Kami **TIDAK PERNAH dan TIDAK AKAN PERNAH** menjual, menyewakan, memperdagangkan, atau memindahtangankan Data Pribadi Merchant maupun data konsumen toko Merchant kepada pihak ketiga mana pun untuk tujuan periklanan, pemasaran pihak ketiga, atau monetisasi data tanpa persetujuan tegas Anda.

---

### 4. PENYIMPANAN DAN KEAMANAN DATA
1. **Standar Keamanan Teknis**:
   * Seluruh pengiriman data antara aplikasi kasir lokal dan server komputasi awan dienkripsi menggunakan **HTTPS**. *(Catatan bagi penyusun: versi TLS dinegosiasikan di tepi platform — Northflank/Caddy — dan **tidak dipin oleh kode di repositori ini**; `apps/unified/Caddyfile:4-5` mencatat TLS dihentikan di tepi. Menyebut versi tertentu seperti "TLS 1.3" adalah klaim tentang penyedia yang tidak dapat diverifikasi dari pohon ini. Kalimat ini menyebut "TLS 1.3 / HTTPS" sampai 2026-10-19.)*
   * Kata sandi akun dienkripsi menggunakan algoritma pengacakan satu arah yang kuat (*cryptographic hash with salt*). *(Catatan: mekanismenya bcrypt untuk kata sandi akun, Argon2id untuk PIN staf lokal — lihat `apps/license-server/web_password.go:106` dan `platform/core/src/auth.rs:23-37`.)*
   * Akses ke basis data produksi dibatasi secara ketat berdasarkan prinsip hak akses minimum (*Principle of Least Privilege*).
2. **Lokasi Penyimpanan Data (*Data Residency*)**:
   Data transaksi dan identitas pengguna disimpan pada infrastruktur cloud berstandar industri dengan pusat data regional yang mematuhi standar perlindungan data nasional Indonesia.
3. **Periode Retensi Data**:
   Kami menyimpan data transaksi selama akun Merchant berstatus aktif dan sekurang-kurangnya selama 5 (lima) tahun setelah penutupan akun guna memenuhi ketentuan retensi dokumen pembukuan perpajakan sesuai UU Ketentuan Umum dan Tata Cara Perpajakan (UU KUP).

   <!-- docs-auditor 2026-10-08 — OPERATOR NOTE, not part of the published instrument:
        the sentence above states a POLICY OBLIGATION tied to UU KUP; it is not a
        description of an enforced software mechanism. What the code actually does
        today (verified): the cloud server prunes SYNC data at 90 days —
        archive_stock_movements(90) and offline_queue deletion, both in
        apps/cloud-server/src/prune.rs:20,66,74 — while transaction history lives in
        the tenant's own SQLite DB on the device, where no 5-year floor is enforced.
        There is also NO account-deletion / erasure code path in apps/cloud-server —
        the "Right to Erasure" promise in §5.3 has no software implementation yet.
        Resolve those two gaps before relying on this clause as a description of the
        service, or keep it and state that retention/deletion is performed
        operationally. -->

---

### 5. HAK-HAK SUBJEK DATA PRIBADI (SESUAI UU PDP)
Sebagai pemilik Data Pribadi, Anda memiliki hak-hak yang dijamin oleh hukum:
1. **Hak Akses dan Salinan**: Hak untuk meminta konfirmasi dan salinan data pribadi yang Kami kelola melalui fitur ekspor data mandiri pada aplikasi. <!-- docs-auditor 2026-10-08: the export exists but the format is CSV/JSON (crates/kasirmu-core/src/export/mod.rs); no Excel writer ships. If this clause names formats, keep it to those two. -->
2. **Hak Koreksi**: Hak untuk melengkapi atau memperbaiki ketidakakuratan data pribadi akun Anda kapan saja.
3. **Hak Penghapusan (*Right to Erasure*)**: Hak untuk meminta penghapusan akun dan data pribadi dari server cloud Kami apabila Anda memutuskan berhenti berlangganan, sepanjang tidak bertentangan dengan kewajiban retensi hukum perundang-undangan.
4. **Hak Penarikan Persetujuan**: Hak untuk mencabut persetujuan pemrosesan data pribadi yang sebelumnya telah diberikan.

---

### 6. PEMBERITAHUAN KEGAGALAN PERLINDUNGAN DATA (DATA BREACH)
Dalam hal terjadi insiden kegagalan perlindungan data pribadi atau kebocoran data pada sistem Kami, Kasir.mu berkomitmen menyampaikan pemberitahuan tertulis paling lambat dalam waktu **$3 \times 24$ jam** kepada Subjek Data terkait dan Lembaga Otoritas Perlindungan Data Pribadi sesuai amanat Pasal 46 UU PDP.

---

### 7. NARAHUBUNG DAN PEJABAT PERLINDUNGAN DATA
Apabila Anda memiliki pertanyaan, keberatan, atau ingin melaksanakan hak-hak subjek data Anda, silakan hubungi Tim Kepatuhan Privasi Kami melalui:

* **Petugas Perlindungan Data / Kontak Privasi**: `privacy@kasir.mu`
* **Alamat Kantor**: PT [Nama PT Anda], [Alamat Lengkap Perusahaan]

<!-- docs-auditor 2026-10-08 — OPERATOR NOTE: `privacy@kasir.mu` is not referenced
     anywhere in the codebase; the software's only `@kasir.mu` sender is
     `no-reply@kasir.mu` (apps/license-server/smtp_mail.go:146). Provision the
     mailbox — a data-subject contact a privacy policy names is one an operator
     must actually monitor. -->

> last audited 11-10-26 by docs-auditor
