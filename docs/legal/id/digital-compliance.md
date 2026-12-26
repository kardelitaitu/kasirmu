<!-- Audited — full stamp history: docs/records/audits/legal-id-digital-compliance-audit-stamps.md -->

# Digital Compliance & Financial Regulatory Framework

> **Status:** `[DECIDED]` & `[VERIFIED]` against Permenkominfo No. 5/2020 jo. 10/2021, UU Perlindungan Data Pribadi (UU PDP No. 27/2022), and Peraturan Bank Indonesia (PBI No. 23/6/PBI/2021).
> **Tujuan:** Memastikan operasional platform cloud SaaS kasir.mu 100% patuh regulasi digital Indonesia, mencegah risiko pemblokiran domain/sistem oleh Kominfo, dan mematuhi regulasi perbankan/pembayaran digital.

---

## 1. Pendaftaran PSE Lingkup Privat Domestik (Kemenkominfo)

### 1.1 Dasar Hukum & Kewajiban
Berdasarkan **Peraturan Menteri Komunikasi dan Informatika No. 5 Tahun 2020** jo. **Permenkominfo No. 10 Tahun 2021**:
* Setiap badan usaha yang mengoperasikan portal, situs, atau aplikasi jaringan digital untuk:
  1. Menyediakan, mengelola, dan/atau mengoperasikan penawaran dan/atau perdagangan barang dan/atau jasa;
  2. Menyediakan layanan transaksi keuangan;
  3. Memproses Data Pribadi untuk kegiatan operasional yang melayani masyarakat di wilayah Indonesia;
  **WAJIB** mendaftarkan diri sebagai **Penyelenggara Sistem Elektronik (PSE) Lingkup Privat Domestik** sebelum sistem mulai digunakan oleh publik.

> [!WARNING]
> Platform yang tidak terdaftar dikenai sanksi administratif berupa surat peringatan tertulis, denda, hingga **pemutusan akses (pemblokiran situs, domain `kasir.mu`, dan API endpoint)** oleh Ditjen Aptika Kominfo.

### 1.2 Prosedur Pendaftaran via OSS-RBA (Gratis)
Pendaftaran PSE dilakukan secara digital tanpa dipungut biaya melalui integrasi OSS:
1. Login ke portal OSS (`https://oss.go.id`) menggunakan akun PT Perorangan.
2. Masuk ke menu **PB-UMKU (Perizinan Berusaha Untuk Menunjang Kegiatan Usaha)**.
3. Pilih KBLI terkait (`62010` atau `58290`), lalu cari perizinan: **Tanda Daftar Penyelenggara Sistem Elektronik (TDPSE) Domestik**.
4. Lengkapi formulir pendaftaran sistem elektronik:
   * **Nama Sistem Elektronik**: `Kasir.mu - Cloud POS & Merchant OS`
   * **Bentuk Sistem**: Web Application, Desktop Tauri Client, & Mobile Application
   * **Domain / URL**: `kasir.mu`, `api.kasir.mu`
   * **Kategori Sistem**: Layanan Perdagangan & Pengolahan Data Transaksi
   * **Deskripsi Singkat**: Aplikasi kasir berbasis cloud multi-platform untuk manajemen transaksi penjualan, inventori stok, dan laporan keuangan UMKM.
   * **Profil Pengelolaan Data Pribadi**: Memproses data nama, nomor telepon, dan email merchant.
   * **Lokasi Data Center / Cloud Provider**:
     * Primary Edge / API Routing: Cloudflare (Global / Anycast)
     * Backend Sync & Database: Northflank / Managed PostgreSQL (Region Asia / Singapore / Jakarta).
5. OSS menerbitkan **Tanda Daftar PSE (TDPSE)** yang dilengkapi QR Code dan nomor pendaftaran resmi Kominfo.
6. Nama perseroan dan sistem akan tercatat di situs publik resmi Kominfo: `https://pse.kominfo.go.id/tdpse-domestik`.

---

## 2. Kepatuhan UU Perlindungan Data Pribadi (UU PDP No. 27/2022)

Kasir.mu memproses data pemilik bisnis (merchant) dan data pelanggan akhir (pelanggan toko). Sesuai UU No. 27/2022 tentang Perlindungan Data Pribadi:

### 2.1 Pembedaan Peran Hukum Kasir.mu
1. **Sebagai Pengendali Data Pribadi (*Data Controller*)**:
   * **Objek**: Data akun merchant (Nama lengkap pemilik, email, nomor WhatsApp, nomor KTP/NPWP jika ada verifikasi akun, alamat toko).
   * **Kewajiban**: Wajib memperoleh persetujuan tegas (*explicit consent*) melalui Syarat & Ketentuan serta Kebijakan Privasi saat registrasi akun.
2. **Sebagai Prosesor Data Pribadi (*Data Processor*)**:
   * **Objek**: Data pelanggan akhir merchant (Nomor telepon pembeli untuk kirim struk WhatsApp, nama pembeli pada nota pemesanan).
   * **Kewajiban**: Kasir.mu hanya memproses data tersebut semata-mata atas instruksi merchant untuk pengiriman struk/nota. Kasir.mu **DILARANG KERAS** menjual, menyewakan, atau memanfaatkan data pelanggan akhir merchant untuk keperluan periklanan pihak ketiga tanpa persetujuan.

### 2.2 Hak-Hak Subjek Data yang Wajib Didukung Sistem
Sistem kasir.mu wajib menyediakan fitur teknis yang memungkinkan pemenuhan hak subjek data:
* **Hak Akses & Portabilitas**: Merchant dapat mengekspor seluruh data penjualan dan transaksinya dalam format standar (CSV / JSON). <!-- docs-auditor 2026-10-08: removed "Excel" — no xlsx writer exists (git grep -il 'xlsx|excel' -- '*.rs' '*.toml' returns nothing); CSV and JSON are both real in crates/kasirmu-core/src/export/mod.rs. -->
* **Hak Koreksi**: Merchant dapat memperbarui profil bisnis dan informasi kasir kapan saja.
* **Hak Penghapusan (*Right to Erasure*)**: Merchant dapat mengajukan penutupan akun dan penghapusan data toko dari cloud kasir.mu.
* **Retensi Data**: Dokumen kebijakan retensi data (data logging & audit trail) diatur sesuai UU KUP untuk kepatuhan perpajakan pembukuan — **namun jendela retensi yang BENAR-BENAR DITEGAKKAN oleh kode lebih pendek dari itu, dan berbeda per paket.** Nilai sebenarnya ada di `audit_retention_days()` (`crates/kasirmu-core/src/subscription/tier.rs:198-205`): Free/OneTime **tidak punya** retensi audit sama sekali (`None`), Plus **90 hari**, Pro **180 hari**, Premium **365 hari**, Enterprise **1.095 hari (3 tahun)**. Retensi log sinkron di cloud server adalah **90 hari** (`apps/cloud-server/src/prune.rs:20`). Kalimat ini menyatakan "minimal 5 tahun" sampai 2026-10-19, dan itu **tidak benar**: tidak ada jendela retensi 5 tahun di kode mana pun, dan paket tertinggi pun hanya 3 tahun. Jika UU KUP menuntut 5 tahun, itu **kewajiban yang belum diimplementasikan**, bukan properti sistem — dan `docs/security/data-residency-and-retention.md` sudah mencatat bahwa retensi adalah tindakan operator, bukan jaminan kode.

### 2.3 Standar Keamanan Minimum (Security Baseline)
* Enkripsi seluruh lalu lintas data menggunakan HTTPS; **versi TLS dinegosiasikan di tepi platform (Northflank/Caddy), bukan oleh kode di repositori ini** — `apps/unified/Caddyfile:4-5` mencatat bahwa TLS dihentikan di tepi untuk bentuk satu-deployment. Karena itu klaim "TLS 1.3" adalah **fakta penyedia yang tidak dapat dibuktikan dari pohon ini**, bukan properti yang diverifikasi. Diperiksa 2026-10-19: tidak ada direktif `tls` maupun pin versi protokol di `apps/unified/Caddyfile` atau `ops/docker/`.
* Hashing kredensial akun menggunakan algoritma kuat (Argon2id / bcrypt dengan salt acak). <!-- docs-auditor 2026-10-08: removed "PBKDF2" — it is not used for hashing (the only occurrence is `validate_phc_pin_hash` REJECTING a `$pbkdf2-` prefix, crates/kasirmu-cli/src/commands/tests/catalog.rs:404). Argon2id is real (crates/kasirmu-core/src/kasirpkg.rs:181); the schema comment allows bcrypt or argon2 (migrations/20260813_init.sql:975). -->
* Database write isolation dan role-based access control (RBAC). The built-in roles are `role-owner`, `role-manager`, `role-admin`, `role-auditor`, `role-staff` and `role-custom` (`platform/core/src/rbac.rs:306-320`); the retired `role-cashier`/`role-kitchen` fold into `role-staff` (spec 0048, migration 129). <!-- docs-auditor 2026-10-11: corrected "Owner, Supervisor, Cashier" — `Supervisor` has never been a role id (zero hits in rbac.rs) and `Cashier` is retired. -->
* Mekanisme pelaporan insiden kebocoran data (*data breach notification*) paling lambat $3 \times 24$ jam kepada otoritas PDP dan subjek data terkait jika terjadi kegagalan keamanan sistem.

---

## 3. Regulasi Sistem Pembayaran (Bank Indonesia - PBI 23/6/PBI/2021)

Kasir.mu menyediakan integrasi pembayaran QRIS dan EDC/kartu. Di Indonesia, industri pembayaran diatur secara ketat oleh Bank Indonesia melalui Peraturan Bank Indonesia No. 23/6/PBI/2021 tentang Penyelenggara Jasa Pembayaran (PBI PJP).

### 3.1 Posisi Hukum Kasir.mu: Non-PJP (Merchant Enabler / Technical Integrator)
* **Kewajiban Izin PJP**: Badan usaha yang menampung dana pihak ketiga (e-wallet/escrow) atau bertindak sebagai *payment gateway* pemroses transfer wajib memiliki Izin PJP Kategori 1 atau Kategori 2 dari Bank Indonesia dengan modal disetor minimum puluhan miliar rupiah.
* **Strategi Aman Kasir.mu**:
  * Kasir.mu beroperasi murni sebagai **Penyedia Platform Teknologi Kasir (*Point of Sale Software Provider / Merchant Enabler*)**.
  * Kasir.mu **TIDAK PERNAH** menampung, mengendapkan, atau mengelola dana hasil penjualan merchant (*No Fund Pooling / No Escrow*).
  * Seluruh pemrosesan pembayaran nontunai (QRIS Dinamis, Kartu Debit/Kredit) diintegrasikan langsung dengan mitra PJP berizin resmi dari Bank Indonesia (**Midtrans / PT Midtrans** untuk QRIS Dinamis, atau Bank Penerbit untuk EDC). Xendit tidak terintegrasi dan tidak disebut sebagai mitra sampai integrasi serta perjanjian kemitraannya benar-benar ada.
  * **Alur Dana Langsung**:
    $$\text{Konsumen} \xrightarrow{\text{Bayar via QRIS/EDC}} \text{Mitra PJP Berizin BI} \xrightarrow{\text{Settlement Langsung}} \text{Rekening Bank Merchant}$$
  * Kasir.mu hanya menerima panggilan API (*webhook notification*) bahwa pembayaran berhasil untuk menandai nota kasir lunas.
* **Keuntungan Hukum**: Kasir.mu bebas dari kewajiban perizinan PJP Bank Indonesia yang berbelit, audit kepatuhan PBI, dan persyaratan modal raksasa.

> last audited 11-10-26 by docs-auditor
