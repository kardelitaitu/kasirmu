settings-title = Pengaturan

# ── Sidebar navigation labels ──
# ── Lisensi: remediasi kuota (§J) ──
settings-license-quota-title = Status kuota
settings-license-quota-intro = Sumber daya diukur terhadap kuota paket { $tier } — angka yang sama yang diterapkan gerbang pembuatan.
settings-license-quota-ok = Semua masih dalam batas kuota.
settings-license-quota-over-aria = Sumber daya melebihi kuota
settings-license-quota-over-heading = Melebihi kuota — arsipkan atau tingkatkan paket
settings-license-quota-over-line = { $current } dari { $limit } — { $excess } berlebih
settings-license-quota-guidance = Arsipkan sumber daya yang tidak terpakai di layar terkait, atau tingkatkan paket untuk menaikkan batas. Tidak ada yang dihapus otomatis.
settings-license-quota-load-failed = Tidak dapat memuat penilaian kuota.
settings-license-quota-refresh = Segarkan
settings-license-quota-dim-locations = Lokasi
settings-license-quota-dim-pos-registers = Terminal POS
settings-license-quota-dim-warehouses = Titik stok gudang
settings-license-quota-dim-staff = Akun staf
settings-license-quota-dim-products = Produk
# §J B3 — cap KDS per lokasi. Tidak ada baris pemakaian tingkat tenant untuk
# ini, jadi labelnya tetap diperlukan meski dimensinya bukan kuota tenant.
settings-license-quota-dim-kds-screens = Layar KDS (lokasi ini)
# Marker S4 — agregat node topologi per toko: satu baris per toko yang
# menghitung instance non-arsip terhadap JUMLAH batas per lokasi, berlebih
# sejak ≥1 instance harus ditangguhkan kuota. Dihitung saat dibaca, tidak
# pernah disimpan.
settings-license-quota-dim-topology-nodes = Node topologi (toko ini)
# §J B3 — baris yang dibatasi per lokasi, bukan per tenant.
settings-license-quota-loc-aria = Batas kuota per lokasi
settings-license-quota-loc-title = Batas per lokasi
# Baris kegagalan generik B1 diberi slot alasan, karena id toko yang ditolak dan
# koneksi yang putus butuh jawaban berbeda. Alasannya adalah pesan hasil pemetaan
# KIND menurut ERR-05/06, bukan kalimat backend itu sendiri — baris mana yang
# dimaksud dibaca dari id toko yang dicetak kartu di samping baris ini.
settings-license-quota-remedy-failed-detail = Aksi tersebut gagal: { $reason }. Angka kuota di atas tidak berubah.
# §J B1 — dua aksi perbaikan register workspace pada kartu melebihi kuota.
# remedy-hint menyebut nama toko karena kartu ini terbaca sebagai tingkat tenant
# sementara kedua aksinya terikat satu toko; teksnya tidak boleh menimbulkan
# kesan lain.
settings-license-quota-remedy-aria = Perbaikan register workspace
settings-license-quota-remedy-title = Register workspace
settings-license-quota-remedy-hint = Suspensi register surplus milik { $store }, atau pulihkan yang sempat disuspensi oleh penurunan paket sebelumnya. Hanya toko ini yang terpengaruh.
settings-license-quota-remedy-suspend = Suspensi surplus
settings-license-quota-remedy-recover = Pulihkan yang disuspensi
settings-license-quota-remedy-suspended = { $count } register surplus disuspensi. Dinonaktifkan, bukan dihapus.
settings-license-quota-remedy-recovered = { $count } register yang disuspensi telah dipulihkan.
settings-license-quota-remedy-none = Tidak ada yang berubah — tidak ada register toko ini yang melebihi batas atau sedang disuspensi.
settings-nav-general = Umum
settings-nav-sync = Sinkronisasi Cloud
settings-nav-license = Lisensi
settings-nav-topology = Topologi

# ── Kerangka layar Setelan (penataan ulang) ──
# Satu label navigasi untuk tiap layar kosong di features/settings/screens/.
# Scaffold General memakai settings-nav-general di atas; dua belas kunci berikut
# berpasangan satu-lawan-satu dengan file sisanya, dalam urutan yang sama.
settings-nav-license-subscription = Lisensi & Langganan
settings-nav-devices-connectivity = Perangkat & Konektivitas
settings-nav-business-defaults = Default Bisnis
settings-nav-features-modules = Fitur & Modul
settings-nav-security-account = Keamanan & Akun
# Heading of the Security & Account page's single card: the signed-in user, their
# role, and the sign-out control (rendered by components/RoleBadge.tsx).
settings-section-security = Sesi aktif
settings-nav-data-sync = Data & Sinkronisasi
settings-nav-data-management = Manajemen Data
settings-nav-sync-status = Status Sinkronisasi
settings-nav-sync-conflicts = Konflik Sinkronisasi
settings-nav-offline-queue = Antrean Offline
settings-nav-tax-configuration = Konfigurasi Pajak
settings-nav-exchange-rates = Kurs Valuta Asing
settings-nav-system-diagnostics = Diagnostik Sistem
settings-nav-email-reports = Laporan Email
settings-nav-appearance = Tampilan
settings-email-desktop-only = Mengirim dan menjadwalkan laporan memerlukan aplikasi desktop.
settings-screen-placeholder = Halaman ini sedang dibangun ulang.
settings-screen-migrating = Konten setelan yang ada akan dipindahkan ke sini secara selektif.
# Gerbang lantai halaman Setelan: roleAtLeast (utils/role.ts) menampilkan teks ini
# untuk peran di bawah lantai admin.
# (Kunci `settings-nav-plus-badge-aria` lama ada di sini. Dihapus saat pil teks
# "Plus+" di bilah sisi menjadi TIER_BADGE SVG yang mengikuti paket: lencana kini
# menyatakan paket lewat `workspace-home-tools-requires-tier-<tier>` di
# shared.ftl, kunci yang sama dengan kartu Tools beranda, agar kedua permukaan
# tidak berbeda kata.)
settings-locked-title = Setelan dibatasi
settings-locked-desc = Setelan hanya tersedia untuk manajer, administrator, dan pemilik.
settings-sidebar-nav-aria = Navigasi pengaturan
settings-sidebar-expand-aria = Buka bilah sisi pengaturan
settings-sidebar-collapse-aria = Tutup bilah sisi pengaturan
settings-back-aria = Kembali
settings-sidebar-search-aria = Cari pengaturan
settings-sidebar-search-clear-aria = Hapus pencarian
# Bertahan pada IA datar: tanpa kategori, "tutup semua" melipat semua halaman
# ke bilah ikon, artinya menutup bilah sisi.
settings-sidebar-collapse-all-aria = Tutup semua halaman
settings-search-placeholder = Cari
settings-shortcut-btn-aria = Pintasan keyboard
settings-shortcuts-title = Pintasan keyboard
settings-sidebar-pinned-group-aria = Bagian yang disematkan
settings-sidebar-resize-aria = Ubah ukuran bilah sisi
settings-nav-pin-aria = Sematkan { $name }
settings-nav-unpin-aria = Lepas sematan { $name }
settings-sidebar-no-results = Tidak ada bagian yang cocok
settings-sidebar-clear-results = Hapus pencarian

# ── Live-region announcements (localized via Fluent vars, P60-4e) ──
settings-announce-section-opened = Setelan { $section } dibuka
settings-announce-search-none = Tidak ada pengaturan yang cocok dengan pencarian
settings-announce-search-count =
    { $count ->
        [one] { $count } hasil ditemukan
       *[other] { $count } hasil ditemukan
    }
settings-announce-search-cleared = Pencarian dihapus

settings-key-rotation-overdue = Rotasi kunci enkripsi sudah terlambat. Rotasi kunci dari Pengaturan Keamanan untuk menjaga kepatuhan PCI-DSS.
settings-key-rotation-due = Rotasi kunci enkripsi jatuh tempo dalam { $count } hari. Silakan rotasi dari Pengaturan Keamanan.

# ── Keyboard shortcut descriptions (popover) ──
settings-shortcuts-desc-navigate = Navigasi item
settings-shortcuts-desc-firstlast = Item pertama / terakhir
settings-shortcuts-desc-close = Tutup bilah sisi seluler

settings-theme-toggle-dark-aria = Beralih ke mode gelap
settings-theme-toggle-light-aria = Beralih ke mode terang
settings-store-name = Nama Toko
settings-tax-id = NPWP
settings-theme = Tema
settings-save = Simpan Pengaturan

appearance-preview-btn-label = Tombol Utama
appearance-preview-btn-outline-label = Sekunder
appearance-preview-badge-label = Aktif

# ── Product Lookup ──

### First-run provisioning (ADR #56 §2.3).
setup-provision-title = Siapkan terminal ini
setup-provision-account-section = Akun kasir.mu
setup-provision-account-hint = Hubungkan perangkat Anda ke akun gratis untuk mengaktifkan sinkronisasi otomatis dan perlindungan lisensi.
setup-provision-offline-warn = Koneksi internet diperlukan untuk membuat atau menautkan akun Anda.
# Jalan KELUAR dari kondisi offline, bukan hanya alasan jalan masuk tertutup.
# provision_device adalah SQLite lokal, jadi merchant tanpa sinyal tetap bisa
# menyiapkan terminal — tetapi pada mode tertaut (default) semua kontrol nonaktif
# dan peringatan hanya menyebut alasannya. Ini satu klik ke mode yang masih jalan.
setup-provision-offline-switch-local = Selesaikan tanpa akun
# Yang sebenarnya dibutuhkan QR, dinyatakan sebelum merchant mengeklik: perangkat
# kedua yang SUDAH masuk ke akun. Kalau tidak disebut, terbaca sebagai universal,
# dan merchant yang menyiapkan satu terminal sendirian tidak dapat melakukannya.
# Teks biasa, BUKAN `{ ' …' }`. Pesan yang seluruh nilainya hanya placeable
# ditolak parser Fluent, sehingga id-nya tidak ada saat runtime dan
# @fluent/react memakai children komponen sebagai cadangan — yaitu Bahasa Inggris
# di semua perangkat. Terdeteksi di perangkat keras 2026-10-01.
setup-account-pair-requirement = Pasangkan QR membutuhkan HP kedua yang sudah masuk ke akun Anda.
# Gerbang kirim, diberi nama. Tombol nonaktif tidak bisa ditekan dan tidak bisa
# menjelaskan dirinya sendiri, dan kartu ini lebih tinggi dari viewport, sehingga
# syarat yang belum terpenuhi maupun kontrol untuk memperbaikinya sama-sama
# tak terlihat. Tiap butir adalah tombol: masing-masing memindahkan fokus ke kolom
# yang harus diubah.
setup-provision-gate-heading = Masih diperlukan sebelum penyiapan selesai:
setup-provision-gate-account = Tautkan akun, atau pilih "Offline saja"
setup-provision-gate-store-type = Pilih jenis usaha
setup-provision-gate-location = Nama toko
setup-provision-gate-owner-name = Nama Anda
setup-provision-gate-username = Nama masuk
setup-provision-gate-pin = PIN minimal 4 angka
setup-provision-gate-pin-match = Kedua PIN sama
# Yang akan dipakai terminal ini. provisionDevice selalu mengirim mata uang dan
# zona waktu; merchant diberi tahu keduanya.
setup-provision-locale-note = Disiapkan dalam { $currency } ({ $timezone }). Bisa diubah nanti di Pengaturan.
# Label langkah untuk rel progres saat pertama kali dijalankan. Tiga langkah,
# sesuai tiga keputusan yang benar-benar menjadi syarat pengiriman formulir:
# cara terminal ditautkan, jenis tokonya, dan siapa yang bisa masuk. Rel ini
# bukan hiasan — kartunya setinggi ~1420px pada tablet 1366px, jadi tombol kirim
# dimulai di bawah lipatan layar dan merchant tidak tahu posisinya tanpa rel ini.
setup-provision-mode-section = Apakah terminal ini ditautkan ke akun Anda?
setup-provision-step-progress = Langkah { $current } dari { $total }
setup-provision-step-account = Akun
setup-provision-step-store = Toko
setup-provision-step-owner = Pemilik
setup-provision-step-back = Kembali
setup-provision-step-next = Lanjut
setup-mode-local-title = Offline saja
setup-mode-local-desc = Jaga terminal ini sepenuhnya offline. Tanpa akun, tanpa sinkronisasi — ruang kerja gratis dibuat di perangkat.
setup-mode-linked-title = Tautkan akun kasir.mu Anda
setup-mode-linked-desc = Daftar atau masuk untuk menautkan terminal ini ke akun Anda, untuk sinkronisasi antarperangkat, backup cloud, dan paket Anda.
setup-tab-pair = Pasangkan QR
setup-tab-google = Masuk Google
setup-tab-email = Kode Email
setup-provision-store-type = Jenis usaha apa ini?
setup-store-type-simple-retail = Toko
setup-store-type-simple-retail-blurb = Barcode, tunai, struk, stok, pajak
setup-store-type-restaurant = Restoran atau kafe
setup-store-type-restaurant-blurb = Meja, layar dapur, login staf
setup-provision-tax-preset = Pengaturan Pajak
setup-tax-preset-ppn11 = PPN 11%
setup-tax-preset-ppn11-desc = Standar PPN Indonesia (11%)
setup-tax-preset-ppn11-service5 = PPN 11% + Layanan 5%
setup-tax-preset-ppn11-service5-desc = Restoran & kafe dengan biaya layanan
setup-tax-preset-tax-free = Bebas Pajak (0%)
setup-tax-preset-tax-free-desc = Usaha Non-PKP tanpa pungutan pajak
setup-provision-seed-catalog = Isi 5 produk contoh untuk memulai
setup-provision-location-label = Nama toko
setup-provision-owner-name-label = Nama Anda
setup-provision-owner-username-label = Nama masuk
setup-provision-pin-label = PIN (minimal 4 angka)
setup-provision-pin-confirm-label = Konfirmasi PIN
setup-provision-pin-too-short = Gunakan minimal 4 digit.
setup-provision-pin-mismatch = PIN ini belum cocok.
setup-provision-submit = Selesaikan penyiapan
setup-provision-success = Terminal ini siap.
setup-provision-error = Tidak dapat menyelesaikan penyiapan terminal ini. Silakan coba lagi.
setup-provision-account-required = Harap tautkan akun kasir.mu Anda sebelum menyelesaikan penyiapan.

# `setup-account-title` dan `setup-account-desc` dihapus 2026-10-01: keduanya
# milik langkah akun SetupWizard yang sudah retirement (dihapus di badd31d2e) dan
# tidak ada sumber yang memakainya — lihat rekomendasi 2 di
# setup-wizard-audit.md. Keluarga akun di bawah ini milik ProvisioningFlow.
setup-account-google = Lanjutkan dengan Google
setup-account-waiting = Menunggu browser Anda…
setup-account-linked = Tertaut ke { $email }.
setup-account-failed = Tidak dapat menautkan perangkat ini. Coba lagi, atau lanjutkan tanpa menautkan.
setup-account-retry = Coba lagi
setup-account-tablet = Gunakan kode yang dikirim ke email akun Anda untuk menautkan perangkat ini.
setup-account-email = Email akun
# Label terlihat untuk kolom email/kode di tablet. Sebelumnya hanya ada
# `placeholder`, yang bukan nama aksesibel: pembaca layar mengumumkan dua kotak
# teks tanpa label, dan satu-satunya cara menyebutnya adalah lewat placeholder —
# yang langsung hilang begitu pengguna mengetik.
setup-account-email-label = Email akun
setup-account-code-label = Kode verifikasi
setup-account-send = Kirim kode ke email
setup-account-code = Kode 6 digit
setup-account-verify = Verifikasi
# `setup-account-sent` dan `setup-account-optional` dihapus 2026-10-01, sama seperti
# pasangan di atas: keduanya milik wizard yang sudah retirement, dan keduanya
# tidak terbaca — alur ini tidak memberi pesan saat kode terkirim (munculnya kolom
# kode sudah menjadi sinyalnya).
# Status saat proses (tablet). `setup-account-waiting` di atas menyebut browser dan tetap
# dipakai kontrol Google, yang memang membuka browser.
setup-account-sending = Mengirim kode…
setup-account-verifying = Memeriksa kode…
# Kegagalan inline untuk jalur email di tablet. `setup-account-failed` di atas
# adalah kalimat "gagal menautkan" dan salah konteks untuk kode yang sekadar
# ditolak: belum ada yang tertaut, dan perbaikannya adalah mengetik ulang kodenya,
# bukan mengulang seluruh penyambungan akun. Masing-masing menyebut langkah yang
# benar-benar gagal.
setup-account-send-failed = Kode tidak terkirim. Periksa alamatnya lalu coba lagi.
setup-account-verify-failed = Kode itu tidak berhasil. Periksa lalu coba lagi, atau kirim ulang.

setup-features-toggle-aria =
    .aria-label = Aktifkan/nonaktifkan { $label }

# Gerbang setup QRIS (pemicu Free→Plus C1 — onboarding)

    [one] fitur diaktifkan
    *[other] fitur diaktifkan
}

# Live Setup Preview
lsp-title = Pratinjau Fitur
lsp-subtitle =
  Sidebar akan menampilkan { $count } rute yang diaktifkan oleh pilihan Anda
lsp-section-workspaces = Ruang Kerja
lsp-section-nav = Item Navigasi
lsp-workspaces-aria = Pratinjau ruang kerja
lsp-nav-aria = Pratinjau navigasi
lsp-nav-empty = Belum ada item navigasi yang terbuka
lsp-nav-count = { $count } / { $total } item terbuka
lsp-ws-status-active = { $name } — aktif
lsp-ws-status-inactive = { $name } — nonaktif

ws-preview-name-restaurant-pos = POS Restoran
ws-preview-name-store-pos = POS Toko
ws-preview-name-kds = Tampilan Dapur
ws-preview-name-warehouse = Gudang
ws-preview-name-admin = Admin

# ── Settings Page (remaining) ──
settings-page-title = Pengaturan
settings-loading = Memuat pengaturan…
settings-section-loading = Memuat…
settings-load-partial = Sebagian pengaturan gagal dimuat. Coba lagi.
settings-section-store = Toko
settings-section-currency = Mata Uang
settings-currency-loading = Memuat mata uang…
settings-field-store-name = Nama toko
# Shown under the store-name input when it is left empty on blur.
settings-store-name-required = Nama toko wajib diisi
settings-field-address = Alamat
settings-field-branch = Cabang
settings-field-tax-id = NPWP
settings-field-default-currency = Mata uang default

# ── Tampilan ──
settings-btn-save = Simpan
settings-close-unsaved-title = Keluar dengan perubahan yang belum disimpan?
settings-close-unsaved-msg = Perubahan pengaturan Anda belum disimpan. Menutup sekarang akan membuangnya.
settings-close-unsaved-discard = Buang & tutup
settings-close-unsaved-keep = Lanjut mengedit
settings-btn-revert = Kembalikan

settings-btn-revert-aria =
    .aria-label = Kembalikan pengaturan ke keadaan tersimpan terakhir

settings-saved = Tersimpan!
settings-section-sync = Sinkronisasi Cloud
settings-sync-server-url = URL Server
settings-sync-resolved-origin = Server yang dipakai: { $origin } ({ $source })
settings-sync-api-key = Kunci API
settings-sync-enabled = Aktifkan Sinkronisasi Cloud
settings-sync-sync-now = Sinkron Sekarang
settings-sync-syncing = Menyinkronkan…
settings-sync-test-connection = Tes Koneksi
settings-sync-testing = Menguji…
settings-sync-test-failed = Tes koneksi gagal
settings-sync-token-request-failed = Permintaan token gagal — periksa URL server
settings-sync-request-token = Minta Token
settings-sync-requesting = Meminta…
settings-sync-error = Sinkronisasi gagal
settings-sync-plan-required = Sinkronisasi cloud membutuhkan paket berbayar
settings-sync-plan-required-hint = Penjualan lokal tetap berjalan — tingkatkan paket untuk menyinkronkannya ke cloud.

# ── Token expiry badge ──────────────────────────────────
settings-sync-expiry-expired = Kedaluwarsa
settings-sync-expiry-in-days = { $count ->
    [one] Kedaluwarsa dalam 1 hari
   *[other] Kedaluwarsa dalam { $count } hari
}
settings-sync-expiry-in-hours = { $count ->
    [one] Kedaluwarsa dalam 1 jam
   *[other] Kedaluwarsa dalam { $count } jam
}
settings-sync-expiry-in-minutes = { $count ->
    [one] Kedaluwarsa dalam 1 menit
   *[other] Kedaluwarsa dalam { $count } menit
}
settings-sync-expiry-less-than-minute = Kedaluwarsa dalam kurang dari 1 menit
settings-sync-expiry-fallback = Kedaluwarsa { $iso }
settings-sync-result = Sinkronisasi terakhir: { $synced } tersinkron, { $failed } gagal
settings-sync-success = Sinkronisasi selesai: { $synced } tersinkron, { $failed } gagal
settings-sync-nothing = Tidak ada yang perlu disinkronkan
settings-store-name-placeholder =
    .placeholder = Toko kasir.mu
settings-address-placeholder =
    .placeholder = Jl. Contoh No. 123
settings-tax-id-placeholder =
    .placeholder = 12-345-678-9-000
settings-branch-placeholder =
    .placeholder = Cabang Utama
settings-server-url-placeholder =
    .placeholder = https://api.example.com
settings-api-key-placeholder =
    .placeholder = Masukkan kunci API
settings-api-key-masked =
    .placeholder = ••••••••
settings-api-key-show-aria = Tampilkan kunci API
settings-api-key-hide-aria = Sembunyikan kunci API
settings-btn-save-aria =
    .aria-label = { $state ->
        [saved] Tersimpan!
       *[save] Simpan pengaturan
    }
settings-save-error = Gagal menyimpan pengaturan. Silakan coba lagi.
settings-save-partial = Sebagian pengaturan gagal disimpan. Coba lagi.
settings-load-failed = Gagal memuat pengaturan
settings-retry = Coba Lagi
settings-sync-not-configured = Sinkronisasi belum dikonfigurasi. Masukkan URL server dan aktifkan sinkronisasi.
# Pil sinkronisasi di bilah status: perangkat belum punya URL server sama
# sekali — celah konfigurasi, bukan gangguan jaringan. Sengaja bukan "Luring".
statusbar-sync-unconfigured-msg = { $name } · Belum dikonfigurasi
# Pil sinkronisasi di bilah status: URL dan kredensial SUDAH tersimpan, tetapi
# server menolak kredensial itu. Sengaja berbeda dari kedua tetangganya —
# bukan "Belum dikonfigurasi" (konfigurasinya ada) dan bukan "Luring" (server
# menjawab). Perbaikannya dengan menautkan ulang terminal, bukan jaringan.
statusbar-sync-unauthorized-msg = { $name } · Kredensial ditolak
settings-sync-status-idle = Siap
settings-sync-status-ok = Terhubung
settings-sync-pending-count = { $count } tertunda
settings-sync-summary-pending = tertunda
settings-sync-summary-synced = tersinkron
settings-sync-summary-failed = gagal
settings-sync-summary-conflicts = konflik
settings-sync-plan-label = Paket
settings-sync-plan-free = Gratis
settings-sync-plan-pro = Pro
settings-sync-plan-upgrade-hint = Tingkatkan paket untuk sinkronisasi cloud
settings-sync-last-synced = Sinkronisasi terakhir { $time }
settings-sync-last-synced-never = Belum pernah tersinkron
settings-sync-oldest-pending = Tertunda terlama { $time }
settings-sync-oldest-pending-none = Antrean kosong
settings-sync-time-just-now = baru saja
settings-sync-time-minutes-ago = { $count } mnt lalu
settings-sync-time-hours-ago = { $count } jam lalu
settings-sync-time-days-ago = { $count } hari lalu
settings-sync-pull = Tarik dari Server
settings-sync-pulling = Menarik…
settings-sync-pull-empty = Server mengembalikan snapshot kosong
settings-sync-pull-result = Tarik terakhir: { $products } produk, { $tax_rates } tarif pajak, { $users } pengguna
appearance-primary-colour = Warna Utama
appearance-primary-colour-picker-aria =
    .aria-label = Pemilih warna utama
appearance-colour-hex-aria =
    .aria-label = Nilai hex warna
appearance-reset-colour-aria =
    .aria-label = Atur ulang warna ke default
appearance-reset-colour = Atur ulang ke default
appearance-follow-theme-aria = Mengikuti warna tema
    .aria-label = Mengikuti warna tema — pilih warna untuk mengganti
appearance-follow-theme = Mengikuti warna tema
appearance-logo = Logo Toko
appearance-logo-alt =
    .alt = Logo toko
appearance-choose-logo = Pilih Logo
appearance-choose-logo-aria =
    .aria-label = Pilih file logo
appearance-store-name = Nama Toko Tampilan
appearance-interface-zoom = Perbesaran Antarmuka
appearance-zoom-auto = Otomatis (Sesuaikan dengan layar)
appearance-zoom-100 = 100% (Default)
appearance-zoom-125 = 125%
appearance-zoom-150 = 150%
appearance-zoom-200 = 200%
appearance-branding = Merek
appearance-interface = Antarmuka
appearance-preview-heading = Pratinjau
appearance-store-name-fallback = kasir.mu
appearance-hw-accel = Akselerasi Perangkat Keras
appearance-hw-accel-aria =
    .aria-label = Aktifkan/nonaktifkan akselerasi perangkat keras
appearance-hw-accel-hint = Nonaktifkan jika animasi UI terasa lambat di perangkat rendah. Mulai ulang aplikasi agar perubahan diterapkan sepenuhnya.
appearance-preview = Pratinjau
appearance-reset-all-aria =
    .aria-label = Atur ulang semua ke default
appearance-reset-all = Atur ulang semua ke default
appearance-reset-all-confirm-title = Atur Ulang Tampilan
appearance-reset-all-confirm = Atur ulang semua pengaturan tampilan ke default? Tindakan ini tidak dapat dibatalkan.
appearance-reset-all-success = Pengaturan tampilan diatur ulang ke default
appearance-reset-all-failed = Gagal mengatur ulang pengaturan tampilan
appearance-save-aria =
    .aria-label = Simpan tampilan
appearance-save-success = Pengaturan tampilan berhasil disimpan
settings-appearance-logo-desktop-only = Memilih logo memerlukan aplikasi desktop. Warna dan nama toko masih dapat diubah di sini.
appearance-save-failed = Gagal menyimpan pengaturan tampilan

# ── Data Management ──
data-mgmt-title = Manajemen Data
data-mgmt-tabs-aria = Tindakan manajemen data
data-mgmt-tab-export = Ekspor
data-mgmt-tab-import = Impor
data-mgmt-tab-backup = Cadangan
data-mgmt-tab-restore = Pemulihan
data-mgmt-export-wizard-aria = Wizard ekspor
data-mgmt-export-title = Pilih data untuk diekspor
data-mgmt-export-types-aria = Tipe data untuk diekspor
data-mgmt-export-select-all = Pilih semua / tidak ada
data-mgmt-type-products = Produk
data-mgmt-type-products-desc = SKU, nama, harga, barcode, stok
data-mgmt-type-categories = Kategori
data-mgmt-type-categories-desc = ID kategori, nama, warna
data-mgmt-type-sales = Penjualan
data-mgmt-type-sales-desc = Header penjualan, item baris, pembayaran
data-mgmt-type-customers = Pelanggan
data-mgmt-type-customers-desc = Nama, email, telepon, poin loyalitas
data-mgmt-type-users = Pengguna
data-mgmt-type-users-desc = Nama pengguna, nama tampilan, peran (tanpa kata sandi)
data-mgmt-type-settings = Pengaturan
data-mgmt-type-settings-desc = Konfigurasi toko, nota, bendera fitur
data-mgmt-export-date-from = Dari
data-mgmt-export-date-to = Ke
data-mgmt-export-next = Berikutnya: Enkripsi
data-mgmt-export-exporting = Mengekspor…
data-mgmt-export-complete = Ekspor selesai
data-mgmt-export-done-text = Data diekspor ke:
data-mgmt-export-selected-types = Tipe yang dipilih:
data-mgmt-export-new-export = Ekspor baru
data-mgmt-encrypt-title = Atur kata sandi enkripsi
data-mgmt-encrypt-desc = File ekspor akan dienkripsi dengan AES-256-GCM. Pilih kata sandi yang kuat — Anda akan membutuhkannya untuk mengimpor data nanti.
data-mgmt-encrypt-password = Kata Sandi
data-mgmt-encrypt-password-placeholder = Minimal 8 karakter
data-mgmt-encrypt-confirm = Konfirmasi kata sandi
data-mgmt-encrypt-confirm-placeholder = Masukkan ulang kata sandi
data-mgmt-encrypt-back = Kembali
data-mgmt-encrypt-export = Ekspor
data-mgmt-import-wizard-aria = Wizard impor
data-mgmt-import-title = Pilih file cadangan
data-mgmt-import-desc = Pilih file .kasirpkg terenkripsi untuk diimpor. File harus dibuat oleh ekspor kasir.mu.
data-mgmt-import-browse = Cari file…
data-mgmt-import-preview-title = Pratinjau impor
data-mgmt-import-meta-file = File
data-mgmt-import-meta-store = Toko
data-mgmt-import-meta-version = Versi
data-mgmt-import-meta-created = Dibuat
data-mgmt-import-meta-contains = Berisi
data-mgmt-import-header-unauthenticated-title = Format paket lama — header tidak terautentikasi
data-mgmt-import-header-unauthenticated-desc = File ini dibuat sebelum header paket ditandatangani. Nama toko, versi aplikasi, waktu pembuatan, dan jenis data dapat dibaca, tetapi tidak terautentikasi sehingga perubahan ilegal pada bagian itu tidak dapat dideteksi. Impor tetap diizinkan; anggap keterangan di atas sebagai belum terverifikasi.
data-mgmt-import-password = Kata sandi dekripsi
data-mgmt-import-password-placeholder = Masukkan kata sandi ekspor
data-mgmt-import-cancel = Batal
data-mgmt-analyse-file = Analisis file
data-mgmt-import-start = Mulai impor
data-mgmt-import-confirm-title = Impor Data
data-mgmt-import-confirm-message = Mengimpor akan menimpa data saat ini dengan isi file cadangan. Tindakan ini tidak dapat dibatalkan. Lanjutkan?
data-mgmt-import-dry-run-complete = Mengimpor…
data-mgmt-import-dry-run-title = Isi paket ini
data-mgmt-import-package-rows = { $count } baris di paket ini.
data-mgmt-import-overwrite-note = Produk, kategori, pelanggan, pengguna, dan pengaturan dari paket menggantikan yang sudah ada di sini — produk dengan SKU yang sama memakai harga dan biaya dari paket. Penjualan yang sudah ada di toko ini tidak diubah.
data-mgmt-import-complete = Impor selesai
data-mgmt-import-done-text = Semua data berhasil diimpor.
data-mgmt-import-done-written = { $count } baris ditulis.
data-mgmt-import-done-sales-skipped = { $count } penjualan sudah ada di toko ini dan tidak diubah.
data-mgmt-import-new-import = Impor baru
data-mgmt-backup-status-aria = Status cadangan
data-mgmt-backup-title = Cadangan database
data-mgmt-backup-desc = Buat snapshot database online. Cadangan berjalan di latar belakang dan tidak mengganggu operasi POS.
data-mgmt-backup-label-last = Cadangan terakhir
data-mgmt-backup-never = Tidak Pernah
data-mgmt-backup-label-size = Ukuran
data-mgmt-backup-create = Buat cadangan sekarang
data-mgmt-backup-backing-up = Mencadangkan…
data-mgmt-restore-status-aria = Status pemulihan
data-mgmt-restore-title = Pulihkan dari cadangan
data-mgmt-restore-desc = Ganti database aktif dengan salah satu generasi cadangan yang tersimpan di sampingnya. Pemulihan dijalankan saat kasir.mu dijalankan berikutnya, sebelum apa pun membuka database.
data-mgmt-restore-loading = Membaca generasi cadangan…
data-mgmt-restore-empty = Tidak ada generasi cadangan yang ditemukan di samping database.
data-mgmt-restore-generation = Generasi { $number }
data-mgmt-restore-label-size = Ukuran
data-mgmt-restore-label-modified = Diubah
data-mgmt-restore-label-schema = Skema cadangan
data-mgmt-restore-schema-unknown = Tidak diketahui
data-mgmt-restore-verdict-acceptable = Dapat digunakan
data-mgmt-restore-verdict-older = Dapat digunakan, skema lebih lama
data-mgmt-restore-verdict-newer = Ditolak, skema lebih baru
data-mgmt-restore-verdict-corrupt = Ditolak, rusak
data-mgmt-restore-request = Pulihkan cadangan ini
data-mgmt-restore-confirm-title = Pulihkan dari cadangan ini?
data-mgmt-restore-confirm-desc = Untuk mengonfirmasi, ketik nama toko yang dibawa CADANGAN ini — bukan nama toko yang sedang Anda jalankan. Nama itu sengaja tidak ditampilkan di mana pun: mengetiknya adalah konfirmasi bahwa Anda memilih cadangan yang benar.
data-mgmt-restore-store-name-label = Nama toko dalam cadangan
data-mgmt-restore-store-name-placeholder = Ketik nama toko cadangan
data-mgmt-restore-submit = Minta pemulihan
data-mgmt-restore-cancel = Batal
data-mgmt-restore-next-boot = Pemulihan ini akan dijalankan saat kasir.mu dijalankan berikutnya. Anda tetap dapat memakai aplikasi sampai saat itu.
data-mgmt-restore-pending-aria = Pemulihan sudah tertunda
data-mgmt-restore-pending-title = Pemulihan sudah tertunda
data-mgmt-restore-pending-desc = Pemulihan telah diminta dan akan dijalankan saat kasir.mu dijalankan berikutnya. Meminta yang lain akan menggantikannya.
data-mgmt-restore-pending-requested = Diminta
data-mgmt-restore-pending-unreadable = Permintaan yang tertunda tidak dapat dibaca
data-mgmt-restore-cli-hint = Anda juga dapat memulihkan dari baris perintah: jalankan perintah restore CLI kasir.mu saat aplikasi tertutup.
data-mgmt-restore-tablet-unavailable = Memulihkan cadangan tidak tersedia di tablet. Buka basis data toko ini dari pemasangan kasir.mu di desktop untuk memulihkannya.
data-mgmt-toast-restore-success = Pemulihan diminta. Akan dijalankan saat kasir.mu dijalankan berikutnya.
data-mgmt-toast-restore-fail = Tidak dapat meminta pemulihan
data-mgmt-toast-restore-store-mismatch = Nama toko itu tidak cocok dengan cadangan
data-mgmt-toast-restore-refused = Permintaan pemulihan ditolak, jadi tidak ada yang akan dipulihkan
data-mgmt-toast-backup-success = Cadangan berhasil dibuat
data-mgmt-export-complete-aria = Ekspor selesai
data-mgmt-import-complete-aria = Impor selesai
data-mgmt-toast-backup-fail = Cadangan gagal
data-mgmt-toast-export-select-type = Pilih setidaknya satu tipe data untuk diekspor
data-mgmt-toast-export-password-length = Kata sandi minimal 8 karakter
data-mgmt-toast-export-password-match = Kata sandi tidak cocok
data-mgmt-toast-export-success = Ekspor selesai
data-mgmt-toast-export-fail = Ekspor gagal
data-mgmt-toast-import-enter-password = Masukkan kata sandi ekspor
data-mgmt-toast-import-no-file = Tidak ada file dipilih
data-mgmt-toast-import-success = Impor selesai
data-mgmt-toast-import-fail = Impor gagal
data-mgmt-toast-file-picker-fail = Gagal membuka pemilih file
data-mgmt-toast-backup-status-fail = Gagal memuat status cadangan

# ── Feature Toggles ──
feature-toggle-title = Alih Fitur
feature-toggle-subtitle = { $enabled } / { $total } aktif
feature-toggle-group-core = Inti
feature-toggle-group-payments = Pembayaran
feature-toggle-group-products = Produk
feature-toggle-group-staff = Staf
feature-toggle-group-hardware = Perangkat Keras
feature-toggle-group-business-rules = Aturan Bisnis
feature-toggle-group-restaurant = Restoran
feature-toggle-group-scaling = Skalabilitas
feature-toggle-group-reporting = Pelaporan
feature-toggle-group-advanced = Lanjutan
feature-toggle-error-load = Gagal memuat fitur
feature-toggle-error-toggle = Gagal mengubah status fitur
feature-toggle-enabled = Fitur diaktifkan
feature-toggle-disabled = Fitur dinonaktifkan
feature-toggle-auto-enabled = Dependensi otomatis: { $list }
feature-toggle-retry = Coba Lagi
feature-toggle-empty = Tidak ada fitur ditemukan.
feature-toggle-empty-search = Tidak ada fitur yang cocok dengan pencarian Anda.
feature-toggle-search-placeholder =
    .placeholder = Cari fitur…
feature-toggle-search-aria = Cari fitur
feature-toggle-search-clear-aria = Hapus pencarian
feature-toggle-bulk-enable = Aktifkan Semua
feature-toggle-bulk-disable = Nonaktifkan Semua
feature-toggle-bulk-enable-aria = Aktifkan semua fitur { $group }
feature-toggle-bulk-disable-aria = Nonaktifkan semua fitur { $group }
feature-toggle-bulk-enabled = Semua fitur { $group } diaktifkan
feature-toggle-bulk-disabled = Semua fitur { $group } dinonaktifkan
feature-toggle-requires = Memerlukan: { $deps }
feature-toggle-group-aria = Fitur { $group }
feature-toggle-toggle-aria = Aktifkan/nonaktifkan { $name }

# ── Data Management ──
data-mgmt-password-show-aria = Tampilkan kata sandi
data-mgmt-password-hide-aria = Sembunyikan kata sandi

# ── Sales History ──
category-colour-picker-aria = Pemilih warna
category-colour-swatch-aria =
    .aria-label = Contoh warna { $colour }
category-delete-aria =
    .aria-label = Hapus { $name }
category-delete-dialog-aria = Dialog hapus kategori
category-name-fallback = (tanpa nama)

# ── POS (remaining) ──

# ── Settings Tabs ──

# ── General Settings ──
# ── Receipt Settings ──

# ── Receipt Preview ──

# ── Decimal separator options ──

# ── Printer Settings ──

# ── Scanner Settings ──

# ── Credit Settings ──

# ── System Settings ──

# ── Sound & Language ──

# ── Quick Links ──

# ── Customer-Facing Display ──

# ── Section headings (sub-screens) ──

# ── Payment Gateways ──

# ── Tender Presets ──

# ── Cloud Sync ──
settings-sync-token-hint = Disimpan dengan aman di database — tidak pernah di localStorage
settings-sync-last = Sinkronisasi terakhir
settings-sync-pending = Perubahan tertunda
settings-sync-confirm-overwrite = Timpa data lokal dengan snapshot server?
settings-sync-confirm-pull-title = Tarik dari server?
settings-sync-pull-toast-success = { $products } produk, { $tax_rates } tarif pajak, { $users } pengguna ditarik dari server

# ── System & License ──
settings-app-version = kasir.mu Enterprise v{ $version }

# ── License Info Section ──
settings-section-license = Lisensi
settings-license-tier = Tingkat
settings-license-status-label = Status
settings-license-expires = Kedaluwarsa
settings-license-grace = Masa Tenggang Hingga
settings-license-max-stores = Maks Toko
settings-license-max-pos = Maks Instansi POS
settings-license-tenant-id = ID Tenant
settings-license-allowed-types = Tipe Ruang Kerja Diizinkan
settings-license-allowed-types-all = Semua
settings-license-not-activated = Tidak ada lisensi yang diaktifkan. Aktifkan lisensi untuk melihat detail di sini.
settings-license-activate = Aktifkan di dasbor web
settings-license-server-tier = Tingkat Server
settings-license-server-active = Server Aktif
settings-license-server-expires = Server Kedaluwarsa
settings-license-server-results = Hasil Pemeriksaan Lisensi
settings-license-unlimited = Tidak Terbatas
settings-license-yes = Ya
settings-license-no = Tidak
settings-license-status-active = Aktif
settings-license-tier-free = Gratis
settings-license-tier-pro = Pro
settings-license-tier-premium = Premium
settings-license-tier-enterprise = Enterprise
settings-license-ws-retail = Ritel
settings-license-ws-restaurant = Restoran
settings-license-ws-cafe = Kafe
settings-license-ws-kiosk = Kios
settings-license-ws-franchise = Waralaba
settings-license-ws-warehouse = Gudang
settings-license-server-status-retrieved = Status lisensi server berhasil diambil.
settings-license-server-check-failed = Pemeriksaan server gagal
settings-license-server-status = Status Server
settings-license-live-online = Aktif
settings-license-live-offline = Offline
settings-license-live-inactive = Nonaktif
settings-license-live-checking = Memeriksa…
settings-license-last-checked = Terakhir diperiksa: { $when }
settings-license-just-now = baru saja
settings-license-seconds-ago = { $seconds }d yang lalu
settings-license-minutes-ago = { $minutes }m yang lalu
settings-license-refresh = Muat Ulang
settings-license-refresh-aria = Muat ulang status lisensi
settings-license-poll-offline = Server tidak dapat dijangkau
settings-license-load-failed = Gagal memuat info lisensi
# C3.3: Pause/resume subscription
settings-license-subscription-actions = Langganan
settings-license-pause-subscription = Jeda langganan
settings-license-pause-aria = Jeda langganan selama 1 bulan
settings-license-pause-success = Langganan dijeda. Resume kapan saja.
settings-license-pause-failed = Gagal menjeda langganan
settings-license-paused-until = Dijeda hingga
settings-license-resume-subscription = Lanjutkan langganan
settings-license-resume-aria = Lanjutkan langganan yang dijeda
settings-license-resume-success = Langganan dilanjutkan!
settings-license-resume-failed = Gagal melanjutkan langganan
# ADR #58 §2.3: Pre-expiry re-authentication window
settings-license-reauth-banner-title = Pemeriksaan Perpanjangan Langganan Diperlukan
settings-license-reauth-banner-desc = Langganan Anda berakhir dalam { $days } hari. Hubungkan ke internet untuk melakukan autentikasi ulang dengan server lisensi.
settings-license-reauth-action = Verifikasi Online Sekarang

# ── Toast messages ──

# ── Updates ──
settings-field-language = Bahasa

# ── Field validation ──
settings-tax-id-pattern-hint = Hanya huruf, angka, garis, titik, dan garis miring, maks 20 karakter

# ── Email Report Settings ──
settings-section-email = Laporan Email
settings-email-description = Konfigurasi SMTP untuk menerima laporan email terjadwal.
settings-email-host = Host SMTP
settings-email-host-placeholder = smtp.example.com
settings-email-port = Port
settings-email-username = Nama Pengguna
settings-email-username-placeholder = Opsional
settings-email-password = Kata Sandi
settings-email-password-placeholder =
    .placeholder = Masukkan kata sandi
settings-email-password-show = Tampilkan kata sandi
settings-email-password-hide = Sembunyikan kata sandi
settings-email-from = Alamat Pengirim
settings-email-from-placeholder = reports@mystore.com
settings-email-use-tls = Gunakan STARTTLS
settings-email-save-btn = Simpan Pengaturan SMTP
settings-email-saved-btn = Tersimpan ✓
settings-email-loading = Memuat pengaturan email…
settings-email-saved = Pengaturan SMTP tersimpan
settings-email-save-error = Gagal menyimpan pengaturan SMTP
settings-email-host-required = Host SMTP harus diisi
settings-email-from-required = Alamat pengirim yang valid diperlukan
settings-email-test-btn = Kirim Laporan Uji Coba
settings-email-sending = Mengirim…
settings-email-test-tooltip = Mengirim laporan uji coba ke penerima pertama yang dikonfigurasi

# ── Email Report Schedule ──
settings-section-schedule = Jadwal Laporan
settings-schedule-loading = Memuat jadwal…
settings-schedule-description = Konfigurasi seberapa sering email laporan terjadwal dikirim.
settings-schedule-enabled = Aktifkan Laporan Terjadwal
settings-schedule-cadence = Frekuensi
settings-schedule-cadence-daily = Harian
settings-schedule-cadence-weekly = Mingguan (Senin)
settings-schedule-cadence-monthly = Bulanan (Tanggal 1)
settings-schedule-time = Waktu Kirim
settings-schedule-timezone = Zona Waktu
settings-schedule-timezone-placeholder = UTC
settings-schedule-lookback = Hari Mundur
settings-schedule-report-types = Jenis Laporan
settings-schedule-recipients = Penerima
settings-schedule-add-recipient = + Tambah Penerima
settings-schedule-save-btn = Simpan Jadwal
settings-email-schedule-saved = Jadwal laporan tersimpan

# ── Report type labels for schedule ──
settings-schedule-report-type-daily-revenue = Pendapatan Harian
settings-schedule-report-type-weekly-revenue = Pendapatan Mingguan
settings-schedule-report-type-monthly-revenue = Pendapatan Bulanan
settings-schedule-report-type-top-products = Produk Terlaris
settings-schedule-report-type-hourly-heatmap = Peta Panas Per Jam
settings-schedule-report-type-category-breakdown = Rincian Kategori
settings-schedule-report-type-low-stock-alerts = Peringatan Stok Rendah

# ── Schedule recipient aria labels ──
settings-schedule-recipient-aria = Penerima { $number }
settings-schedule-recipient-remove-aria = Hapus penerima { $number }
settings-schedule-recipient-add-aria = Tambah penerima

# ── Email test/schedule error fallbacks ──
settings-email-test-send-failed = Gagal mengirim email uji coba
settings-email-schedule-save-failed = Gagal menyimpan jadwal

# ── Workspace Cards (ADR #22 Phase 1) ──
workspace-pos-receipt-heading = Pengaturan Struk
workspace-pos-paper-width = Lebar Kertas
workspace-pos-show-currency = Tampilkan Mata Uang
workspace-pos-show-tax = Tampilkan Pajak
workspace-pos-tax-rounding = Pembulatan Pajak
workspace-pos-tax-rounding-halfup = Bulatkan Setengah ke Atas
workspace-pos-tax-rounding-truncate = Potong (Legacy)
workspace-pos-show-table = Tampilkan Nomor Meja
workspace-pos-footer = Footer Struk
workspace-pos-printer-heading = Printer
workspace-pos-printer-connection = Koneksi
workspace-pos-printer-ip = Alamat IP
workspace-pos-printer-bluetooth = Alamat Bluetooth (MAC)
workspace-pos-printer-paper-size = Ukuran Kertas
workspace-pos-hardware-actions = Tindakan Perangkat Keras
workspace-pos-test-print = Uji Cetak
workspace-pos-test-drawer = Uji Coba Laci Kas
workspace-pos-scanner-heading = Pemindai Barcode
workspace-pos-scanner-mode = Mode Input
workspace-pos-scanner-device = ID Perangkat
workspace-resto-table-heading = Manajemen Meja
workspace-resto-table-enable = Aktifkan Tata Letak Meja
workspace-resto-table-hint = Meja muncul di layar POS untuk pesanan dine-in
workspace-resto-courses-heading = Pengiriman Hidangan
workspace-resto-courses-enable = Aktifkan Pengiriman Hidangan
workspace-resto-courses-hint = Kirim hidangan pembuka, utama, dan penutup ke dapur secara berurutan
workspace-resto-kitchen-printer-heading = Printer Dapur
workspace-resto-kp-connection = Koneksi
workspace-resto-kp-disabled = Nonaktif
workspace-resto-kp-ip = IP Printer Dapur
workspace-kds-sla-heading = Eskalasi SLA
workspace-kds-sound = Suara Pesanan Baru
workspace-kds-yellow-threshold = Peringatan Kuning (mnt)
workspace-kds-red-threshold = Peringatan Merah (mnt)
workspace-kds-display-heading = Tampilan Tiket
workspace-kds-auto-ack = Konfirmasi Otomatis
workspace-kds-density = Kepadatan
workspace-inv-threshold-heading = Ambang Stok
workspace-inv-low-stock = Peringatan Stok Rendah Pada
workspace-inv-units = { $count } item
workspace-inv-threshold-hint = Peringatan saat stok di bawah jumlah ini
workspace-inv-deduction-heading = Aturan Pengurangan
workspace-inv-deduction-warehouse = Utamakan Gudang
workspace-inv-deduction-hint = Saat diaktifkan, stok dikurangi dari gudang sebelum rak toko
workspace-terminal-prefs-heading = Preferensi Terminal
workspace-terminal-sound = Volume Suara
workspace-terminal-dark-mode = Mode Gelap
workspace-terminal-scale-zero = Nolkan Otomatis Timbangan Saat Boot

# ── Store Info Card (ADR #22 Phase 2) ──
workspace-store-info-heading = Info Toko
workspace-store-info-name = Nama
workspace-store-info-address = Alamat
workspace-store-info-branch = Cabang
workspace-store-info-currency = Mata Uang
workspace-store-info-tax-id = NPWP

# ── Topology Editor (ADR #22 Phase 2) ──
workspace-type-selector-label = Tipe Workspace

# ── Phase 3 workspace nav items ──

# ── Workspace Settings Modal (ADR #22 Phase 4) ──
workspace-modal-title = Pengaturan Workspace
workspace-modal-admin-settings = Admin Settings ↗
workspace-modal-close-aria = Tutup pengaturan
workspace-modal-role-manager = Manajer
workspace-modal-role-staff = Staf
workspace-modal-role-auditor = Auditor

# ── 4f: Workspace card aria-labels ──
terminal-sound-volume-aria = Volume suara
workspace-kds-yellow-threshold-aria = Ambang batas eskalasi kuning dalam menit
workspace-kds-red-threshold-aria = Ambang batas eskalasi merah dalam menit

terminal-feature-group-sales = Penjualan
terminal-feature-group-payments = Pembayaran
terminal-feature-group-inventory-products = Inventaris & Produk
terminal-feature-group-hardware = Perangkat Keras
terminal-feature-group-staff-security = Staf & Keamanan
terminal-feature-group-system = Sistem

# Exit survey (§7 churn prevention)
exit-survey-title = Sebelum Anda jeda...
exit-survey-message = Bantu kami berkembang — apa alasan utama Anda menjeda langganan?
exit-survey-reason-price = Terlalu mahal
exit-survey-reason-features = Fitur tidak cukup
exit-survey-reason-competitor = Beralih ke kompetitor
exit-survey-reason-closed = Usaha ditutup
exit-survey-reason-break = Istirahat sementara
exit-survey-reason-other = Lainnya
exit-survey-other-placeholder = Ceritakan lebih lanjut...
exit-survey-cancel = Kembali
exit-survey-submit = Jeda langganan

# ── Add-on Marketplace (C4.3) ─────────────────────────────────────
addon-marketplace-title = Tambahan
addon-marketplace-subtitle = Perluas paket Anda dengan fitur tambahan
addon-marketplace-empty = Tidak ada tambahan yang tersedia untuk paket Anda saat ini.
addon-purchase-button = Tambah
addon-owned-badge = Aktif
addon-analytics-name = Analitik Lanjutan
addon-analytics-desc = Buka laporan penjualan detail, analisis tren, dan rentang tanggal kustom di paket Plus.
addon-support-name = Dukungan Prioritas
addon-support-desc = Dapatkan waktu respons lebih cepat dan dukungan khusus dari tim kasir.mu.
addon-storage-name = Penyimpanan Cloud Tambahan
addon-storage-desc = Tingkatkan kuota penyimpanan cloud sync untuk katalog produk yang lebih besar dan riwayat lebih panjang.
addon-hal-name = Driver HAL Kustom
addon-hal-desc = Muat dan gunakan driver abstraction layer hardware kustom untuk perangkat POS khusus.

// ── API Lokal (Pengaturan → API Lokal) ────────────────────────────
settings-section-local-api = API Lokal
settings-local-api-desktop-only = Server API Lokal berjalan di aplikasi desktop.
settings-nav-local-api = API Lokal
settings-local-api-intro = Jalankan skrip Anda sendiri ke mesin kasir ini melalui HTTP. Server hanya mendengarkan di komputer ini (127.0.0.1) dan mati secara default.
settings-local-api-enabled = Aktifkan API Lokal
settings-local-api-port = Port
settings-local-api-port-apply = Terapkan
settings-local-api-port-invalid = Port harus antara 1024 dan 65535.
settings-local-api-port-applied = Port diperbarui.
settings-local-api-port-failed = Gagal mengubah port.
settings-local-api-store = Toko yang dilayani
settings-local-api-store-primary = utama
settings-local-api-store-hint = Skrip hanya melihat data satu toko. Beralih akan merestart server dengan basis data toko terpilih.
settings-local-api-store-changed = Sekarang melayani toko terpilih.
settings-local-api-store-failed = Gagal beralih toko yang dilayani.
settings-local-api-start-failed = Gagal menjalankan server API lokal.
settings-local-api-toggle-failed = Gagal mengubah pengaturan API Lokal.
settings-local-api-stopped = API Lokal mati. Aktifkan untuk menjalankan server di komputer ini; skrip kemudian menggunakan URL dasar yang tampil di sini.
settings-local-api-token-label = Nama skrip
settings-local-api-token-label-placeholder =
    .placeholder = integrasi-saya
settings-local-api-generate = Buat Token
settings-local-api-token = Token API
settings-local-api-token-hint = Token berlaku paling lama 24 jam dan terbatas pada akses yang Anda pilih. Penulisan data master memerlukan cakupan tulis (misalnya sinkronisasi katalog), bukan kunci operator. Untuk integrasi yang lebih lama, buat kunci API di bawah.
settings-local-api-token-expires = Kedaluwarsa { $expires }
settings-local-api-copy-url = Salin URL
settings-local-api-copy-token = Salin
settings-local-api-url-copied = URL dasar disalin.
settings-local-api-token-copied = Token disalin.
settings-local-api-copy-failed = Gagal menyalin — pilih teksnya secara manual.
settings-local-api-mint-failed = Gagal membuat token.
settings-local-api-rotate = Ganti rahasia
settings-local-api-rotate-warning = Mengganti rahasia langsung membuat semua token tidak berlaku, mencabut SEMUA kunci API untuk setiap toko, dan mengubah kunci operator. Skrip memerlukan token baru dan kunci API baru.
settings-local-api-rotate-confirm = Konfirmasi penggantian
settings-local-api-rotate-cancel = Batal
settings-local-api-rotate-failed = Gagal mengganti rahasia penanda tangan.
settings-local-api-rotate-done-keys =
    { $count ->
        [one] Rahasia penanda tangan diganti. { $count } kunci API dicabut.
       *[other] Rahasia penanda tangan diganti. { $count } kunci API dicabut.
    }
settings-local-api-token-preset = Akses token
settings-local-api-token-full-access = Akses penuh
settings-local-api-token-full-access-warning = Akses penuh dapat membaca dan menulis semuanya di komputer ini. Utamakan preset terbatas atau kunci API kecuali benar-benar diperlukan.
settings-local-api-token-full-access-ack = Saya memahami token ini dapat membaca dan menulis semuanya di komputer ini.
settings-local-api-secret-shown-once = Salin rahasia ini sekarang — hanya ditampilkan sekali dan tidak dapat ditampilkan lagi.
settings-local-api-secret-dismiss = Tutup
settings-local-api-preset-accounting = Akuntansi
settings-local-api-preset-accounting-desc = Membaca penjualan termasuk referensi pelanggan, stok, dan laporan. Tidak dapat mengubah apa pun.
settings-local-api-preset-inventory-sync = Sinkronisasi inventaris
settings-local-api-preset-inventory-sync-desc = Membaca produk dan stok, serta menyesuaikan stok. Dapat mengubah stok; tidak dapat membaca penjualan.
settings-local-api-preset-catalog-sync = Sinkronisasi katalog
settings-local-api-preset-catalog-sync-desc = Membaca produk, kategori, dan data referensi; membuat produk dan mengunggah gambar produk. Tidak dapat membaca penjualan atau mengubah stok.
settings-local-api-preset-ecommerce-sync = Sinkronisasi e-commerce
settings-local-api-preset-ecommerce-sync-desc = Membaca produk dan stok, menyesuaikan stok, membuat produk, dan memperbarui status penjualan. Tidak dapat membaca penjualan.
settings-local-api-preset-dashboard = Dasbor
settings-local-api-preset-dashboard-desc = Membaca produk, stok, laporan, dan analitik. Tidak dapat mengubah apa pun.
settings-local-api-preset-audit = Audit
settings-local-api-preset-audit-desc = Membaca log audit dan laporan. Tidak dapat mengubah apa pun.
settings-local-api-preset-terminal = Terminal
settings-local-api-preset-terminal-desc = Membaca produk, kategori, data referensi, dan info paket, serta mengunggah gambar produk. Untuk terminal terpasang.
settings-local-api-keys-title = Kunci API
settings-local-api-keys-intro = Kunci bernama untuk integrasi. Setiap kunci berlaku untuk satu toko, dapat dicabut sendiri, dan rahasianya hanya ditampilkan sekali saat dibuat.
settings-local-api-keys-store = Kunci untuk { $store }
settings-local-api-keys-empty = Belum ada kunci API untuk toko ini.
settings-local-api-keys-load-failed = Gagal memuat kunci API.
settings-local-api-keys-name = Nama kunci
settings-local-api-keys-name-placeholder =
    .placeholder = ekspor-akuntansi
settings-local-api-keys-preset = Preset akses
settings-local-api-keys-preset-choose = Pilih preset…
settings-local-api-keys-expiry = Kedaluwarsa
settings-local-api-keys-expiry-90 = Setelah 90 hari
settings-local-api-keys-expiry-365 = Setelah 365 hari
settings-local-api-keys-expiry-never = Tidak pernah kedaluwarsa
settings-local-api-keys-expiry-never-warning = Kunci yang tidak pernah kedaluwarsa tetap berlaku sampai Anda mencabutnya. Utamakan masa berlaku kecuali integrasi tidak dapat diperbarui.
settings-local-api-keys-create = Buat kunci API
settings-local-api-keys-create-failed = Gagal membuat kunci API.
settings-local-api-keys-copy = Salin kunci
settings-local-api-keys-copied = Kunci API disalin.
settings-local-api-keys-revoke = Cabut
settings-local-api-keys-revoke-warning = Cabut kunci ini? Integrasi yang menggunakannya akan langsung berhenti bekerja.
settings-local-api-keys-revoke-confirm = Konfirmasi pencabutan
settings-local-api-keys-cancel = Batal
settings-local-api-keys-revoked = Dicabut
settings-local-api-keys-revoke-done = Kunci API dicabut.
settings-local-api-keys-revoke-failed = Gagal mencabut kunci API.
settings-local-api-keys-revoke-all = Cabut semua kunci
settings-local-api-keys-revoke-all-warning = Cabut setiap kunci API aktif untuk toko ini? Integrasi yang menggunakannya akan langsung berhenti bekerja.
settings-local-api-keys-revoke-all-confirm = Konfirmasi cabut semua
settings-local-api-keys-revoke-all-done =
    { $count ->
        [one] { $count } kunci API dicabut.
       *[other] { $count } kunci API dicabut.
    }
settings-local-api-keys-revoke-all-failed = Gagal mencabut semua kunci API.
settings-local-api-keys-created = Dibuat { $date }
settings-local-api-keys-expires = Kedaluwarsa { $date }
settings-local-api-keys-last-used = Terakhir digunakan { $date }
settings-local-api-lan-title = Akses LAN
settings-local-api-lan-intro = Izinkan integrasi di jaringan toko menjangkau kasir ini melalui TLS. Hanya kunci API bernama yang diterima di sini — token tidak pernah diterima di alamat LAN. Siapa pun di jaringan toko dapat menjangkau pintu masuk, jadi kunci API harus tetap rahasia. Klien memverifikasi kasir ini melalui sidik jari sertifikat di bawah. Ini terpisah dari server loopback di atas: keduanya dapat berjalan sendiri-sendiri. Jangan meneruskan port ini dari internet.
settings-local-api-lan-enabled = Aktifkan akses LAN
settings-local-api-lan-discovery-enabled = Umumkan di jaringan toko (penemuan)
settings-local-api-lan-discovery-hint = Hanya menyiarkan nama layanan dan awalan pendek sidik jari agar integrasi dapat menemukan kasir ini. Nama toko tidak pernah disiarkan, dan penemuan bukanlah autentikasi — klien tetap memerlukan kunci API bernama dan harus memverifikasi sidik jari lengkap. Ini terpisah dari akses LAN: pengumuman hanya berjalan selama akses LAN berjalan.
settings-local-api-lan-discovery-running = Penemuan sedang mengumumkan di jaringan toko.
settings-local-api-lan-discovery-not-advertising = Penemuan aktif tetapi tidak mengumumkan: pengumuman hanya berjalan selama akses LAN berjalan.
settings-local-api-lan-discovery-error = Penemuan tidak dapat mengumumkan: { $error }. Akses LAN sendiri tidak terpengaruh.
settings-local-api-lan-bind = Alamat LAN
settings-local-api-lan-bind-hint = Alamat IP privat mesin ini di jaringan toko. Akses LAN hanya mendengarkan di alamat ini, tidak pernah di semua antarmuka.
settings-local-api-lan-suggested = Alamat yang disarankan: { $bind }
settings-local-api-lan-use-suggested = Gunakan alamat yang disarankan
settings-local-api-lan-bind-required = Masukkan alamat LAN, atau konfirmasi alamat yang disarankan, sebelum mengaktifkan akses LAN.
settings-local-api-lan-port = Port LAN
settings-local-api-lan-save = Simpan pengaturan LAN
settings-local-api-lan-saved = Pengaturan LAN disimpan.
settings-local-api-lan-save-failed = Gagal menyimpan pengaturan LAN.
settings-local-api-lan-load-failed = Gagal memuat status LAN.
settings-local-api-lan-not-running = Akses LAN aktif tetapi tidak berjalan: { $error }
settings-local-api-lan-not-running-remedy = Jika mesin ini mendapat alamat baru dari router, perbarui alamat LAN di atas lalu simpan.
settings-local-api-lan-fingerprint = Sidik jari sertifikat
settings-local-api-lan-copy-fingerprint = Salin sidik jari
settings-local-api-lan-fingerprint-copied = Sidik jari disalin.
settings-local-api-lan-cert-expires = Sertifikat berakhir { $date }
settings-local-api-lan-expiry-warning-90 = Sertifikat LAN berakhir dalam 90 hari. Putar sertifikat segera; klien LAN harus memasangkan ulang dengan sidik jari atau PEM baru.
settings-local-api-lan-expiry-warning-30 = Sertifikat LAN berakhir dalam 30 hari. Putar sertifikat sekarang; klien LAN harus memasangkan ulang dengan sidik jari atau PEM baru.
settings-local-api-lan-expiry-expired = Sertifikat LAN telah berakhir, jadi akses LAN tidak akan mulai. Putar sertifikat untuk membuat yang baru; klien LAN harus memasangkan ulang.
settings-local-api-lan-identity-error = Sertifikat LAN tidak dapat dimuat: { $error }
settings-local-api-lan-identity-remedy = Putar sertifikat di bawah untuk membuat yang baru; klien LAN harus memasangkan ulang.
settings-local-api-lan-cert-export = Tampilkan sertifikat (PEM)
settings-local-api-lan-cert-copy = Salin PEM
settings-local-api-lan-cert-copied = PEM sertifikat disalin.
settings-local-api-lan-cert-download = Unduh PEM
settings-local-api-lan-cert-failed = Gagal mengekspor sertifikat LAN.
settings-local-api-lan-rotate = Putar sertifikat
settings-local-api-lan-rotate-warning = Memutar sertifikat membuat sertifikat baru. Setiap klien LAN harus memasangkan ulang dengan sidik jari atau PEM baru, atau koneksinya akan berhenti.
settings-local-api-lan-rotate-confirm = Konfirmasi putar sertifikat
settings-local-api-lan-rotate-cancel = Batal
settings-local-api-lan-rotate-done = Sertifikat LAN diputar.
settings-local-api-lan-rotate-failed = Gagal memutar sertifikat LAN.
settings-local-api-lan-tier-free = Akses LAN memerlukan paket berbayar; paket saat ini tidak mencakup akses LAN. Tingkatkan paket untuk mengaktifkan akses LAN.
settings-local-api-lan-tier-readonly = Paket Anda mencakup pembacaan LAN. Penulisan LAN memerlukan paket Pro atau lebih tinggi.
settings-local-api-lan-firewall-title = Jika klien tidak dapat terhubung
settings-local-api-lan-firewall-windows = Windows: izinkan aplikasi ini di jaringan privat saat prompt firewall muncul.
settings-local-api-lan-firewall-macos = macOS: izinkan akses Jaringan Lokal untuk aplikasi ini di pengaturan sistem.
settings-local-api-lan-firewall-linux = Linux: tidak ada prompt yang diharapkan; periksa firewall Anda mengizinkan port LAN.
settings-local-api-keys-never-used = Belum pernah digunakan
settings-local-api-webhooks-title = Webhook
settings-local-api-webhooks-intro = Kirim peristiwa penjualan, pengembalian dana, stok, dan produk ke server Anda sendiri saat terjadi. Tidak ada yang dikirim sampai Anda membuat endpoint, dan rahasia penandatanganan setiap endpoint hanya ditampilkan sekali.
settings-local-api-webhooks-store = Webhook untuk { $store }
settings-local-api-webhooks-empty = Belum ada endpoint webhook untuk toko ini.
settings-local-api-webhooks-load-failed = Tidak dapat memuat endpoint webhook.
settings-local-api-webhooks-tier-note = Webhook memerlukan paket Pro (hingga 5 endpoint aktif per toko) atau Premium/Enterprise (hingga 20). Pada paket yang lebih rendah, membuat atau mengaktifkan endpoint ditolak dan endpoint yang ada tetap dijeda, tidak pernah dihapus.
settings-local-api-webhooks-install-rotate-note = Memutar rahasia instalasi Local API tidak memutar rahasia webhook, menjeda endpoint, atau membatalkan pengiriman — rahasia webhook memiliki pemutarannya sendiri di bawah ini.
settings-local-api-webhooks-name = Nama endpoint
settings-local-api-webhooks-name-placeholder =
    .placeholder = sinkronisasi-akuntansi
settings-local-api-webhooks-url = URL tujuan
settings-local-api-webhooks-url-placeholder =
    .placeholder = https://example.com/hooks/kasirmu
settings-local-api-webhooks-class = Kelas tujuan
settings-local-api-webhooks-class-public = HTTPS publik
settings-local-api-webhooks-class-private = Jaringan privat (LAN)
settings-local-api-webhooks-class-private-warning = Tujuan privat dapat menggunakan HTTP biasa di jaringan lokal Anda: ringkasan peristiwa dan tanda tangan berjalan tanpa enkripsi dan siapa pun di jaringan itu dapat membaca atau memutarnya ulang. Utamakan HTTPS bila penerima mendukungnya.
settings-local-api-webhooks-consent = Membuat endpoint ini mengirim peristiwa yang dipilih ke tujuan di atas ({ $class }). Setiap peristiwa hanya membawa ringkasan minimal — id, status, total, jumlah stok, nama bidang yang berubah, mata uang, dan stempel waktu. Tidak ada identitas pelanggan, baris penjualan, atau referensi pembayaran yang dikirim.
settings-local-api-webhooks-events = Peristiwa
settings-local-api-webhooks-event-sale-completed = Penjualan selesai (sale.completed)
settings-local-api-webhooks-event-sale-voided = Penjualan dibatalkan (sale.voided)
settings-local-api-webhooks-event-refund-created = Pengembalian dana dibuat (refund.created)
settings-local-api-webhooks-event-stock-changed = Stok berubah (stock.changed)
settings-local-api-webhooks-event-stock-low = Stok rendah (stock.low)
settings-local-api-webhooks-event-product-updated = Produk diperbarui (product.updated)
settings-local-api-webhooks-event-product-deleted = Produk dihapus (product.deleted)
settings-local-api-webhooks-create = Buat webhook
settings-local-api-webhooks-create-failed = Tidak dapat membuat endpoint webhook.
settings-local-api-webhooks-edit = Ubah
settings-local-api-webhooks-save = Simpan perubahan
settings-local-api-webhooks-cancel = Batal
settings-local-api-webhooks-update-failed = Tidak dapat memperbarui endpoint webhook.
settings-local-api-webhooks-active = Aktif
settings-local-api-webhooks-paused = Dijeda
settings-local-api-webhooks-paused-http-410 = Dijeda — penerima menjawab 410 Gone, sehingga langganan ini dinonaktifkan. Perbaiki penerima, lalu aktifkan lagi.
settings-local-api-webhooks-paused-licence = Dijeda — lisensi telah berakhir melewati masa tenggangnya. Endpoint dijeda, tidak pernah dihapus; pengiriman dilanjutkan setelah perpanjangan untuk peristiwa yang masih dalam jendela coba lagi.
settings-local-api-webhooks-paused-tier = Dijeda — paket saat ini tidak mencakup endpoint ini. Endpoint tetap disimpan, tidak dihapus; tingkatkan paket atau nonaktifkan endpoint lain, lalu aktifkan.
settings-local-api-webhooks-paused-reason = Dijeda ({ $reason })
settings-local-api-webhooks-enable = Aktifkan
settings-local-api-webhooks-disable = Nonaktifkan
settings-local-api-webhooks-active-failed = Tidak dapat mengubah status endpoint webhook.
settings-local-api-webhooks-last-success = Keberhasilan terakhir { $date }
settings-local-api-webhooks-last-failure = Kegagalan terakhir { $date }
settings-local-api-webhooks-never = tidak pernah
settings-local-api-webhooks-dead-letters = { $count } dead letter berturut-turut
settings-local-api-webhooks-rotate = Putar rahasia
settings-local-api-webhooks-rotate-warning = Memutar rahasia mengganti rahasia penandatanganan segera tanpa masa tenggang: penerima harus diperbarui dengan rahasia baru atau setiap pengiriman akan gagal pemeriksaan tanda tangan.
settings-local-api-webhooks-rotate-confirm = Konfirmasi putar
settings-local-api-webhooks-rotate-failed = Tidak dapat memutar rahasia webhook.
settings-local-api-webhooks-delete = Hapus
settings-local-api-webhooks-delete-warning = Hapus endpoint ini? Pengiriman yang tertunda untuk endpoint ini akan berhenti dan tidak dapat dilanjutkan.
settings-local-api-webhooks-delete-confirm = Konfirmasi hapus
settings-local-api-webhooks-delete-done = Endpoint webhook dihapus.
settings-local-api-webhooks-delete-failed = Tidak dapat menghapus endpoint webhook.
settings-local-api-webhooks-ping = Kirim ping uji
settings-local-api-webhooks-ping-delivered = Ping uji terkirim.
settings-local-api-webhooks-ping-not-delivered = Ping uji tidak terkirim ({ $reason }).
settings-local-api-webhooks-ping-failed = Tidak dapat mengirim ping uji.
settings-local-api-webhooks-secret = Rahasia penandatanganan webhook
settings-local-api-webhooks-copy = Salin rahasia
settings-local-api-webhooks-copied = Rahasia webhook disalin.
settings-local-api-webhooks-deliveries-title = Log pengiriman
settings-local-api-webhooks-deliveries-empty = Belum ada pengiriman.
settings-local-api-webhooks-deliveries-load-failed = Tidak dapat memuat log pengiriman.
settings-local-api-webhooks-deliveries-refresh = Muat ulang pengiriman
settings-local-api-webhooks-delivery-pending = Tertunda
settings-local-api-webhooks-delivery-delivering = Sedang dikirim
settings-local-api-webhooks-delivery-delivered = Terkirim
settings-local-api-webhooks-delivery-dead-letter = Dead letter
settings-local-api-webhooks-delivery-cancelled = Dibatalkan
settings-local-api-webhooks-delivery-attempts = { $count } percobaan
settings-local-api-webhooks-delivery-next-retry = Coba lagi berikutnya { $date }
settings-local-api-webhooks-delivery-error = Kesalahan terakhir: { $code }
settings-local-api-webhooks-requeue = Antrekan lagi
settings-local-api-webhooks-requeue-done = Pengiriman diantrekan lagi.
settings-local-api-webhooks-requeue-failed = Tidak dapat mengantrekan lagi pengiriman.

# Settings section scope badges (todo-global-saas-1.md §H)
settings-scope-organization = Organisasi
settings-scope-legal-entity = Badan Hukum
settings-scope-location = Lokasi
settings-scope-workspace = Ruang Kerja
settings-scope-terminal = Perangkat Terminal

# ── Konfigurasi regional (regional slice 3, layar Business Defaults) ──
settings-regional-title = Regional
settings-regional-subtitle = Fakta pasar yang dijawab lokasi ini untuk nota dan laporan. Kolom kosong mewarisi dari badan hukum atau default organisasi.
settings-regional-locale = Locale (BCP-47)
settings-regional-locale-placeholder = mis. id-ID — kosongkan untuk mewarisi
settings-regional-currency = Mata uang (ISO-4217)
settings-regional-currency-placeholder = mis. IDR — kosongkan untuk mewarisi
settings-regional-currency-inherit = Warisi (tingkat di atas)
settings-regional-timezone = Zona waktu
settings-regional-timezone-inherit = Warisi (tingkat di atas)
settings-regional-timezone-utc = UTC (sentinel lama)
settings-regional-timezone-legacy = nilai lama
settings-regional-country = Anchor pasar (ISO-3166)
settings-regional-country-placeholder = mis. ID — kosongkan untuk tidak mengubah entitas
settings-regional-country-hint = Diresolusikan melalui badan hukum lokasi.
settings-regional-save = Simpan default regional
settings-regional-saving = Menyimpan…
settings-regional-saved = Default regional tersimpan.
settings-regional-error-save = Tidak dapat menyimpan default regional.
settings-regional-error-load = Tidak dapat memuat default regional.
settings-regional-no-location = Belum ada lokasi untuk dikonfigurasi.
settings-regional-scope-location = Diatur di lokasi ini
settings-regional-scope-legal-entity = Diwarisi dari badan hukum
settings-regional-scope-organization = Default organisasi
settings-regional-scope-built-in = Default bawaan

# ── Metode pembayaran lokal (regional slice 6, layar Business Defaults) ──
settings-localpay-title = Metode pembayaran lokal
settings-localpay-subtitle = Jalur pembayaran yang tersedia di pasar dan lokasi ini.
settings-localpay-code-placeholder = kode jalur, mis. qris
settings-localpay-code-required = Kode metode pembayaran wajib diisi
settings-localpay-code-label = Kode jalur
settings-localpay-label-placeholder = label tampilan, mis. QRIS
settings-localpay-label-label = Label tampilan
settings-localpay-add = Tambah jalur
settings-localpay-save = Simpan metode pembayaran
settings-localpay-saving = Menyimpan…
settings-localpay-saved = Metode pembayaran tersimpan.
settings-localpay-static-qr-label = Muatan QR statis (string EMVCo)
settings-localpay-error-save = Tidak dapat menyimpan metode pembayaran.
settings-localpay-error-load = Tidak dapat memuat metode pembayaran.
settings-localpay-no-location = Belum ada lokasi untuk dikonfigurasi.
settings-localpay-empty-list = Belum ada jalur yang dicatat — tambahkan yang ditawarkan lokasi ini.
settings-localpay-scope-location = Diatur di lokasi ini
settings-localpay-scope-legal-entity = Default pasar (badan hukum)
settings-localpay-qris-autoverify-title = Verifikasi Otomatis Notifikasi Bank (0% MDR)
settings-localpay-qris-autoverify-desc = Verifikasi pembayaran QRIS otomatis dari notifikasi aplikasi bank (BCA, Mandiri, BRI, Bank Jatim, GoPay, ShopeePay) tanpa potongan fee payment gateway.
settings-localpay-qris-status-active = Aktif & Memantau
settings-localpay-qris-status-inactive = Izin Notifikasi Diperlukan
settings-localpay-qris-status-desktop = Mode Desktop / Simulasi
settings-localpay-qris-enable-btn = Buka Pengaturan Izin Notifikasi Android
settings-localpay-qris-test-btn = Uji Notifikasi (Simulasi Rp 50.000)
settings-localpay-qris-test-success = Event simulasi pembayaran berhasil dikirim!

# ── Store credit (F24, Business Defaults screen) ────────────────────────
settings-credit-title = Kredit toko
settings-credit-subtitle = Apakah toko ini memberikan kredit, dan dengan ketentuan apa.
settings-credit-enabled = Tawarkan penjualan kredit
settings-credit-limit-label = Batas kredit
settings-credit-reminder-label = Interval pengingat (jam)
settings-credit-advisory = Batas ini hanya dicatat sebagai referensi Anda. Penjualan di atas batas ini belum diblokir.
settings-credit-save = Simpan pengaturan kredit
settings-credit-saving = Menyimpan…
settings-credit-saved = Pengaturan kredit tersimpan.
settings-credit-error-load = Gagal memuat pengaturan kredit.
settings-credit-error-save = Gagal menyimpan pengaturan kredit.
settings-credit-error-limit = Masukkan nominal batas yang valid.
settings-credit-error-reminder = Masukkan interval pengingat yang valid.
# CREDIT-CEILING-UNKNOWN-CURRENCY-01
settings-credit-limit-currency = Diisi dalam { $currency }
settings-credit-currency-unknown = Mata uang toko tidak dapat dibaca, jadi batas kredit tidak dapat diisi.
settings-credit-error-currency = Mata uang toko tidak dapat dibaca. Muat ulang sebelum mengatur batas kredit.

# ── Diagnostik (hasil ketersediaan fitur) ──
settings-diagnostics-title = Diagnostik
settings-diagnostics-intro = Mengapa setiap fitur tersedia atau terkunci untuk Anda saat ini — gerbang yang sama yang diterapkan aplikasi, dengan alasannya disebutkan. Hanya baca, bekerja offline.
settings-diagnostics-refresh = Segarkan
settings-diagnostics-load-failed = Tidak dapat memuat hasil pemeriksaan. Coba lagi.
settings-diagnostics-list-aria = Hasil pemeriksaan ketersediaan fitur
settings-diagnostics-status-available = Tersedia
settings-diagnostics-loading = …
settings-diagnostics-reason-server-policy = Diblokir kebijakan server
settings-diagnostics-reason-lifecycle = Langganan berakhir
settings-diagnostics-reason-tier = Tidak termasuk paket ini
settings-diagnostics-reason-quota = Kuota tercapai
settings-diagnostics-reason-role = Peran tidak memiliki izin
settings-diagnostics-reason-scope = Di luar cakupan lokasi
settings-diagnostics-feature-supports-qris = Pembayaran QRIS
settings-diagnostics-feature-supports-analytics = Analitik
settings-diagnostics-feature-supports-loyalty = Loyalitas
settings-diagnostics-feature-supports-daily-dashboard = Dasbor harian
settings-diagnostics-feature-supports-cloud-sync = Sinkronisasi awan
settings-diagnostics-feature-sales-history-days = Masa simpan riwayat penjualan
settings-diagnostics-feature-locations = Kuota lokasi
settings-diagnostics-feature-staff-users = Kuota akun staf
settings-diagnostics-feature-pos-instances = Kuota terminal POS
settings-diagnostics-feature-warehouses = Kuota titik stok gudang
settings-diagnostics-detail-tier = Paket: { $tier }
settings-diagnostics-detail-state = Status: { $state }
settings-diagnostics-detail-quota = Pemakaian: { $usage } / { $limit }
settings-diagnostics-detail-permission = Izin: { $permission }
settings-diagnostics-detail-scope-covered = Mencakup lokasi ini
settings-diagnostics-detail-scope-not-covered = Tidak mencakup lokasi ini
settings-diagnostics-detail-expires = Kedaluwarsa: { $expiresAt }
settings-diagnostics-detail-grace = Tenggang hingga: { $graceUntil }
settings-diagnostics-deployment-version = Versi aplikasi: { $version }
settings-diagnostics-deployment-unknown = Tidak dapat membaca versi aplikasi.

# ── Format struk (receipt-format axis, layar Business Defaults) ──
settings-rcptfmt-title = Format struk
settings-rcptfmt-subtitle = Bagaimana struk dicetak di lokasi ini.
settings-rcptfmt-content-label = Konten wajib
settings-rcptfmt-content-none = Belum ada konten pasar yang dikonfigurasi.
settings-rcptfmt-paper-width = Lebar kertas (mm, 20–120)
settings-rcptfmt-margin-top = Margin atas (mm)
settings-rcptfmt-margin-bottom = Margin bawah (mm)
settings-rcptfmt-show-table = Tampilkan nomor meja
settings-rcptfmt-show-logo = Cetak logo toko
settings-rcptfmt-save = Simpan format struk
settings-rcptfmt-saving = Menyimpan…
settings-rcptfmt-saved = Format struk tersimpan.
settings-rcptfmt-error-save = Tidak dapat menyimpan format struk.
settings-rcptfmt-error-load = Tidak dapat memuat format struk.
settings-rcptfmt-no-location = Belum ada lokasi untuk dikonfigurasi.
settings-rcptfmt-source-legal-entity = Wajib pasar (badan hukum)
settings-rcptfmt-source-terminal = Diatur di terminal ini
settings-rcptfmt-source-workspace = Diatur di lokasi ini
settings-rcptfmt-source-legacy = Diwarisi dari default toko
settings-rcptfmt-source-unset = Belum dikonfigurasi
settings-rcptfmt-element-store_name = Nama toko
settings-rcptfmt-element-store_address = Alamat toko
settings-rcptfmt-element-tax_id = NPWP
settings-rcptfmt-element-date = Tanggal
settings-rcptfmt-element-receipt_number = Nomor struk
settings-rcptfmt-element-items = Item
settings-rcptfmt-element-subtotal = Subtotal
settings-rcptfmt-element-tax = Pajak
settings-rcptfmt-element-total = Total
settings-rcptfmt-element-payments = Pembayaran
# W2-C: editor konten wajib (set_receipt_content_for_entity)
settings-rcptfmt-footer-text = Teks footer
settings-rcptfmt-show-tax = Cetak baris pajak
settings-rcptfmt-show-currency = Awalan simbol mata uang
settings-rcptfmt-decimal-separator = Pemisah desimal
settings-rcptfmt-sep-dot = Titik (1.234,56)
settings-rcptfmt-sep-comma = Koma (1.234,56)
settings-rcptfmt-sep-none = Tanpa
settings-rcptfmt-required-fields = Elemen wajib pasar
settings-rcptfmt-content-save = Simpan konten wajib
settings-rcptfmt-content-saving = Menyimpan…
settings-rcptfmt-content-saved = Konten wajib tersimpan.
settings-rcptfmt-content-error-save = Tidak dapat menyimpan konten wajib.
settings-rcptfmt-content-note = Ditulis pada lapisan wajib pasar (badan hukum) — berlaku untuk semua lokasi badan hukum ini.

# ── Penomoran resmi (W2-B, sumbu penomoran regional) ──
settings-fiscalnum-title = Penomoran resmi
settings-fiscalnum-subtitle = Deret nomor yang dipakai tiap badan hukum menerbitkan dokumen resminya.
settings-fiscalnum-label-entity = Badan hukum
settings-fiscalnum-label-kind = Jenis dokumen
settings-fiscalnum-kind-receipt = Struk
settings-fiscalnum-kind-invoice = Faktur
settings-fiscalnum-label-prefix = Awalan
settings-fiscalnum-label-padding = Digit nol di depan
settings-fiscalnum-label-period = Reset
settings-fiscalnum-period-never = Tidak pernah
settings-fiscalnum-period-daily = Harian
settings-fiscalnum-period-monthly = Bulanan
settings-fiscalnum-period-yearly = Tahunan
settings-fiscalnum-current-value = Nomor terakhir terbit: { $value }
settings-fiscalnum-current-value-note = Mengubah awalan, digit nol, atau periode tidak pernah mereset penghitung ini.
settings-fiscalnum-unset = Pasangan ini belum punya deret — menyimpan akan memulainya dari nol.
settings-fiscalnum-no-entity = Belum ada badan hukum untuk menomori dokumen.
settings-fiscalnum-save = Simpan deret
settings-fiscalnum-saved = Deret tersimpan
settings-fiscalnum-error-load = Gagal membaca deret nomor.
settings-fiscalnum-error-save = Gagal menyimpan deret nomor.
settings-fiscalnum-overview-title = Semua deret terdaftar
settings-fiscalnum-overview-empty = Belum ada deret terdaftar — simpan satu di atas untuk melihatnya di sini.
settings-fiscalnum-overview-col-entity = Badan hukum
settings-fiscalnum-overview-col-kind = Jenis dokumen
settings-fiscalnum-overview-col-prefix = Awalan
settings-fiscalnum-overview-col-current = Nomor terakhir
settings-fiscalnum-overview-col-updated = Diperbarui

# EDC Terminals Settings
settings-edc-title = Terminal Kartu EDC
settings-edc-description = Konfigurasikan terminal pembayaran EDC fisik untuk pemrosesan kartu.
settings-edc-add = Tambah Terminal EDC
settings-edc-edit = Edit Terminal EDC
settings-edc-delete = Hapus
settings-edc-test = Uji Koneksi
settings-edc-testing = Menguji…
settings-edc-empty = Belum ada terminal kartu EDC yang dikonfigurasi.
settings-edc-err-name-required = Nama terminal wajib diisi
settings-edc-err-address-required = Alamat / port perangkat wajib diisi
settings-edc-status-ready = Siap
settings-edc-status-busy = Sibuk
settings-edc-status-offline = Terputus
settings-edc-status-error = Galat
settings-edc-field-name = Nama Terminal
settings-edc-field-connection = Tipe Koneksi
settings-edc-field-transport = Protokol Transport
settings-edc-field-address = Alamat Perangkat / Port
settings-edc-field-vendor = Vendor Perangkat
settings-edc-field-model = Model Terminal
settings-edc-name-placeholder =
    .placeholder = mis. BCA Counter 1
settings-edc-address-wired-placeholder =
    .placeholder = COM3 atau /dev/ttyUSB0
settings-edc-address-wireless-placeholder =
    .placeholder = 192.168.1.188:9000 atau alamat MAC
settings-edc-vendor-placeholder =
    .placeholder = mis. ingenico, verifone, pax
settings-edc-model-placeholder =
    .placeholder = mis. iPP320, A920
settings-edc-field-active = Aktif untuk Pembayaran
settings-edc-conn-wired = Kabel (Wired)
settings-edc-conn-wireless = Nirkabel (Wireless)
settings-edc-default-select = Terminal EDC Standar Kasir Ini
# Round 210: sisa literal pada render EdcTerminalsCard. "Register Default"
# di :323 adalah frasa yang sama dengan kunci ini, dikurangi kata-kata
# "Terminal EDC" — lencana dan tombolnya tidak pernah dibedakan, jadi lencana
# kini punya kunci sendiri alih-alih memakai ulang kunci ini dengan teks lain.
settings-edc-default-badge = Standar Kasir Ini
settings-edc-set-default = Jadikan Standar
settings-edc-loading = Memuat…
settings-edc-save = Simpan Terminal
settings-edc-saving = Menyimpan…
settings-edc-toggle = Alih
settings-edc-detail-address = Alamat:
settings-edc-detail-vendor = Vendor:
settings-edc-detail-model = Model:
settings-edc-default-auto = Otomatis (Pertama Dibuat)
settings-edc-saved = Terminal EDC berhasil disimpan.
settings-edc-deleted = Terminal EDC berhasil dihapus.
settings-edc-load-failed = Gagal memuat terminal EDC
settings-edc-status-failed = Gagal membaca status terminal
settings-edc-delete-failed = Gagal menghapus terminal
settings-edc-delete-confirm = Apakah Anda yakin ingin menghapus terminal EDC ini?

# Panel Konflik Sinkronisasi Terkarantina (Dead-letter recovery)
sync-conflicts-panel-title = Konflik Sinkronisasi Terkarantina
sync-conflicts-panel-empty = Tidak ada konflik gagal permanen (dead-letter).
sync-conflicts-panel-table-aria = Tabel konflik terkarantina
sync-conflicts-col-action = Aksi
sync-conflicts-col-attempts = Percobaan
sync-conflicts-col-error = Kesalahan Terakhir
sync-conflicts-col-actions = Aksi
sync-conflicts-retry = Coba Lagi
sync-conflicts-retrying = Mencoba lagi…
sync-conflicts-retry-aria = Coba sinkronisasi ulang item { $id }
sync-conflicts-requeue-all = Coba Lagi Semua
sync-conflicts-requeueing-all = Mencoba lagi ({ $current }/{ $total })…
sync-conflicts-requeue-all-aria = Coba lagi semua konflik sinkronisasi terkarantina
# Round 220. Panel ini dulu menampilkan String(e) ke role="alert", sehingga penolakan
# IPC mentah sampai ke operator. Kasus massal bahkan BERHENTI pada penolakan
# pertama — padahal penolakan itu normal: requeue_remote_failure mengembalikan
# CoreError::NotFound untuk item yang sudah tidak dead-lettered (remote.rs:192-195),
# yang persis terjadi bila item itu baru saja diantrekan dari tombol barisnya.
sync-conflicts-load-failed = Gagal memuat konflik terkarantina
sync-conflicts-requeue-failed = Konflik ini gagal diantrekan ulang
sync-conflicts-requeue-partial = Sebagian konflik gagal diantrekan ulang
sync-conflicts-payload-inspect = Periksa
sync-conflicts-payload-hide = Sembunyikan
sync-conflicts-payload-inspect-aria = Periksa payload untuk item { $id }
sync-conflicts-payload-hide-aria = Sembunyikan payload untuk item { $id }
sync-conflicts-payload-copy = Salin JSON
sync-conflicts-payload-copied = Tersalin!
sync-conflicts-badge-aria = { $count } konflik sinkronisasi terkarantina

# Android In-App Self-Updater
settings-updater-title = Pembaruan Aplikasi
receipts-drawer-kick-failed = Tidak dapat membuka laci kas. Periksa perangkat.
settings-pos-hardware-failed = Tindakan perangkat keras gagal. Periksa perangkat dan coba lagi.
settings-updater-check-failed = Tidak dapat memeriksa pembaruan. Coba lagi.
settings-updater-download-failed = Tidak dapat mengunduh pembaruan. Coba lagi.
settings-updater-install-failed = Tidak dapat memasang pembaruan. Coba lagi.
settings-updater-retry-btn = Coba Lagi
settings-updater-subtitle = Periksa dan pasang pembaruan sistem POS Android dengan aman.
settings-updater-current-version = Versi Saat Ini: { $version }
settings-updater-latest-version = Versi Tersedia: v{ $version }
settings-updater-check-btn = Periksa Pembaruan
settings-updater-checking = Memeriksa pembaruan…
settings-updater-up-to-date = Aplikasi Anda sudah versi terbaru.
settings-updater-available-banner = Versi baru tersedia untuk perangkat Anda!
settings-updater-download-btn = Unduh Pembaruan ({ $size })
settings-updater-install-btn = Pasang Pembaruan Sekarang
settings-updater-ready-banner = Siap memasang pembaruan (v{ $version }).
settings-updater-installer-open = Pemasar Android sudah terbuka. Konfirmasi pembaruan di sana; layar ini akan terbuka lagi saat versi baru berjalan.
settings-updater-installer-unavailable = Pemasar paket Android tidak terbuka. Pasang pembaruan yang sudah diunduh lewat pengelola berkas, atau pastikan aplikasi ini diizinkan memasang aplikasi tak dikenal.
settings-updater-installer-retry = Coba pemasang lagi
settings-updater-permission-btn = Izinkan Pemasangan Paket
settings-updater-permission-note = Android memerlukan izin untuk memasang paket dari aplikasi ini.
settings-updater-progress = Mengunduh: { $percent }% ({ $speed } MB/s)
settings-updater-eta = Perkiraan sisa waktu: { $eta } detik
settings-updater-backup-creating = Membuat cadangan database sebelum pembaruan…
settings-updater-error-prefix = Kesalahan pembaruan: { $error }
settings-updater-offline-warning-title = Transaksi Belum Tersinkronisasi Terdeteksi
settings-updater-offline-warning-body = Anda memiliki { $count } transaksi yang belum tersinkronisasi di antrean offline. Harap sinkronkan ke cloud sebelum memperbarui untuk mencegah potensi kehilangan data.
settings-updater-offline-sync-now = Sinkronkan Sekarang
settings-updater-offline-ignore-proceed = Tetap Lanjutkan
settings-updater-cancel = Batal
settings-updater-android-only = Pembaruan dalam aplikasi hanya tersedia untuk Android.
settings-desktop-updater-title = Pembaruan Aplikasi
settings-desktop-updater-subtitle = Periksa apakah versi ini terbaru dan pasang rilis baru di tempat. Cadangan basis data dibuat sebelum apa pun diganti.
settings-desktop-updater-current-version = Versi saat ini: { $version }
settings-desktop-updater-available-version = Tersedia: v{ $version }
settings-desktop-updater-below-minimum = Rilis ini memerlukan v{ $minimum } atau lebih baru, sehingga tidak dapat dipasang dari versi ini. Unduh versi terbaru dari situs web dan pasang.
settings-desktop-updater-checking = Memeriksa pembaruan…
settings-desktop-updater-up-to-date = Versi ini adalah rilis terbaru. Aplikasi juga memeriksa sendiri saat mulai.
settings-desktop-updater-unknown = Tidak dapat menghubungi server pembaruan. Status pembaruan versi ini tidak diketahui.
settings-desktop-updater-installed = Pembaruan sudah terpasang. Tutup dan buka kembali aplikasi untuk menjalankan versi baru.
settings-desktop-updater-check-again = Periksa lagi
settings-desktop-updater-install = Pasang pembaruan
settings-desktop-updater-installing = Memasang…
settings-desktop-updater-downloading = Mengunduh… { $percent }%
settings-desktop-updater-backing-up = Mencadangkan…
settings-desktop-updater-retry = Coba lagi
settings-desktop-updater-error = Pembaruan tidak terpasang: { $error }
settings-desktop-updater-download-website = Buka halaman unduhan
settings-updater-below-minimum-banner = Versi ini tidak lagi didukung. Pasang pembaruan di bawah untuk tetap terkini.
settings-updater-no-device-build = Versi baru sudah tersedia, tetapi belum ada versi untuk perangkat ini. Unduh versi terbaru dari situs web dan pasang menimpa aplikasi ini.
settings-updater-below-minimum-reinstall = Versi ini tidak lagi didukung. Unduh versi terbaru dari situs web dan pasang menimpa aplikasi ini.
settings-updater-download-website-btn = Buka halaman unduhan



# Round 212 - sisa literal di seluruh permukaan pengaturan, ditambah tombol
# segarkan pada footer staf.
staff-refresh-aria = Segarkan data staf
sync-conflicts-payload-title = Muatan JSON
update-notes-title = Catatan Perubahan
data-mgmt-restore-unreadable = Gagal membaca generasi cadangan di samping basis data.
terminal-hardware-error-save-profile = Gagal menyimpan profil perangkat keras

# Wave 7 - LAN terminal pin enrolment (Settings -> Devices & Connectivity).
settings-section-lan-peers = Terminal LAN
settings-lan-peers-intro = Terminal yang terhubung dengan kata sandi toko tetapi belum dipin menunggu persetujuan Anda di sini.
settings-lan-peers-warning = Pin yang disetujui berlaku pada saat aplikasi desktop berikutnya dimulai. Menyetujui terminal pertama menutup pendaftaran terminal lain pada saat mulai ulang tersebut — terminal lain harus disetujui di sini sebelum dapat terhubung.
settings-lan-peers-empty = Tidak ada terminal yang menunggu persetujuan.
settings-lan-peers-approve = Setujui
settings-lan-peers-reject = Tolak
settings-lan-peers-approved = Terminal disetujui. Pin berlaku pada saat aplikasi desktop berikutnya dimulai.
settings-lan-peers-rejected = Terminal ditolak.
settings-lan-peers-action-failed = Tidak dapat memperbarui terminal.
settings-lan-peers-load-failed = Tidak dapat memuat terminal yang menunggu.
settings-lan-peers-desktop-only = Terminal LAN dikelola di aplikasi desktop.
settings-lan-peers-first-seen = Pertama terlihat { $date }
settings-lan-peers-last-seen = Terakhir terlihat { $date }
# Buku Besar (Fase 8) — layar pengaturan.
settings-nav-general-ledger = Buku Besar
settings-ledger-intro = Isi bagan akun standar, lalu petakan setiap tujuan jurnal ke akun. Posting saat pembayaran aktif begitu ada pemetaan pendapatan yang aktif.
settings-ledger-chart-title = Bagan akun
settings-ledger-chart-hint = Pengisian bersifat idempoten: akun yang sudah ada tidak diubah.
settings-ledger-seed = Isi bagan standar
settings-ledger-seeded = { $count } akun dibuat.
settings-ledger-loading = Memuat…
settings-ledger-empty = Belum ada akun. Mengisi akan membuat bagan standar 16 akun.
settings-ledger-col-code = Kode
settings-ledger-col-name = Nama
settings-ledger-col-type = Kelas
settings-ledger-col-status = Status
settings-ledger-active = Aktif
settings-ledger-inactive = Nonaktif
settings-ledger-mappings-title = Pemetaan posting
settings-ledger-posting-on = Posting AKTIF untuk toko ini: penjualan selesai menulis jurnal berimbang.
settings-ledger-posting-off = Posting NONAKTIF: belum ada pemetaan pendapatan aktif, jadi pembayaran berjalan seperti biasa.
settings-ledger-mappings-empty = Belum ada pemetaan.
settings-ledger-col-purpose = Tujuan
settings-ledger-col-method = Metode bayar
settings-ledger-method-placeholder = mis. cash
settings-ledger-col-account = Akun
settings-ledger-col-actions = Tindakan
settings-ledger-purpose-revenue = Pendapatan
settings-ledger-purpose-returns = Retur
settings-ledger-purpose-tender = Pembayaran
settings-ledger-type-asset = Aset
settings-ledger-type-liability = Liabilitas
settings-ledger-type-equity = Ekuitas
settings-ledger-type-revenue = Pendapatan
settings-ledger-type-cogs = Harga pokok penjualan
settings-ledger-type-expense = Beban
settings-ledger-disable = Nonaktifkan
settings-ledger-enable = Aktifkan
settings-ledger-save-mapping = Simpan pemetaan
settings-ledger-mapping-saved = Pemetaan disimpan.
settings-ledger-trial-title = Neraca saldo
settings-ledger-trial-empty = Belum ada jurnal.
settings-ledger-col-debit = Debit
settings-ledger-col-credit = Kredit
settings-ledger-totals = Total
settings-ledger-balanced = Debit sama dengan kredit.
settings-ledger-unbalanced = Debit dan kredit berbeda — periksa jurnal.
settings-ledger-purpose-expense = Beban pengeluaran kas
settings-ledger-purpose-cash = Akun kas pengeluaran
settings-ledger-purpose-receivable = Akun kontrol piutang
settings-ledger-purpose-payable = Akun kontrol utang
settings-ledger-col-amount = Jumlah
settings-ledger-statements-title = Laporan keuangan
settings-ledger-period-start = Mulai periode
settings-ledger-period-end = Akhir periode
settings-ledger-as-of = Neraca per tanggal
settings-ledger-income-title = Laporan laba rugi
settings-ledger-income-empty = Belum ada posting pendapatan atau beban pada periode ini.
settings-ledger-revenue-total = Pendapatan
settings-ledger-cogs-total = Harga pokok penjualan
settings-ledger-expense-total = Beban
settings-ledger-net-income = Laba bersih
settings-ledger-balance-title = Neraca
settings-ledger-balance-empty = Belum ada posting aset, liabilitas, atau ekuitas.
settings-ledger-assets-total = Total aset
settings-ledger-liabilities-total = Total liabilitas
settings-ledger-equity-total = Total ekuitas
settings-ledger-liabilities-equity-total = Liabilitas, ekuitas, dan laba bersih
settings-ledger-balance-balanced = Aset sama dengan liabilitas ditambah ekuitas. Buku seimbang.
settings-ledger-balance-unbalanced = Aset tidak sama dengan liabilitas ditambah ekuitas — periksa jurnal.
settings-ledger-purpose-cogs = Harga pokok penjualan
settings-ledger-purpose-inventory = Persediaan
settings-ledger-purpose-tax = Utang pajak
settings-ledger-journals-title = Jurnal
settings-ledger-journals-hint = Jurnal bersifat tetap. Koreksi akan memposting jurnal pembalik dan jurnal asli tetap dapat dibaca.
settings-ledger-journals-empty = Belum ada jurnal yang diposting.
settings-ledger-col-date = Diposting
settings-ledger-col-source = Sumber
settings-ledger-col-description = Keterangan
settings-ledger-col-direction = Sisi
settings-ledger-inspect = Lihat
settings-ledger-inspect-journal = Lihat jurnal { $id }
settings-ledger-journal-lines-title = Baris jurnal
settings-ledger-debit = Debit
settings-ledger-credit = Kredit
settings-ledger-reverse-reason = Alasan (opsional)
settings-ledger-reverse = Posting pembalik
settings-ledger-reversed = Jurnal pembalik telah diposting.
settings-ledger-already-reversed = Jurnal ini sudah dibalik.
