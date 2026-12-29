-app-name = kasir.mu

save = Simpan
cancel = Batal
discard = Buang
delete = Hapus
edit = Ubah
close = Tutup
search = Cari
toggle = Alih
filter = Saring
confirm = Konfirmasi
back = Kembali
next = Lanjut
skip = Lewati
done = Selesai
loading = Memuat…
error-occurred = Terjadi kesalahan
retry = Coba lagi
dismiss = Tutup
no-results = Tidak ada hasil

# Petunjuk kemampuan. Muncul saat suatu fitur memerlukan aplikasi sungguhan:
# pemilih berkas memakai `@tauri-apps/plugin-dialog`, yang tidak dapat dijangkau
# pratinjau peramban.
image-pick-app-only = Memilih foto memerlukan aplikasi kasir.mu
print = Cetak
export = Ekspor
download = Unduh

nav-pos = Terminal POS
app-sidebar-subtitle = Point of Sale
nav-dashboard = Dasbor
nav-sales = Riwayat Penjualan
nav-products = Produk
nav-categories = Kategori
nav-staff = Staf
nav-roles = Peran
nav-customers = Pelanggan
nav-inventory = Stok
nav-general = Umum
nav-settings = Pengaturan
nav-topology = Topologi
nav-reports = Laporan
nav-design = Sistem Desain
nav-orders = Pesanan

error-boundary-title = Terjadi kesalahan
error-boundary-retry = Coba Lagi

# Shell layout (ADR-0001, tier T3). The shell renders the portrait prompt for a
# page registering layout="landscape-locked"; keep the value in step with the
# child text in AppShell/TabletAppShell (the English fallback).
layout-rotate-to-landscape = Putar perangkat Anda ke lanskap untuk tata letak lengkap.

# Status Bar
# Sync connection status
# License status (login screen)
# P1-3: Tooltip for conflict count badge in StatusBar
statusbar-conflict-count = { $count } konflik sinkronisasi terselesaikan
# SYNC-12: StatusBar visible labels + ARIA (localized at the render boundary)
statusbar-app-status-aria = Status aplikasi
statusbar-version = v0.0.44
statusbar-sync-name = Sinkronisasi
statusbar-gateway-name = Stripe
statusbar-license = Lisensi Proprietary
# Unified status area (activation screen): auth / sync / version icons
statusbar-group-aria = Status koneksi dan versi
statusbar-version-label = Versi
statusbar-checking-msg = { $name } · Memeriksa…
statusbar-offline-msg = { $name } · Luring
statusbar-latency-msg = { $name } · { $ms }ms
# Server tetap menjawab dan menyebut subsistem yang rusak. Beda dari "Luring":
# layanan yang terganggu masih melayani, jadi pesan ini tidak boleh terbaca
# sebagai mati. $cause adalah label subsistem dari server (mis. "database").
statusbar-degraded-msg = { $name } · Terganggu — { $cause }
statusbar-version-latest-msg = Versi terbaru
statusbar-version-unknown-msg = Status pembaruan tidak diketahui - pemeriksaan tidak menjawab
statusbar-version-update-msg = Pembaruan tersedia
statusbar-version-checking-again = Memeriksa pembaruan…
statusbar-version-install-in-progress = Pemasangan pembaruan sedang berlangsung. Coba periksa lagi setelah selesai.
statusbar-version-check-again-hint = Klik untuk memeriksa lagi
# Kontrak kesehatan layanan (saas-3): pill pembayaran + konektivitas perangkat
statusbar-payment-label = Pembayaran
statusbar-devices-label = Perangkat
statusbar-retry-queued = Mencoba ulang { $name }…
statusbar-payment-gateway-msg = { $name } · { $count } gateway aktif
statusbar-payment-unconfigured-msg = { $name } · Tidak ada gateway terkonfigurasi
statusbar-devices-count-msg = { $name } · { $count } perangkat

# POS Cart Line Items
shared-loading = Memuat…
ds-title = Sistem Desain

# Badge
badge-info = Info

# Toast
toast-success = Operasi berhasil
toast-error = Terjadi kesalahan
toast-warning = Silakan periksa input Anda
toast-info = Ini adalah pesan informasional
toast-dismiss-aria = Tutup notifikasi
toast-notifications-aria = Notifikasi
toast-show-detail = Tampilkan detail
toast-hide-detail = Sembunyikan detail
toast-copy = Salin
toast-copied = Disalin!
toast-copy-aria = Salin detail kesalahan
app-error-global-title = Kesalahan tidak terduga
modal-close-aria = Tutup dialog

# Empty state
empty-state-title = Belum ada apa pun di sini

# Error state
error-state-retry = Coba Lagi

# AppError user-safe copy (ERR-05/ERR-06 — output normalizer terketik)
app-error-generic = Terjadi kesalahan. Silakan coba lagi.
app-error-validation = Periksa kembali informasi yang Anda masukkan, lalu coba lagi.
app-error-permission = Anda tidak memiliki izin untuk melakukan ini.
app-error-session = Sesi Anda telah berakhir. Silakan masuk kembali.
app-error-conflict = Catatan ini diubah oleh orang lain. Segarkan dan coba lagi.
app-error-duplicate = Item atau kategori dengan nama atau kode ini sudah ada.
app-error-not-found = Item yang diminta tidak ditemukan.
app-error-offline = Anda tampaknya luring. Periksa koneksi Anda dan coba lagi.
app-error-hardware = Perangkat keras tidak merespons. Periksa perangkat dan coba lagi.
app-error-subscription = Tindakan ini tidak termasuk dalam paket Anda saat ini.
app-error-insufficient-storage = Ruang penyimpanan tidak cukup untuk pembaruan ini. Kosongkan ruang penyimpanan lalu coba lagi.
app-error-global = Terjadi hal yang tidak terduga. Jika ini terus berlanjut, mulai ulang aplikasi.

# Theme toggle
theme-toggle-label = Aktifkan/nonaktifkan tema
theme-toggle-aria =
    .aria-label = Beralih ke mode { $mode ->
        [dark] gelap
       *[light] terang
    }

# Language selector
language-selector-label = Bahasa
language-selector-select-aria = Pilih bahasa
locale-en = English
locale-id = Bahasa Indonesia

# Permission denied
permission-denied-title = Akses Ditolak
permission-denied-desc = { $action } memerlukan peran { $requiredRole }.
permission-denied-perm-desc = Anda tidak memiliki izin untuk mengakses { $action }.
permission-denied-perm-key = (izin yang diperlukan: { $permission })
permission-denied-current = Anda masuk sebagai { $displayName } ({ $roleName }).
permission-denied-go-back = Kembali

# Store switcher
store-switcher-select = Pilih Toko
store-switcher-current-aria = Toko saat ini: { $name }. Klik untuk mengganti.
store-switcher-list-aria = Toko
store-switcher-primary = · Utama

# Gateway status
gateway-status-online-aria = { $name } daring
gateway-status-offline-aria = { $name } luring

# Role badge
role-badge-logged-in-aria = Masuk sebagai { $displayName }, { $roleName }
role-badge-logout-aria = Keluar dari { $displayName }
role-badge-logout-title = Keluar

# Update banner
update-banner-title = Pembaruan tersedia
update-banner-new-version = Versi baru
update-banner-install = Pasang
update-banner-installing = Memasang…
update-banner-restart-title = Pembaruan terpasang:
update-banner-restart-desc = Tutup dan buka kembali aplikasi untuk menjalankan versi baru.
update-banner-install-aria = Unduh dan pasang pembaruan
update-banner-installing-aria = Memasang pembaruan…
update-banner-downloading = Mengunduh… { $percent }%
update-banner-retry = Coba lagi pembaruan
update-banner-retry-aria = Coba lagi mengunduh dan memasang pembaruan
update-banner-dismiss-aria = Tutup notifikasi pembaruan
update-banner-dismiss = Tutup
update-banner-backing-up = Mencadangkan…
update-banner-backing-up-aria = Mencadangkan basis data sebelum pembaruan
update-banner-version-blocked-title = Pembaruan tidak tersedia
update-banner-version-blocked-action = Unduh dari situs web
update-banner-version-blocked-aria = Buka halaman unduhan di peramban Anda
update-banner-version-blocked-desc = Versi Anda { $current } di bawah minimum { $minimum } yang diperlukan. Silakan instal ulang dari situs web.
update-banner-rollback-title = Pembaruan mungkin gagal
update-banner-rollback-desc = Aplikasi ini menjalankan versi { $current }, yang lebih lama daripada versi { $previous }, versi yang memulai pembaruan. Buka halaman unduhan untuk memasang versi tersebut menimpa versi ini.
update-banner-rollback = Dapatkan versi sebelumnya
update-banner-rollback-aria = Buka halaman rilis GitHub di peramban Anda

# Storage Health
storage-low-banner-title = Ruang Penyimpanan Rendah
storage-low-banner-desc = Ruang disk yang tersedia di bawah 500 MB (tersisa { $freeMb } MB). Kosongkan ruang penyimpanan untuk mencegah kegagalan transaksi atau penguncian basis data.
storage-low-banner-dismiss-aria = Tutup peringatan ruang penyimpanan rendah

# Diagnostics Export
settings-diagnostics-export-title = Ekspor Paket Diagnostik
settings-diagnostics-export-subtitle = Buat arsip .zip bersih dari log sistem, status sinkronisasi, dan perangkat keras untuk dukungan teknis.
settings-diagnostics-export-btn = Ekspor Log Diagnostik
settings-diagnostics-export-progress = Membuat arsip diagnostik…
settings-diagnostics-export-success = Arsip diagnostik berhasil diekspor ({ $size } MB).
settings-diagnostics-export-error = Ekspor diagnostik gagal.
settings-diagnostics-export-failed = Tidak dapat mengekspor arsip diagnostik. Coba lagi.

# Memo Banner
memo-banner-open-aria = Baca memo lengkap: { $title }
memo-banner-open-aria-plain = Baca memo lengkap
memo-banner-acknowledge-aria = Konfirmasi memo ini

# Memos (authoring)
memos-title = Memo
memos-refresh = Segarkan
memos-new-heading = Memo baru
memos-label-title = Judul
memos-placeholder-title = mis. tutup laci pukul 22.00
memos-label-body = Pesan
memos-placeholder-body = Tulis pesan yang akan dilihat staf…
memos-label-scope = Penerima
memos-scope-hint = Biarkan semua lokasi tidak dicentang untuk menjangkau semuanya (Organisasi).
memos-scope-org = Organisasi
memos-label-duration = Durasi
memos-duration-12h = 12 jam
memos-duration-24h = 24 jam
memos-duration-3d = 3 hari
memos-duration-7d = 7 hari
memos-duration-30d = 30 hari
memos-create = Buat draf
memos-publish = Terbitkan
memos-stop = Hentikan
memos-revise-heading = Revisi memo
memos-revise-note = Koreksi menerbitkan revisi baru; durasi dan penerima tidak berubah.
memos-revise = Terbitkan revisi
memos-revise-cancel = Batal
memos-revise-row = Revisi
memos-col-title = Judul
memos-col-scope = Penerima
memos-col-status = Status
memos-col-duration = Durasi
memos-col-revision = Revisi
memos-col-created = Dibuat
memos-col-actions = Tindakan
memos-status-draft = Draf
memos-status-published = Terbit
memos-status-expired = Kedaluwarsa
memos-status-stopped = Dihentikan
memos-status-archived = Arsip
memos-table-aria = Daftar memo
memos-empty = Belum ada memo. Buat memo pertama Anda dengan formulir di atas.
memos-error-load = Gagal memuat memo
memos-error-action = Tindakan memo gagal. Silakan coba lagi.
memos-retry = Coba lagi

# Accessibility
a11y-skip-to-content = Lewati ke konten utama
# Shared right-click menu (see shared.ftl).
ctx-menu-aria = Menu konteks
ctx-menu-copy = Salin
ctx-menu-paste = Tempel

# Navigation section labels
nav-section-operations = Operasional
nav-section-sales = Penjualan
nav-section-products = Produk
nav-section-finance = Keuangan
nav-section-customers = Pelanggan
nav-section-reports = Laporan
nav-section-inventory = Persediaan
nav-section-tools = Alat
nav-section-settings = Pengaturan
nav-section-dev = Pengembang

# Navigation (remaining)
nav-pos-terminal = Terminal POS
nav-kds = KDS
nav-stock-adjust = Penyesuaian Stok
nav-custom-report = Laporan Kustom
nav-sales-history = Riwayat Penjualan
nav-eod-report = Laporan Akhir Hari
nav-tax-rates = Tarif Pajak
nav-exchange-rates = Nilai Tukar
nav-loyalty = Loyalitas
nav-gift-cards = Kartu Hadiah
nav-terminals = Terminal
nav-locations = Lokasi
nav-features = Fitur
nav-data = Data
nav-audit-log = Log Audit
nav-security-trail = Jejak Keamanan
nav-memos = Memo
nav-offline-queue = Antrian Offline
nav-shifts = Shift
nav-bundles = Bundel
nav-dashboard-report = Dasbor
nav-analytics = Analitik Staf
nav-sales-report = Laporan Penjualan
nav-inventory-report = Laporan Stok
nav-menu-engineering = Rekayasa Menu
nav-design-system = Sistem Desain
nav-kiosk = Kiosk
nav-tables = Meja
nav-promotions = Promosi
nav-tooltip-preview = Pratinjau Tooltip
nav-suppliers = Pemasok
nav-purchase-orders = Pesanan Pembelian
nav-vendor-bills = Tagihan Pemasok
nav-stock-transfers = Transfer Stok
nav-stock-counts = Stok Opname
nav-inventory-log = Log Transaksi
nav-inventory-thresholds = Ambang Stok Rendah
nav-stock = Stok
nav-sidebar-collapse = Tutup sidebar
nav-sidebar-expand = Buka sidebar
nav-switch-workspace = Ganti Ruang Kerja
nav-main-aria = Navigasi utama
nav-tablist-aria = Tab navigasi

# Audit Log
audit-log-title = Log Audit
audit-log-load-more = Muat Lebih Banyak
audit-log-error-load = Gagal memuat log audit
audit-log-mark-reviewed = Tandai Ditinjau
audit-log-reviewed-at = Ditinjau: { $date }
audit-log-unreviewed-title =
    { $count ->
        [one] { $count } kejadian belum ditinjau sejak tinjauan terakhir
       *[other] { $count } kejadian belum ditinjau sejak tinjauan terakhir
    }
audit-log-user-system = sistem
audit-log-loading = Memuat…
audit-log-refresh = Segarkan
audit-log-retry = Coba Lagi
# ERR-09: Status yang dapat diakses saat muat ulang sedang berlangsung dengan baris terlihat
audit-log-refreshing = Menyegarkan…
audit-log-filter-all = Semua
audit-log-filter-success = Berhasil
audit-log-filter-failure = Gagal
audit-log-loading-text = Memuat log audit…
audit-log-empty-filtered = Tidak ada entri audit yang cocok dengan filter saat ini.
audit-log-empty-none = Belum ada entri audit. Entri muncul saat penjualan selesai, dibatalkan, atau tindakan staf terjadi.
audit-log-col-date = Tanggal
audit-log-col-action = Tindakan
audit-log-col-target = Target
audit-log-col-user = ID Pengguna
audit-log-col-outcome = Hasil
audit-log-col-details = Detail
audit-log-count-of = { $shown } dari { $total } entri
audit-log-export = Ekspor CSV
audit-log-export-error = Ekspor gagal. Silakan coba lagi.
audit-log-export-progress = Mengekspor log audit…
audit-log-security-export = Ekspor CSV keamanan
audit-log-security-export-actor = Aktor (ID pengguna)
audit-log-security-export-from = Dari (inklusif)
audit-log-security-export-to = Hingga (eksklusif)
audit-log-security-export-error = Ekspor kejadian keamanan gagal. Silakan coba lagi.
audit-log-table-label = Entri log audit
# ── Jejak keamanan (audit baseline) ───────────────────────────────
# Setengah permukaan audit yang berlaku untuk seluruh tenant. Labelnya ditaruh
# di sini, berdekatan dengan log audit toko, karena katalog aksi juga dibaca di
# sana — lihat auditCatalog.test.ts.
security-trail-title = Jejak Keamanan
security-trail-scope-note = Masuk, keluar, impersonasi, dan perubahan akun staf di semua lokasi pada organisasi ini.
security-trail-empty = Tidak ada peristiwa keamanan yang cocok dengan filter ini.
audit-action-logout = Keluar dari sesi
audit-action-impersonate-start = Impersonasi dimulai
audit-action-impersonate-stop = Impersonasi dihentikan
audit-action-lan-peer-first-seen = Perangkat LAN menunggu persetujuan
audit-action-lan-peer-approved = Perangkat LAN disetujui
audit-action-lan-peer-rejected = Perangkat LAN ditolak
audit-action-lan-peer-pin-mismatch = Perangkat LAN tanpa pin ditolak
audit-log-search-placeholder = Cari tindakan, target, atau pengguna…

audit-log-search-label = Cari log audit
audit-log-filter-label = Saring berdasarkan hasil

# Audit action labels
audit-action-sale-void = Batalkan Penjualan
audit-action-sale-complete = Selesaikan Penjualan
audit-action-sale-refund = Pengembalian Dana
audit-action-login = Masuk Staf
audit-action-login-failed = Login Gagal
audit-action-user-create = Staf Dibuat
audit-action-user-update = Staf Diperbarui
audit-action-product-create = Produk Dibuat
audit-action-product-update = Produk Diperbarui
audit-action-product-delete = Produk Dihapus
audit-action-stock-adjust = Stok Disesuaikan
audit-action-setting-change = Pengaturan Diubah
audit-action-system-backup = Cadangan Dibuat
audit-action-system-export = Ekspor Data
audit-action-system-import = Impor Data
audit-action-system-restore = Pulihkan
audit-action-audit-review = Audit Ditinjau
audit-action-sale-create = Penjualan Dibuat
audit-action-bulk-import = Impor Massal
audit-action-inventory-sync = Stok Disinkronkan
audit-action-staff-identity-read = Identitas Staf Dibaca
audit-action-staff-payroll-read = Penggajian Staf Dibaca
audit-action-api-write = Mutasi API
audit-action-unknown = Tindakan Tidak Diketahui
audit-log-outcome-success = Berhasil
audit-log-outcome-failure = Gagal
audit-log-outcome-unknown = Tidak Diketahui

# ── Setup Wizard ──
spinner-label = Memuat…

# ── Workspace Home ──
workspace-home-fullscreen-aria = Aktifkan/nonaktifkan layar penuh
workspace-home-fullscreen-hint = F11
fullscreen-enabled = Mode layar penuh aktif
fullscreen-disabled = Mode layar penuh nonaktif
workspace-home-user-aria = Masuk sebagai { $name }
workspace-home-loading = Memuat ruang kerja…
workspace-home-sr-error = Kesalahan koneksi
workspace-home-available = { $count } ruang kerja tersedia
workspace-home-coming-soon = Segera hadir
workspace-card-active-aria = Ruang kerja aktif
workspace-home-empty = Tidak ada ruang kerja tersedia
workspace-home-empty-desc = Anda belum memiliki akses ke ruang kerja apa pun. Hubungi administrator.
workspace-home-staff-empty = Tidak ada ruang kerja tersedia
workspace-home-staff-empty-desc = Hubungi Administrator
workspace-home-logout = Keluar
workspace-home-logout-confirm-title = Keluar?
workspace-home-logout-confirm-desc = Anda akan kembali ke layar masuk. Semua pekerjaan yang belum disimpan akan hilang.
workspace-home-logout-confirm-cancel = Batal
workspace-home-logout-confirm-confirm = Keluar
workspace-home-shortcut-hint = Tekan { $key } untuk membuka
workspace-card-open-aria = Buka ruang kerja { $name }
workspace-card-no-access-aria = { $name } — tidak tersedia untuk peran Anda
workspace-card-no-access-badge = Tidak tersedia
workspace-home-error-title = Galat Koneksi
workspace-home-error-desc = Tidak dapat memuat ruang kerja. Periksa koneksi Anda dan coba lagi.
# DITAMPILKAN saat langganan tenant tidak dapat digunakan di terminal ini. Gerbang boot
# sengaja tetap mengizinkan instalasi yang sudah diprovisikan, jadi pesan ini menyatakan
# PENYEBAB kartu alat yang terkunci, bukan memblokir layar.
workspace-home-licence-unavailable = Terminal ini tidak memiliki lisensi aktif. Alat di bawah tetap terkunci sampai diaktifkan.
# Aksi di samping pemberitahuan itu. Membuka dasbor WEB di peramban, bukan formulir
# di dalam aplikasi, karena mengaktifkan lisensi memerlukan akun pedagang —
# terminal inilah yang diaktifkan, jadi ia tidak dapat menjadi tempat alurnya.
workspace-home-licence-activate = Aktifkan di dasbor web
workspace-home-licence-activate-aria = Buka dasbor web di peramban untuk mengaktifkan lisensi terminal ini
# Kalimat yang sama untuk lencana boot di bagian atas shell (AppShell.tsx
# BootStatusBadges). Dipisah dari pemberitahuan di atas karena lencana adalah pil
# status satu baris yang harus terbaca sebagai ajakan bertindak dengan sendirinya.
boot-license-activate = Aktifkan di dasbor web
boot-license-activate-aria = Buka dasbor web di peramban untuk mengaktifkan lisensi terminal ini
# DITAMPILKAN saat create_session ditolak: ruang kerja terdaftar, tetapi token sesi
# tidak dapat dibuat, jadi perintah yang memerlukan token tidak dapat berjalan.
workspace-session-token-error = Tidak dapat memulai sesi untuk ruang kerja ini. Periksa detail dan coba lagi.
workspace-home-retry = Coba Lagi
workspace-home-retry-btn = Muat Ulang
workspace-card-pin-aria = Sematkan { $name } ke atas
workspace-card-unpin-aria = Lepas sematan { $name }



# Auth / License Activation
auth-activate-title = Penyiapan
auth-activate-subtitle = Masuk atau tautkan perangkat ini untuk memulai

auth-setup-title = Bagaimana Anda ingin memulai?
auth-setup-google = Masuk dengan Google
auth-setup-google-desc = Masuk, atau buat akun secara otomatis jika Anda baru.
auth-setup-pair = Tautkan perangkat ini ke organisasi Anda
auth-setup-pair-desc = Pindai kode dari HP atau terminal lain yang sudah disiapkan.
auth-setup-recommended-tablet = Rekomendasi untuk Tablet
auth-setup-email = Masuk dengan email
auth-setup-email-desc = Kami mengirim kode sekali pakai, atau Anda bisa memakai kata sandi.
auth-setup-back = Kembali
auth-setup-waiting-browser = Menunggu browser Anda menyelesaikan proses masuk…
# Kalimat umum, dan cadangan bila alasannya tidak dikenali aplikasi.
auth-setup-google-failed = Tidak dapat masuk dengan Google. Silakan coba lagi.
auth-setup-google-failed-reserved = Alamat email ini milik akun administrator server, yang tidak dapat dipakai untuk masuk ke toko. Gunakan akun Anda sendiri.
auth-setup-google-failed-unverified = Google belum mengonfirmasi alamat email ini, sehingga tidak dapat ditautkan. Coba akun lain.
auth-setup-google-failed-org-mismatch = Akun Google ini bukan milik organisasi yang sudah terpasang di perangkat ini. Masuk dengan akun pemiliknya.
auth-setup-google-failed-org-conflict = Akun Google ini sudah tertaut ke organisasi lain.
auth-setup-google-failed-cancelled = Proses masuk dibatalkan di browser. Anda dapat mencoba lagi.
auth-setup-google-failed-busy = Proses masuk lain sedang berjalan. Tunggu sebentar, lalu coba lagi.
auth-setup-google-failed-no-return = Browser tidak kembali ke aplikasi. Coba lagi, dan selesaikan proses masuk di jendela browser yang terbuka.
auth-email-label = Alamat Email
auth-email-placeholder = toko@example.com
# Desktop-link email login (lihat shared.ftl).
auth-email-step-title = Masuk dengan email Anda
auth-email-send-code = Kirim kode
auth-email-use-password = Pakai kata sandi saja
auth-email-code-title = Masukkan kode yang kami kirim ke email Anda
auth-email-code-label = Kode masuk
auth-email-code-placeholder = Kode 6 digit
auth-email-verify = Verifikasi kode
auth-email-password-title = Masukkan kata sandi Anda
auth-email-password-label = Kata sandi
auth-email-password-submit = Masuk
auth-email-back = Pakai alamat email lain
auth-email-failed = Tidak dapat masuk. Periksa alamat email dan koneksi Anda, lalu coba lagi.
auth-phone-label = Nomor Telepon
auth-phone-placeholder = 08123456789
auth-license-label = Kunci Lisensi
auth-license-placeholder = OZ-PRO-XXXX-XXXX-XXXX-XXXX
# Accessible names for the icon-only clear (×) buttons on each field of the
# license activation form (see shared.ftl).
auth-clear-email = Hapus alamat email
auth-clear-phone = Hapus nomor telepon
auth-clear-key = Hapus kunci lisensi
auth-activate-button = Aktifkan Lisensi
auth-activating = Mengaktifkan...
auth-activation-success = Lisensi berhasil diaktifkan!
auth-activation-failed = Gagal mengaktifkan lisensi.
auth-activation-error = Terjadi kesalahan saat aktivasi.
auth-trial-hint-pro = Anda datang dari halaman kafe/restoran — kunci trial Anda membuka trial Pro 14 hari.
auth-trial-hint-enterprise = Kunci trial referensi Anda membuka trial Pro 30 hari.
auth-validation-required = Kunci lisensi dan Email wajib diisi.
auth-validation-invalid-email = Format email tidak valid.
auth-validation-phone-required = Nomor telepon wajib diisi.
auth-validation-invalid-phone = Format nomor telepon tidak valid. Masukkan minimal 7 digit.
auth-paste = Tempel
auth-version = Versi { $version }
auth-ip-local = Lokal : { $ip }
auth-ip-public = Publik : { $ip }
auth-ip-detecting = Mendeteksi...
auth-ip-unknown = Tidak diketahui
auth-copyright = kasir.mu © { $year } Hak Cipta Dilindungi.
auth-clipboard-error = Kesalahan papan klip: { $message }
auth-error-title = Kesalahan

## Tablet Device-Code Pairing (ADR #56 §2.5 / §5 Q1)
auth-tab-license-key = Kunci Lisensi
auth-tab-pair-device = Tautkan lewat HP
auth-pair-scan-qr = Pindai kode QR ini dengan HP Anda atau kunjungi { $url }
auth-pair-code-label = Kode Penautan
auth-pair-waiting = Menunggu klaim di HP Anda…
auth-pair-expired = Kode penautan kadaluarsa. Klik untuk memperbarui.
auth-pair-refresh = Perbarui Kode
auth-pair-success = Perangkat berhasil ditautkan!

## Revoked Account (ADR #58 §2.6)
auth-revoked-title = Akun ditangguhkan
auth-revoked-message = Akun kasir.mu Anda telah ditangguhkan. Anda tidak dapat masuk atau memproses penjualan baru. Data Anda tetap aman dan dapat diekspor di bawah ini.
auth-revoked-contact = Jika Anda merasa ini adalah kesalahan, silakan hubungi tim dukungan kami.
auth-revoked-export-button = Ekspor data saya
auth-revoked-exporting = Mengekspor…
auth-revoked-export-aria = Ekspor semua data toko lokal ke paket terenkripsi
auth-revoked-export-success = Data berhasil diekspor!
auth-revoked-export-error = Ekspor gagal: { $message }
auth-revoked-export-password-label = Kata sandi ekspor
auth-revoked-export-password-confirm-label = Konfirmasi kata sandi ekspor
auth-revoked-export-password-hint = Minimal 8 karakter. Kata sandi ini diperlukan untuk mengimpor paket.
auth-revoked-export-password-length = Kata sandi minimal 8 karakter
auth-revoked-export-password-match = Kata sandi tidak cocok

## Create Owner PIN (first-run setup)
auth-create-pin-title = Buat PIN Pemilik
auth-create-pin-desc = Siapkan akun pemilik pertama untuk mengelola POS Anda
auth-create-pin-display-name-label = Nama Tampilan
auth-create-pin-display-name-placeholder =
    .placeholder = Pemilik Toko
auth-create-pin-username-label = Nama Pengguna
auth-create-pin-username-placeholder =
    .placeholder = pemilik
auth-create-pin-pin-label = PIN
auth-create-pin-pin-placeholder =
    .placeholder = Minimal 4 digit
auth-create-pin-confirm-label = Konfirmasi PIN
auth-create-pin-confirm-placeholder =
    .placeholder = Masukkan ulang PIN
auth-create-pin-creating = Membuat...
auth-create-pin-create = Buat Akun Pemilik
# Common aria-label attributes (Indonesian)
clear-aria = Hapus
backspace-aria = Hapus
username-aria = Nama Pengguna
actions-aria = Aksi
collapse-aria = Tutup bilah sisi
notifications-aria = Notifikasi
settings-aria = Pengaturan
export-csv-aria = Ekspor CSV
search-aria = Cari
workspaces-aria = Ruang Kerja
developer-tools-aria = Alat Pengembang
theme-selector-aria = Pemilih Tema
cancel-refund-aria = Batalkan pengembalian
decrease-qty-aria = Kurangi jumlah
increase-qty-aria = Tambah jumlah
filter-sales-aria = Filter penjualan
filter-status-aria = Filter berdasarkan status
from-date-aria = Dari tanggal
to-date-aria = Sampai tanggal
filter-cashier-aria = Filter berdasarkan kasir
sales-history-aria = Riwayat penjualan
pagination-aria = Halaman
badge-tooltip-aria = Lencana dengan keterangan

auth-create-pin-success = Akun pemilik berhasil dibuat!
auth-create-pin-error-fields = Semua bidang wajib diisi.
auth-create-pin-error-pin-length = PIN minimal harus 4 karakter.
auth-create-pin-error-pin-mismatch = PIN tidak cocok.
auth-create-pin-error-generic = Terjadi kesalahan saat membuat akun pemilik.

# Additional common aria-label attributes (Indonesian)
close-aria = Tutup
search-customers-aria = Cari pelanggan
search-products-aria = Cari produk
barcode-input-aria = Input kode batang
submit-barcode-aria = Kirim kode batang
select-course-aria = Pilih kursus
revert-changes-aria = Kembalikan perubahan
previous-page-aria = Halaman sebelumnya
next-page-aria = Halaman berikutnya
results-per-page-aria = Hasil per halaman
void-order-aria = Batalkan pesanan
close-void-aria = Tutup dialog pembatalan
void-reason-aria = Alasan pembatalan
sale-detail-aria = Detail penjualan
sale-line-items-aria = Item baris penjualan
refund-line-items-aria = Item baris pengembalian
orders-aria = Pesanan
back-to-orders-aria = Kembali ke daftar pesanan
order-line-items-aria = Item baris pesanan
primary-colour-picker-aria = Pemilih warna utama
colour-hex-aria = Nilai heksadesimal warna
reset-colour-aria = Kembalikan warna ke awal
pick-logo-aria = Pilih file logo
reset-appearance-aria = Kembalikan semua pengaturan tampilan
save-appearance-aria = Simpan tampilan

# Stock alert bell (global header)
stock-alert-bell-empty-aria = Tidak ada peringatan stok
stock-alert-bell-count-aria = { $count ->
    [one] { $count } peringatan stok aktif
   *[other] { $count } peringatan stok aktif
}

# Workspace home — Insights section (owner/admin only)
workspace-home-insights-section = Wawasan
workspace-home-analytics-title = Analitik
workspace-home-analytics-desc = Performa staf, tren penjualan, dan metrik shift
workspace-home-analytics-aria = Buka Analitik
workspace-home-reports-title = Laporan
workspace-home-reports-desc = Dasbor laporan penjualan, inventaris, dan kustom
workspace-home-staff-title = Manajemen Staf
workspace-home-staff-desc = Kelola staf, peran, dan izin
workspace-home-settings-title = Pengaturan
workspace-home-settings-desc = Konfigurasi sistem dan preferensi
workspace-home-topology-title = Editor Topologi
workspace-home-topology-desc = Bangun dan hubungkan cabang toko, kasir, dan gudang

workspace-home-audit-title = Log Audit
workspace-home-audit-desc = Lihat aktivitas sistem dan riwayat perubahan
workspace-home-terminals-title = Terminal
workspace-home-terminals-desc = Kelola terminal dan perangkat POS
workspace-home-locations-title = Lokasi
workspace-home-locations-desc = Kelola lokasi fisik dan cabang
workspace-home-shifts-title = Shift
workspace-home-shifts-desc = Kelola shift dan jadwal staf
workspace-home-promotions-title = Promosi
workspace-home-promotions-desc = Buat dan kelola promosi
# Judul halaman. Desain tidak punya judul halaman yang terlihat -- header berisi
# OrgSelector dan tiap bagian punya judulnya sendiri -- jadi ini dirender
# tersembunyi secara visual (.workspace-sr-only).
workspace-home-page-title = Ruang kerja
workspace-home-workspaces-section = Workspace
workspace-home-tools-section = Alat
# Header grup Tools — arsitektur informasi yang disepakati
# (todo-tools.md): Operasional / Wawasan / Konfigurasi.
workspace-home-tools-group-operations = Operasional
workspace-home-tools-group-insights = Wawasan
workspace-home-tools-group-configuration = Konfigurasi
# Kartu tool terkunci: kartu di bawah tier minimum tetap terlihat
# (redup, tidak dapat diklik) dengan badge tier minimum; kartu dengan
# langganan tidak aktif atau di bawah peran minimum punya alasan sendiri.
workspace-home-tools-requires-tier-plus = Perlu paket Plus
workspace-home-tools-requires-tier-pro = Perlu paket Pro
workspace-home-tools-requires-tier-premium = Perlu paket Premium
workspace-home-tools-requires-tier-enterprise = Perlu paket Enterprise
workspace-home-tools-subscription-inactive = Langganan tidak aktif
workspace-home-tools-requires-role = Butuh akses Admin

workspace-home-memo-title = Memo
workspace-home-memo-desc = Tulis pemberitahuan untuk terminal dan lokasi
workspace-home-add-workspace = Tambah Workspace
workspace-home-add-workspace-desc = Konfigurasi workspace di editor topologi
workspace-home-add-workspace-aria = Tambah workspace melalui editor topologi
# Dua kartu ruang kerja cepat pada pemilih ruang kerja. Judul dan deskripsinya
# dulu berupa literal JSX di WorkspaceHome.tsx:888-921, padahal semua string
# lain di layar itu datang dari bundel ini.
workspace-home-retail-pos = POS Retail
workspace-home-retail-pos-desc = Terminal POS retail dengan pemindai barcode
workspace-home-restaurant-pos = POS Restoran
workspace-home-restaurant-pos-desc = POS untuk layanan makan dan meja
workspace-home-reports-aria = Buka Laporan
workspace-home-shortcut-open = Buka

# Warehouse workspace
warehouse-title = Inventaris Gudang
warehouse-no-location-desc = Workspace ini tidak terikat ke lokasi gudang. Konfigurasi di editor topologi.
warehouse-empty-title = Tidak ada produk
warehouse-load-error = Gagal memuat inventaris gudang.
warehouse-stock-desktop-only = Stok per lokasi memerlukan aplikasi desktop.
warehouse-adjust-error = Gagal menyesuaikan stok.
warehouse-adjust-cancel = Batal
warehouse-mode-tabs-aria = Mode gudang

# ── Warehouse POS console (v2) ────────────────────────────────
warehouse-mode-receive = Terima
warehouse-mode-send = Kirim
warehouse-mode-count = Hitung
warehouse-mode-stock = Stok
warehouse-mode-receive-desc = Terima barang masuk
warehouse-mode-send-desc = Kirim barang keluar
warehouse-mode-count-desc = Hitung stok
warehouse-mode-stock-desc = Lihat stok

warehouse-scan-placeholder = Pindai barcode atau ketik SKU…
warehouse-scan-aria = Pindai barcode atau ketik SKU
warehouse-scan-add = Tambah
warehouse-scan-no-match = Tidak ada produk yang cocok dengan barcode itu
warehouse-bin = Rak: { $bin }

warehouse-session-empty = Sesi kosong — pindai atau pilih produk
warehouse-session-items = { $count } item{ $count ->
  [one] 
 *[other] s
}
warehouse-session-line-qty = Jumlah
warehouse-session-line-picked = Dipetik
warehouse-session-complete-receive = Selesaikan Terima
warehouse-session-complete-send = Selesaikan Kirim
warehouse-session-clear = Kosongkan

warehouse-fn-receive = Terima
warehouse-fn-send = Kirim
warehouse-fn-count = Hitung
warehouse-fn-stock = Stok
warehouse-fn-print = Cetak
warehouse-fn-reserved = { $key }
warehouse-fn-fullscreen = Layar penuh
warehouse-fn-bar-aria = Tombol fungsi
warehouse-shortcut-list = Daftar pintasan
warehouse-shortcut-close = Tutup

warehouse-popup-receive-title = Sesi masuk
warehouse-popup-send-title = Sesi keluar
warehouse-popup-close = Tutup

warehouse-send-destination = Kirim ke…
warehouse-send-destination-aria = Pilih tujuan
warehouse-send-confirmed = Terkirim! { $number } — { $count } item ke { $destination }

warehouse-receive-source-po = Terima dari pesanan pembelian
warehouse-receive-source-transfer = Terima dari transfer
warehouse-receive-no-transfers = Tidak ada transfer dalam perjalanan
warehouse-receive-no-pos = Tidak ada pesanan pembelian yang disetujui
warehouse-receive-load-failed = Daftar tidak dapat dimuat — tutup dan coba lagi
warehouse-receive-confirmed = Diterima! { $number } — { $count } item
warehouse-receive-expected = Diharapkan
warehouse-receive-damaged = Rusak

warehouse-count-create = Mulai Hitung
warehouse-count-type = Tipe hitung
warehouse-count-notes = Catatan
warehouse-count-start = Mulai
warehouse-count-open = Hitungan terbuka
warehouse-count-history = Riwayat
warehouse-count-lines = baris
warehouse-count-empty = Belum ada baris — pindai barcode untuk mulai menghitung
warehouse-count-back = Kembali
warehouse-count-complete = Selesaikan Hitung
warehouse-count-complete-success = Hitung selesai — { $count } penyesuaian diposting
warehouse-count-error = Hitung gagal

# ── Desain → Pratinjau Tooltip (halaman pamer pengembang) ────────────
# Halaman ini dapat dibuka setiap pengguna: 'tooltips' tidak ada di
# ROUTE_FEATURE (hooks/useFeatures.ts:59), dan hanya dua rute yang dibatasi.
tp-page-title = Pratinjau Tooltip
tp-section-positions = Posisi
tp-section-positions-desc = Tooltip dapat diposisikan di sisi mana pun dari elemen pemicu. Bawaannya adalah kanan.
tp-position-right = Kanan
tp-position-top = Atas
tp-position-bottom = Bawah
tp-position-left = Kiri
tp-tooltip-right = Tooltip di sebelah kanan (bawaan)
tp-tooltip-top = Tooltip di atas pemicu
tp-tooltip-bottom = Tooltip di bawah pemicu
tp-tooltip-left = Tooltip di sebelah kiri pemicu
tp-section-delay = Jeda Tampil / Sembunyi
tp-section-delay-desc = Jeda tampil mencegah tooltip berkedip saat kursor lewat. Bawaannya 400ms tampil, 100ms sembunyi.
tp-trigger-instant = Seketika
tp-trigger-default-ms = Bawaan (400ms)
tp-tooltip-instant = Tampil seketika (jeda 0ms, sembunyi 100ms)
tp-tooltip-fast = Tampil cepat (jeda 200ms, sembunyi 50ms)
tp-tooltip-default-ms = Tampil bawaan (jeda 400ms, sembunyi 100ms)
tp-tooltip-slow = Muncul lambat (jeda 800ms)
tp-tooltip-very-slow = Sangat lambat (jeda 1200ms)
tp-section-maxwidth = Lebar Maksimum
tp-section-maxwidth-desc = Atur lebar gelembung tooltip dengan properti maxWidth. Bawaannya 280px. Isi dibungkus otomatis.
tp-trigger-280 = Bawaan (280px)
tp-tooltip-160 = Tooltip sempit — maks 160px
tp-tooltip-280 = Lebar bawaan — maks 280px. Ini lebar tooltip standar yang dipakai di seluruh aplikasi.
tp-tooltip-400 = Tooltip lebar — maks 400px. Berguna untuk deskripsi lebih panjang yang perlu ruang horizontal agar nyaman dibaca.
tp-section-multiline = Isi Beberapa Baris
tp-section-multiline-desc = Teks tooltip dibungkus alami dengan white-space: normal. Gunakan baris baru yang di-escape di string atau pemisah baris JSX untuk isi terstruktur.
tp-trigger-short = Pendek
tp-trigger-wrapping = Membungkus
tp-trigger-structured = Terstruktur
tp-label-single-line = Satu baris
tp-label-auto-wrapping = Bungkus otomatis
tp-label-with-breaks = Dengan pemisah baris
tp-tooltip-short = Deskripsi pendek — ideal untuk item navigasi dan label ikon.
tp-tooltip-wrapping = Deskripsi sedang yang membungkus ke beberapa baris ketika isinya lebih panjang dari lebar maksimum agar alami dan mudah dibaca.
tp-tooltip-structured-line1 = Baris satu: ID Pesanan #2847
tp-tooltip-structured-line2 = Baris dua: 4 item • { $amount }
tp-tooltip-structured-line3 = Baris tiga: Prioritas: Tinggi
tp-section-content-types = Jenis Isi
tp-section-content-types-desc = Properti content menerima ReactNode apa pun — teks biasa, string berformat, atau elemen JSX.
tp-trigger-text = Teks
tp-trigger-jsx = JSX
tp-trigger-rich = Kaya
tp-tooltip-plain = Tooltip teks biasa — kasus pemakaian paling umum.
tp-tooltip-jsx = Info: Gateway online
tp-tooltip-rich-title = Detail Status
tp-tooltip-rich-body = Online · Sinkron terakhir: 2 detik lalu · Antrean: 0
tp-section-edge = Kasus Tepi
tp-section-edge-desc = Tooltip berfungsi dengan elemen apa pun yang dapat difokus — tombol, tombol ikon saja, teks sebaris, span, dan komponen kustom.
tp-tooltip-icon-collapse = Tombol ikon — kecilkan bilah samping
tp-tooltip-icon-bell = Tombol ikon — notifikasi
tp-tooltip-icon-settings = Tombol ikon — pengaturan
tp-tooltip-badge = Lencana kecil dengan tooltip
tp-trigger-beta = Beta
tp-tooltip-inline = Pemicu teks sebaris — garis bawah titik-titik
tp-trigger-inline = pemicu sebaris
tp-section-production = Pemakaian Produksi
tp-section-production-desc = Beginilah Tooltip dipakai di bilah samping aplikasi — item navigasi dibungkus Tooltip, menampilkan label saat kursor di atasnya dalam mode ringkas.
tp-label-collapsed = Bilah samping ringkas (60px)
tp-label-expanded = Bilah samping terbuka (220px)
tp-label-status-bar = Elemen Bilah Status
tp-tooltip-connected = Backend terhubung
tp-tooltip-switch-workspace = Ganti Ruang Kerja
tp-label-workspace = Ruang Kerja

# ── Desain → Pameran Sistem Desain ───────────────────────────────────
# Dibuka di rute 'design', yang TIDAK ada di ROUTE_FEATURE
# (hooks/useFeatures.ts:59 hanya membatasi sales dan stock-transfers), jadi
# halaman ini tampil untuk setiap tenant. Nilai *-title / *-label adalah KUNCI
# Fluent yang dikirim sebagai prop ke Section/Swatch/SwatchRow, lalu dirender
# lewat <Localized>; teks cadangan adalah anak elemen itu sendiri.
ds-section-colors = Warna
ds-section-typography = Tipografi
ds-section-spacing = Jarak
ds-section-shadows = Bayangan
ds-section-radius = Radius Tepi
ds-section-buttons = Tombol
ds-section-forms = Elemen Formulir
ds-section-badges = Lencana
ds-section-spinners = Pemuat
ds-section-skeleton = Muat Kerangka
ds-section-toasts = Notifikasi Toast
ds-section-empty = Keadaan Kosong
ds-section-error = Keadaan Galat
ds-swatch-row-neutral = Netral
ds-swatch-row-primary = Utama (Emerald)
ds-swatch-row-semantic = Semantik
ds-swatch-row-backgrounds = Latar
ds-swatch-row-text = Teks
ds-swatch-row-borders = Tepi
ds-swatch-row-accent = Aksen
ds-swatch-success = Sukses
ds-swatch-warning = Peringatan
ds-swatch-danger = Bahaya
ds-swatch-info = Info
ds-swatch-bg = Dasar
ds-swatch-bg-elevated = Ditinggikan
ds-swatch-bg-surface = Permukaan
ds-swatch-bg-input = Input
ds-swatch-fg-primary = Utama
ds-swatch-fg-body = Isi
ds-swatch-fg-secondary = Sekunder
ds-swatch-fg-tertiary = Tersier
ds-swatch-fg-disabled = Nonaktif
ds-swatch-border = Bawaan
ds-swatch-border-hover = Hover
ds-swatch-border-strong = Kuat
ds-swatch-border-focus = Fokus
ds-swatch-accent = Bawaan
ds-swatch-accent-hover = Hover
ds-swatch-accent-active = Aktif
ds-swatch-accent-subtle = Halus
ds-type-pangram = Contoh teks untuk menguji tampilan huruf
ds-type-body-14 = Contoh teks untuk menguji tampilan huruf — isi 14px
ds-type-body-12 = Contoh teks untuk menguji tampilan huruf — kecil 12px
ds-type-body-10 = Contoh teks untuk menguji tampilan huruf — sangat kecil 10px
ds-type-weight = Ketebalan:
ds-type-weight-list = Normal · Sedang · Semi Tebal · Tebal
ds-type-mono = Mono:
ds-type-link = Tautan:
ds-type-link-text = Tautan yang dapat diklik
ds-btn-primary = Utama
ds-btn-secondary = Sekunder
ds-btn-danger = Bahaya
ds-btn-ghost = Transparan
ds-btn-disabled = Nonaktif
ds-form-text-input = Input teks
ds-form-placeholder = Teks contoh
ds-form-select = Pilihan
ds-form-option-1 = Opsi 1
ds-form-option-2 = Opsi 2
ds-form-option-3 = Opsi 3
ds-form-textarea = Area teks
ds-form-textarea-placeholder = Tulis sesuatu…
ds-badge-variants-md = Varian (md)
ds-badge-sizes-sm = Ukuran (sm)
ds-badge-default = Bawaan
ds-badge-success = Sukses
ds-badge-warning = Peringatan
ds-badge-danger = Bahaya
ds-badge-info = Info
ds-spinner-sizes = Ukuran
ds-spinner-with-label = Dengan label
ds-spinner-loading = Memuat…
ds-spinner-saving = Menyimpan…
ds-skeleton-variants = Varian
ds-toast-trigger = Picu toast
ds-toast-show-success = Tampilkan Sukses
ds-toast-show-error = Tampilkan Galat
ds-toast-show-warning = Tampilkan Peringatan
ds-toast-show-info = Tampilkan Info
ds-toast-success-msg = Operasi berhasil diselesaikan
ds-toast-error-msg = Terjadi kesalahan
ds-toast-warning-msg = Periksa kembali isian Anda
ds-toast-info-msg = Ini pesan informasi
ds-empty-title = Belum ada apa pun di sini
ds-empty-desc = Mulai dengan menambahkan item pertama Anda
ds-empty-action = Tambah Produk
ds-error-title = Terjadi kesalahan
ds-error-message = Terjadi galat tak terduga. Silakan coba lagi.
ds-error-retry = Coba lagi

# Round 212 — teks alt gambar hero aktivasi lisensi. "kasir.mu" adalah merek
# dan tetap; keterangan sesudahnya adalah salinan.
license-activation-logo-alt = Logo kasir.mu
