sales-report-date-range = Rentang Tanggal
sales-report-apply = Terapkan
sales-report-export-pdf = Ekspor PDF

# ── Shortfall Resolution ──
shortfall-dialog-aria = Resolusi stok tidak mencukupi
shortfall-title = Stok Tidak Mencukupi
shortfall-description = Beberapa item tidak memiliki stok yang cukup di lokasi utama. Pilih sumber alternatif di bawah.
shortfall-wanted = Dibutuhkan
shortfall-available = Tersedia
shortfall-alternatives-label = Lokasi alternatif:
shortfall-alt-available = tersedia
shortfall-split-qty-aria =
    .aria-label = Jumlah dari lokasi ini
shortfall-simple-mode = Gunakan satu lokasi
shortfall-split-mode = Bagi antar lokasi
shortfall-no-alternatives = Tidak ada lokasi alternatif dengan stok tersedia.
shortfall-negative-override = Izinkan stok negatif (Override PIN Manajer)
shortfall-warehouse-warning = ⚠ Pemenuhan gudang mungkin dikenakan biaya pengiriman.
shortfall-cancel-btn = Batalkan Penjualan
shortfall-confirm-btn = Konfirmasi &amp; Lanjutkan
payment-shortfall-cancelled = Penjualan dibatalkan karena stok tidak mencukupi.

pos-cart-empty = Keranjang kosong
retail-cart-empty-subtitle = Ketuk produk untuk memulai penjualan
pos-tax = Pajak
pos-hold = Tahan
pos-cart-remove = Hapus
pos-cart-title = Penjualan Saat Ini
pos-cash-drawer-failed = Tidak dapat membuka laci kas. Periksa perangkat dan coba lagi.
pos-cart-panel-title = Penjualan Saat Ini
pos-cart-panel-title-order = Pesanan Saat Ini
pos-cart-deducting-label = Mengurangkan: { $name }
pos-cart-deduction-badge-aria = Mengurangkan dari { $name }
pos-cart-unbound-error = Keranjang tidak memiliki lokasi pengurangan — tidak dapat menambahkan item
pos-cart-lock = Kunci
pos-cart-open-drawer = Buka Laci Kas
pos-cart-subtotal = Subtotal
pos-cart-discount-label = Diskon ({ $label })
pos-cart-add-discount = + Tambah Diskon
pos-cart-add-promotion = + Promosi
pos-cart-pct-placeholder =
    .placeholder = %
pos-cart-label-placeholder =
    .placeholder = Label (opsional)
pos-cart-apply = Terapkan
pos-cart-cancel = Batal
pos-cart-clear = Bersihkan
pos-cart-hold = Tahan
pos-cart-undo = Urungkan
pos-login-required = Perlu Login
pos-login-desc = Silakan masuk untuk menggunakan POS.
pos-shift-loading = Memuat shift…
pos-shift-no-active = Tidak ada shift aktif
pos-shift-unavailable = Shift tidak tersedia di perangkat ini
pos-shift-elapsed = { $h ->
    [0] { $m }mnt
   *[other] { $h }j { $m }mnt
}
pos-hold-title = Tahan Pesanan Saat Ini
pos-hold-desc = Masukkan nama untuk pesanan yang ditahan agar dapat ditemukan nanti.
pos-hold-cancel = Batal
pos-hold-confirm = Tahan Pesanan
pos-close-shift-title = Tutup Shift
pos-close-shift-opened = Dibuka
pos-close-shift-opening-balance = Saldo awal
pos-close-shift-counted-label = Hitung uang tunai di laci
pos-close-shift-counted-placeholder =
    .placeholder = mis. 150.000
pos-close-shift-notes-label = Catatan (opsional)
pos-close-shift-notes-placeholder =
    .placeholder = Catatan tentang shift ini…
pos-close-shift-confirm = Tutup Shift
pos-close-shift-closing = Menutup…
pos-open-shift-title = Buka Shift
pos-open-shift-balance-label = Saldo awal
pos-open-shift-balance-placeholder =
    .placeholder = mis. 50.000
pos-open-shift-opening = Membuka…
pos-shift-closed-title = Shift Ditutup
pos-shift-total-sales = Total Penjualan
pos-shift-cash-sales = Penjualan Tunai
pos-shift-card-sales = Penjualan Kartu
pos-shift-expected-cash = Tunai Diharapkan
pos-shift-counted = Dihitung
pos-shift-difference = Selisih
pos-shift-over = Lebih
pos-shift-short = Kurang
pos-shift-notes = Catatan
pos-shift-summary-done = Selesai

payment-title = Pembayaran
payment-table-number = Meja { $number }
    .aria-label = Nomor meja
payment-cash = Tunai
payment-other = Lainnya
payment-amount-tendered = Jumlah Dibayar
payment-processing = Memproses…
payment-qris-scan = Pindai dengan aplikasi QRIS
payment-qris-waiting = Menunggu konfirmasi pembayaran…
payment-qris-manual-confirm = Saya sudah menerima pembayaran
payment-qris-not-configured = QR statis merchant belum dikonfigurasi — atur di Pengaturan › Metode pembayaran lokal.
payment-qris-dialog-aria = Pembayaran QR QRIS
payment-qris-close-aria = Tutup pembayaran QR
payment-qris-qr-aria = Kode QR
payment-qris-waiting-aria = Menunggu pembayaran
payment-qris-confirmed-aria = Pembayaran dikonfirmasi
payment-qris-confirmed = Pembayaran dikonfirmasi!
payment-qris-amount = Jumlah
payment-qris-reference = Referensi
payment-qris-merchant = Pedagang
payment-qris-merchant-name = kasir.mu Store
payment-qris-listener-listening = Verifikasi otomatis aktif lewat notifikasi bank...
payment-qris-listener-enable-hint = Aktifkan verifikasi otomatis instan
payment-qris-listener-verified = Pembayaran terverifikasi via { $provider }!

# Price Override Modal
price-override-dialog-aria = Override harga
price-override-close-aria = Tutup
price-override-title = Override Harga
price-override-current-label = Harga saat ini
price-override-new-label = Harga baru
price-override-new-aria = Masukkan harga baru
price-override-cancel = Batal
price-override-next = Lanjut
price-override-back = Kembali
price-override-username-label = Masukkan username manajer
price-override-username-placeholder = Username
price-override-username-aria = Username manajer
price-override-pin-label = Masukkan PIN manajer
price-override-pin-aria = Entri PIN
price-override-pin-dots-aria = Entri PIN: { $count } dari { $max } digit
price-override-keypad-aria = Papan angka
price-override-clear = Hapus
price-override-backspace-aria = Backspace
price-override-verifying = Memverifikasi…
price-override-error-zero = Harga harus lebih besar dari 0
price-override-error-max = Harga melebihi 10x harga saat ini. Maksimum yang diizinkan adalah { $max }.
price-override-pin-failed = Verifikasi PIN gagal

orders-title = Pesanan
orders-search = Cari pesanan…
orders-status-filter = Status
orders-status-all = Semua
orders-status-completed = Selesai
orders-status-voided = Dibatalkan
orders-void = Batalkan Pesanan
orders-reason = Alasan
orders-void-success = Pesanan dibatalkan

pos-cart-line-aria = { $sku }, { $qty } × { $amount }
pos-cart-line-decrease-aria = Kurangi jumlah { $sku }
pos-cart-line-qty-aria = Jumlah: { $qty }
pos-cart-line-increase-aria = Tambah jumlah { $sku }
pos-cart-line-remove-aria = Hapus { $sku } dari keranjang
pos-cart-line-swipe-remove-aria = Hapus { $sku }
pos-cart-line-override = Timpa
pos-cart-line-override-aria = Timpa harga untuk { $name }

# POS Cart Panel
pos-cart-panel-aria = Keranjang

# Cart course firing
pos-cart-course-fire-aria = Kirim { $label } ({ $count } item)
pos-cart-course-btn--all = Kirim Semua

# POS Cart Actions
pos-cart-table-aria = Nomor meja
pos-cart-options-collapse-aria = Tutup opsi
pos-cart-options-expand-aria = Buka opsi
pos-cart-discount-pct-aria = Persentase diskon
pos-cart-discount-label-aria = Label diskon
pos-cart-discount-remove-aria = Hapus diskon
pos-cart-discount-cancel-aria = Batal diskon
pos-cart-promotion-remove-aria = Hapus promosi { $name }
pos-cart-clear-aria = Kosongkan semua item dari keranjang
pos-cart-charge-aria = Tagih pelanggan
pos-cart-open-bill-aria = Simpan sebagai tagihan terbuka
pos-cart-open-bills-aria = Lihat tagihan terbuka
pos-cart-undo-btn = Urungkan
pos-cart-undo-dismiss-aria = Tutup notifikasi urungkan
pos-dismiss-error-aria = Tutup kesalahan

# POS Shift Overlays
pos-close-shift-overlay-aria = Tutup shift
pos-close-shift-balance-aria = Saldo akhir
pos-close-shift-notes-aria = Catatan shift
pos-close-shift-summary-aria = Ringkasan shift ditutup
pos-open-shift-overlay-aria = Buka shift
pos-open-shift-balance-aria = Saldo awal

# POS Open Bill
pos-open-bill-overlay-aria = Tagihan terbuka
pos-open-bills-overlay-aria = Daftar tagihan terbuka
pos-open-bill-desc = Masukkan nama pelanggan untuk tagihan terbuka ini.
pos-open-bill-placeholder = mis. John Doe
pos-open-bill-name-aria = Nama pelanggan
pos-open-bill-saving = Menyimpan…
pos-open-bill-save = Simpan Tagihan Terbuka
pos-open-bills-title = Tagihan Terbuka
pos-open-bills-close-aria = Tutup daftar tagihan terbuka
pos-open-bills-resume = Lanjutkan

# Appearance Preview (White-label)
pos-cart-tip-label = Tambah Tip
pos-cart-tip-none = Tidak Ada
pos-cart-tip-aria = Pilihan tip
pos-cart-tip-segment-aria = Atur tip ke { $percent } persen
pos-cart-tip-segment-zero-aria = Tanpa tip
pos-cart-tip-line = Tip ({ $percent }%)
pos-cart-service-toggle-label = Tambah { $percent }% biaya layanan
pos-cart-service-toggle-aria = Aktifkan/nonaktifkan biaya layanan
pos-cart-service-line = Layanan ({ $percent }%)
pos-cart-undo-dismiss = Tutup
pos-cart-open-bill = Tagihan Terbuka
pos-cart-open-bills = Tagihan Terbuka
pos-cart-table-label = Meja #
pos-cart-table-placeholder = No.
pos-shift-close-btn = Tutup
pos-shift-open-btn = Buka
sales-history-title = Riwayat Penjualan
sales-history-error-load = Gagal memuat riwayat penjualan
sales-history-empty = Belum ada penjualan tercatat
sales-history-empty-filtered = Tidak ada penjualan yang cocok dengan filter Anda
# C1.2: jendela riwayat 3 bulan paket Free diterapkan — ajakan tingkatkan paket.
sales-history-cap-teaser = Lihat riwayat penjualan lebih dari 3 bulan — tingkatkan ke Plus
sales-history-cap-upgrade-cta = Tingkatkan
sales-history-count = { $count } penjualan
sales-history-page-info = Halaman { $current } dari { $total }
sales-history-truncated-note = Hanya { $limit } transaksi terbaru yang dimuat. Transaksi yang lebih lama tidak ditampilkan, jadi filter dan ekspor CSV hanya mencakup baris ini.
sales-history-col-receipt = No. Struk
sales-history-col-date = Tanggal
sales-history-col-total = Total
sales-history-col-items = Item
sales-history-col-status = Status
sales-history-col-payment = Pembayaran
sales-history-col-cashier = Kasir
sales-history-view-aria = Lihat { $id }
sales-history-void-aria = Batalkan pesanan { $id }
sales-history-detail-title = Detail Penjualan
sales-history-detail-close = Tutup
# Lihat `sales-history-detail-load-failed` di sales.ftl: pembacaan penjualan GAGAL, jadi
# detail tidak bisa dibuka. Tanpa ini kasir mengetuk baris dan tidak terjadi apa pun.
sales-history-detail-load-failed = Tidak dapat membuka penjualan ini — ketuk lagi untuk mencoba
sales-history-detail-print = Cetak Ulang Nota
sales-history-detail-id = ID
sales-history-detail-receipt = No. Struk
sales-history-detail-date = Tanggal
sales-history-detail-status = Status
sales-history-detail-payment = Pembayaran
sales-history-detail-cashier = Kasir
sales-history-detail-subtotal = Subtotal
sales-history-detail-discount = Diskon:
sales-history-detail-service-charge = Biaya Layanan:
sales-history-detail-tip = Tip:
sales-history-detail-tax = Pajak
sales-history-detail-total = Total
sales-history-detail-tendered = Diterima:
sales-history-detail-change = Kembalian:
sales-history-reprint-success = Struk berhasil dicetak ulang
# ADR-74 D2: lihat sales.ftl — cap salinan + baris rincian pembayaran yang
# tidak dapat dibuktikan dari detail penjualan (split / pay_later / metode null).
sales-history-reprint-stamp = CETAK ULANG
sales-history-reprint-tenders-unavailable = Rincian pembayaran tidak tersedia pada salinan ini
sales-history-nsfp-stamped = NSFP e-Faktur berhasil dicap
sales-history-pengganti-created = Faktur Pengganti dibuat ({ $number })
sales-history-statutory-issued = Faktur pajak statutori diterbitkan: { $number }
sales-history-statutory-issue-failed = Gagal menerbitkan faktur pajak statutori
# Bagian e-Faktur / statutori di panel detail: lihat sales.ftl.
sales-history-efaktur-meta = NSFP: { $nsfp } | Kode: { $kode }
sales-history-efaktur-empty = Belum ada e-Faktur (belum dicap)
sales-history-efaktur-create-pengganti = Buat Faktur Pengganti
sales-history-efaktur-input-nsfp = Masukkan NSFP e-Faktur
sales-history-statutory-title = Faktur Pajak Statutori
sales-history-statutory-issued-badge = Diterbitkan
sales-history-statutory-empty = Belum ada faktur pajak statutori diterbitkan
sales-history-statutory-issue = Terbitkan Faktur Pajak
sales-history-lines-title = Item Baris
sales-history-line-sku = SKU
sales-history-line-name = Nama
sales-history-line-qty = Jml
sales-history-line-unit-price = Harga Satuan
sales-history-line-total = Total
sales-history-line-cost = HPP
sales-history-line-margin = Margin
sales-history-line-margin-pct = Margin %
sales-history-line-tax = Pajak
# F2-7 — lencana stempel audit: tampil pada baris pajak detail saat core
# menandai penjualan dihitung dari estimasi pajak yang tidak segar.
sales-history-tax-estimated-badge = Estimasi
sales-history-status-all = Semua
sales-history-status-completed = Selesai
sales-history-status-active = Sedang berjalan
sales-history-status-pending = Tertunda
sales-history-status-voided = Dibatalkan
sales-history-status-unknown = Status tidak dikenal
sales-history-export-csv = Ekspor CSV
sales-history-search-label = Cari
sales-history-status-label = Status
sales-history-from-label = Dari
sales-history-to-label = Ke
sales-history-cashier-label = Kasir
sales-history-cashier-all = Semua Kasir
sales-history-clear-filters = Hapus filter
sales-history-prev-page = ← Sebelumnya
sales-history-next-page = Berikutnya →
sales-history-per-page-label = Per halaman
sales-history-void-title = Batalkan Pesanan
sales-history-void-desc = Ini akan membatalkan pesanan { $id } sebesar { $amount } dan mengembalikan stok. Tindakan ini tidak dapat dibatalkan.
sales-history-void-reason-label = Alasan pembatalan
sales-history-void-cancel = Batal
sales-history-void-confirm = Konfirmasi Pembatalan
sales-history-void-progress = Membatalkan…
sales-history-action-view = Lihat
sales-history-action-void = Batalkan
sales-history-void-reason-placeholder =
    .placeholder = mis. Pembatalan pelanggan
sales-history-void-default-reason = Dibatalkan dari riwayat penjualan
sales-history-void-error = Gagal membatalkan pesanan
# Shown inside the e-Faktur stamp modal when the NSFP write fails (ERR-10).
sales-history-stamp-error = Gagal membubuhkan NSFP e-Faktur
# Kerangka dialog pembubuhan (round 211). ISINYA sudah berbahasa Indonesia —
# "Masukkan 13-digit Nomor Seri Faktur Pajak ... diterbitkan oleh DJP Coretax",
# serta sepuluh opsi Kode Transaksi di bawahnya — sementara judul, tombol tutup,
# placeholder, label pratinjau, dan kedua aksinya masih literal Inggris di
# dialog yang sama. Kunci-kunci ini menutup ketidakselarasan tersebut.
sales-history-efaktur = e-Faktur
sales-history-stamp-modal-aria = Bubuhkan NSFP e-Faktur
sales-history-stamp-title = Masukkan NSFP e-Faktur (DJP Coretax)
sales-history-stamp-nsfp-placeholder = mis. 2600000000123
sales-history-stamp-preview = Format Faktur Pajak:
sales-history-stamp-confirm = Bubuhkan e-Faktur
sales-history-stamp-nsfp-desc = Masukkan 13-digit Nomor Seri Faktur Pajak (NSFP) yang diterbitkan oleh DJP Coretax untuk transaksi ini.
sales-history-stamp-kode-label = Kode Transaksi (PER-11/PJ/2025)
# Toast shown when creating a Faktur Pengganti fails.
sales-history-pengganti-error = Gagal membuat Faktur Pengganti
sales-history-export-id = ID Penjualan
sales-history-export-date = Tanggal
sales-history-export-total = Total
sales-history-export-items = Item
sales-history-export-status = Status
sales-history-export-payment = Pembayaran
sales-history-export-cashier = Kasir
sales-history-export-sku = SKU
sales-history-export-product = Produk
sales-history-export-qty = Qty
sales-history-export-unit-price = Harga Satuan
sales-history-export-unit-cost = HPP Satuan
sales-history-export-line-margin = Margin Baris
sales-history-export-margin-pct = Margin %
sales-history-exporting = Mengekspor…
sales-history-pull-to-refresh = Tarik ke bawah untuk memperbarui
sales-history-release-to-refresh = Lepaskan untuk memperbarui

# ── Sales Dashboard ──
sales-dashboard-title = Dasbor Penjualan
sales-dashboard-daily-total = Total Harian
sales-dashboard-total-sales = Total Penjualan
sales-dashboard-total-items = Total Item
sales-dashboard-hourly-title = Penjualan Per Jam
sales-dashboard-no-data = Tidak ada data hari ini
sales-dashboard-daily-failed = Gagal memuat angka hari ini.
sales-dashboard-revenue-title = Pendapatan (14h)
sales-dashboard-category-title = Berdasarkan Kategori
sales-dashboard-heatmap-title = Jam Tersibuk
sales-dashboard-region-aria = Dasbor pelaporan
sales-dashboard-grid-aria = Widget dasbor
sales-dashboard-daily-aria = Ringkasan penjualan harian
sales-dashboard-hourly-aria = Penjualan per jam
sales-dashboard-hourly-bars-aria = Grafik penjualan per jam
sales-dashboard-category-aria = Rincian kategori
sales-dashboard-heatmap-aria = Peta panas penjualan per jam
sales-dashboard-chart-other = Lainnya
sales-dashboard-revenue-aria = Grafik pendapatan 14 hari
sales-dashboard-revenue-summary = Grafik pendapatan 14 hari: { $total } total dari { $days } hari
sales-dashboard-category-summary = Rincian kategori: { $count } kategori
sales-dashboard-heatmap-summary = Peta panas penjualan per jam: { $count } slot waktu aktif

# ── Void Orders ──
void-orders-title = Pesanan
void-orders-search-placeholder =
    .placeholder = Cari berdasarkan ID pesanan atau metode pembayaran…
void-orders-search-aria =
    .aria-label = Cari pesanan
void-orders-filter-status-aria =
    .aria-label = Saring berdasarkan status
void-orders-status-all = Semua
void-orders-status-active = Aktif
void-orders-status-completed = Selesai
void-orders-status-voided = Dibatalkan
void-orders-status-pending = Tertunda
void-orders-status-unknown = Status tidak dikenal
void-orders-retry = Coba Lagi
void-orders-empty-filtered = Tidak ada pesanan yang cocok dengan filter saat ini.
void-orders-empty-none = Belum ada pesanan tercatat.
void-orders-truncated-note = Hanya { $limit } pesanan terbaru yang dimuat. Pesanan yang lebih lama, termasuk pembatalan lama, tidak ditampilkan, jadi filter hanya mencakup baris ini.
void-orders-table-aria =
    .aria-label = Pesanan
void-orders-col-order-id = ID Pesanan
void-orders-col-date = Tanggal
void-orders-col-status = Status
void-orders-col-total = Total
void-orders-col-items = Item
void-orders-col-payment = Pembayaran
void-orders-col-actions = Tindakan
void-orders-col-actions-aria =
    .aria-label = Tindakan
void-orders-view-aria =
    .aria-label = Lihat pesanan { $id }
void-orders-view = Lihat
void-orders-void-aria =
    .aria-label = Batalkan pesanan { $id }
void-orders-void = Batalkan
void-orders-back-aria =
    .aria-label = Kembali ke daftar pesanan
void-orders-back = Kembali ke Pesanan
void-orders-not-found = Pesanan tidak ditemukan.
void-orders-go-back = Kembali
void-orders-detail-heading = Pesanan { $id }
void-orders-meta-date = Tanggal
void-orders-meta-payment = Pembayaran
void-orders-meta-total = Total
void-orders-meta-items = Item
void-orders-line-items-title = Item Baris
void-orders-line-items-aria =
    .aria-label = Item baris pesanan
void-orders-line-sku = SKU
void-orders-line-name = Nama
void-orders-line-qty = Jml
void-orders-line-unit-price = Harga Satuan
void-orders-line-total = Total
void-orders-void-section-title = Batalkan Pesanan
void-orders-void-description = Ini akan membatalkan pesanan, mengembalikan pembayaran, dan mengembalikan stok ke inventaris.
void-orders-reason-label = Alasan pembatalan
void-orders-reason-select = Pilih alasan…
void-orders-reason-placeholder =
    .placeholder = Masukkan alasan pembatalan…
void-orders-reason-aria =
    .aria-label = Alasan pembatalan kustom
void-orders-cancel = Batal
void-orders-confirm-voiding = Membatalkan…
void-orders-confirm = Konfirmasi Pembatalan
void-orders-voided-notice = Pesanan ini telah dibatalkan.
void-orders-error-load = Gagal memuat pesanan
void-orders-error-reason = Silakan pilih atau masukkan alasan pembatalan
void-orders-error-void = Gagal membatalkan pesanan
void-orders-success-voided = Pesanan berhasil dibatalkan. Stok telah dikembalikan.
void-orders-reason-cancelled = Dibatalkan oleh pelanggan
void-orders-reason-wrong-items = Item yang salah dipindai
void-orders-reason-duplicate = Pesanan duplikat
void-orders-reason-price-dispute = Sengketa harga
void-orders-reason-payment-issue = Masalah pembayaran
void-orders-reason-changed-mind = Pelanggan berubah pikiran
void-orders-reason-manager-override = Kewenangan manajer
void-orders-reason-other = Alasan lain…

# ── Refund ──
refund-title = Proses Pengembalian Dana
refund-done-title = Pengembalian Dana Diproses
refund-done-amount = Dikembalikan: { $amount }
refund-done = Selesai
refund-dialog-aria = Proses pengembalian dana
refund-close-aria =
    .aria-label = Batal pengembalian dana
refund-sale-id = Penjualan: { $id }
refund-sale-total = Total: { $amount }
refund-sale-date = Tanggal: { $date }
refund-items-title = Pilih Item untuk Dikembalikan
refund-item-aria =
    .aria-label = Kembalikan { $sku }
refund-qty-decrease-aria =
    .aria-label = Kurangi jumlah pengembalian
refund-qty-increase-aria =
    .aria-label = Tambah jumlah pengembalian
refund-reason-label = Alasan *
refund-reason-placeholder =
    .placeholder = mis. Pelanggan berubah pikiran
refund-reason-aria = Alasan pengembalian
refund-note-label = Catatan (internal)
refund-note-placeholder =
    .placeholder = Catatan internal opsional
refund-note-aria = Catatan pengembalian
refund-total-label = Total Pengembalian
# Shown when the paid total carries tax/tip/service the per-line refund cannot return.
refund-charges-not-included = { $amount } pajak dan biaya tambahan tidak ikut dikembalikan di sini.
refund-cancel = Batal
refund-submit = Proses Pengembalian Dana
refund-error = Pengembalian dana gagal

# Sales History Refund Line Items
refund-previous-refunds = Pengembalian Sebelumnya
refund-line-sku = SKU
refund-line-qty = Jml
refund-line-total = Total
refund-action-refund = Kembalikan
# en: Refunded. Past participle of the verb this bundle already uses for the action
# (refund-action-refund = Kembalikan) and the same word sales.id.ftl uses for the en
# label "Refunded: { $amount }" at refund-done-amount.
refund-status-refunded = Dikembalikan
# en: Refunds for this sale could not be loaded. "bisa" is the conditional form the
# bundle uses for a capability that did not come through (see app-error-offline).
refund-history-unknown = Pengembalian untuk penjualan ini tidak dapat dimuat
# en: Cost and margin for this sale could not be loaded.
margin-history-unknown = Biaya dan margin untuk penjualan ini tidak dapat dimuat
# en: Cost and margin could not be read for N sales; those rows are exported
# without them. The number is SALES, not lines; see the note on the en key for
# why there is no .count attribute.
sales-history-export-margins-unknown = Biaya dan margin tidak dapat dibaca untuk { $count } penjualan; baris tersebut diekspor tanpa kolom itu
# en: Cashier names could not be loaded; the Cashier filter is therefore empty and
# the table shows a dash where a name would be. See the note on the en key.
sales-history-staff-unknown = Nama kasir tidak dapat dimuat

# Item Modifier Modal
modifier-no-options = Tidak ada opsi tersedia
modifier-group-impossible = { $group } meminta { $min } pilihan, tetapi hanya { $available } yang tersedia — minta manajer memperbaiki grup opsi ini.
modifier-free = Gratis
modifier-base-price = Harga dasar
modifier-addons = Tambahan
modifier-total = Total
modifier-add-to-cart = Tambah ke Keranjang
modifier-dialog-aria = Sesuaikan { $productName }

# ── EOD Report ──
eod-title = Laporan Akhir Hari
eod-cashier-shifts = Shift Kasir
eod-shift-active = Shift sedang berlangsung
eod-shift-active-since = Shift aktif sejak
eod-opening-balance = Saldo awal
eod-sales-this-shift = Penjualan shift ini
eod-closed-shifts = Shift Ditutup Hari Ini
eod-col-opened = Dibuka
eod-col-closed = Ditutup
eod-col-opening = Awal
eod-col-counted = Dihitung
eod-col-expected = Diharapkan
eod-col-diff = Selisih
eod-total = Total
eod-tag-over = Lebih
eod-tag-short = Kurang
eod-cash-reconciliation = Rekonsiliasi Tunai
eod-cash-total-opening = Total awal
eod-cash-total-counted = Total dihitung
eod-cash-total-expected = Total diharapkan
eod-cash-net-diff = Selisih bersih
eod-refresh = Segarkan
eod-refresh-aria = Segarkan laporan
eod-printing = Mencetak…
eod-print = Cetak
eod-print-aria = Cetak laporan EOD
eod-print-success = Laporan EOD berhasil dikirim ke printer
eod-close-shift-btn = Tutup Shift
eod-close-shift-aria = Tutup shift aktif
eod-shift-closed-success = Shift berhasil ditutup
eod-close-modal-title = Tutup Shift Aktif
eod-close-counted-label = Hitungan uang tunai di laci
eod-close-counted-placeholder =
    .placeholder = mis. 150000
eod-close-notes-label = Catatan (opsional)
eod-close-notes-placeholder =
    .placeholder = Catatan mengenai shift ini…
eod-close-confirm = Tutup Shift
eod-close-closing = Menutup…
eod-error = { $error }
eod-error-fallback = Gagal memuat laporan
eod-retry = Coba Lagi
eod-empty-title = Tidak ada data penjualan untuk hari ini.
eod-empty-sub = Penjualan akan muncul di sini setelah transaksi selesai.
eod-kpi-revenue = Total Pendapatan
eod-kpi-revenue-sub = { $count } penjualan selesai
eod-kpi-average = Rata-rata Penjualan
eod-kpi-average-sub = per transaksi
eod-kpi-voids = Pembatalan
eod-kpi-voids-sub = { $amount } dibatalkan
eod-kpi-discounts = Diskon Diterapkan
eod-kpi-discounts-sub = { $count } penjualan dengan diskon
eod-kpi-discounts-none = Tidak ada diskon diterapkan
eod-payment-breakdown = Rincian Pembayaran
eod-payment-empty = Tidak ada data pembayaran
eod-payment-count = { $count } transaksi
eod-payment-bar-aria = { $method }: { $pct }% dari pendapatan
eod-hourly-title = Penjualan Per Jam
eod-hourly-empty = Tidak ada data per jam
eod-hourly-chart-aria = Grafik batang penjualan per jam
eod-hour-bar-aria-sales = { $hour }:00 — { $count } penjualan, { $amount }
eod-hour-bar-aria-none = { $hour }:00 — Tidak ada penjualan
eod-summary-title = Ringkasan Hari Ini
eod-summary-completed = Penjualan Selesai
eod-summary-revenue = Total Pendapatan
eod-summary-voided-sales = Penjualan Dibatalkan
eod-summary-voided-value = Nilai Pembatalan
eod-summary-discounts = Penjualan dengan Diskon
eod-summary-payment-methods = Metode Pembayaran Digunakan
eod-summary-piutang-collections = Penerimaan Piutang
eod-payment-piutang-collections = Penerimaan Piutang
eod-payment-pay-later = Bayar Nanti (Piutang)
eod-csv-col-metric = Metrik
eod-csv-col-value = Nilai
eod-csv-row-date = Tanggal
eod-csv-row-payment = Pembayaran — { $method }
eod-csv-row-hour = Jam { $hour }:00

# ── Cart ──
cart-title = Keranjang
cart-empty = Keranjang kosong
cart-line-remove = Hapus
cart-total-label = Total
sale-pay-button = Bayar
pos-cart-empty-subtitle = Ketuk item menu untuk memulai pesanan
pos-cart-pay = Tagih
pos-bundle-expanded =
    { $count ->
        [one] Bundel "{ $name }" ditambahkan — 1 item ke keranjang
       *[other] Bundel "{ $name }" ditambahkan — { $count } item ke keranjang
    }
pos-no-barcode-match = Tidak ada produk atau bundel yang cocok dengan barcode ini
pos-close-shift-cart-error = Selesaikan atau kosongkan penjualan saat ini sebelum menutup shift.
pos-close-shift-open-tab-error = Masih ada tagihan terbuka pelanggan di terminal ini. Selesaikan atau pindahkan tagihan tersebut sebelum menutup shift.
pos-close-shift-failed = Gagal menutup shift
pos-scanner-error = Kesalahan pemindai: { $detail }
# Lihat `pos-barcode-lookup-failed` di sales.ftl: pencarian barcode GAGAL (IPC/jaringan),
# berbeda dari `pos-no-barcode-match` yang artinya kode tersebut memang tidak ada.
pos-barcode-lookup-failed = Tidak dapat memeriksa barcode ini — silakan coba lagi
pos-toast-receipt-settings-failed = Gagal memuat pengaturan nota

# ── Payment (remaining) ──
payment-dialog-aria =
    .aria-label = Pembayaran
payment-close-aria =
    .aria-label = Batal pembayaran
payment-done-title = Penjualan Selesai
payment-change-label = Kembalian
payment-total-due = Total Tagihan
payment-currency-aria =
    .aria-label = Mata uang tagihan
payment-currency-label = Mata Uang Tagihan
payment-currency-select-aria =
    .aria-label = Pilih mata uang tagihan
payment-exchange-aria =
    .aria-label = Informasi nilai tukar
payment-exchange-rate = Nilai tukar
payment-rate-source = Sumber nilai
payment-rate-timestamp = Waktu nilai
payment-rate-source-manual = manual
payment-rate-unknown = Tidak dapat memuat nilai tukar untuk pasangan ini
payment-rate-unavailable = Tidak ada nilai tukar untuk pasangan mata uang ini
payment-receipt-currency-aria =
    .aria-label = Informasi mata uang nota
payment-charged-in = Ditagih dalam
payment-default-currency = Mata uang default
payment-base-amount = Jumlah dasar
payment-charge-amount = Jumlah tagihan
payment-method-label = Metode Pembayaran
payment-method-cash = Tunai
payment-method-card = Kartu
payment-method-card-debit = Kartu Debit
payment-method-card-credit = Kartu Kredit
payment-method-qris = QRIS
payment-method-qris-manual = QRIS Manual
payment-method-bank-transfer = Transfer Bank
payment-method-ewallet = Dompet Digital
payment-method-pay-later = PayLater
payment-method-credit = Kredit
payment-method-gift-card = Kartu Hadiah
payment-method-card-giro = Kartu / Giro
payment-method-qris-ewallet = QRIS / E-Wallet
# Kolom catatan pada pelunasan kasbon (round 211).
kasbon-pay-note = Catatan
kasbon-pay-note-placeholder = Catatan opsional
payment-method-other =
    .aria-label = Metode pembayaran lain
payment-other-placeholder =
    .placeholder = Lainnya…
    .aria-label = Nama metode pembayaran lain
payment-tendered-input =
    .placeholder = 0,00
    .aria-label = Jumlah dibayar
payment-quick-tender-aria = Bayar { $amount }
payment-tender-exact-aria =
    .aria-label = Bayar tepat
payment-tender-exact = Tepat
payment-change = Kembalian
payment-insufficient = Jumlah tidak mencukupi
payment-tender-unreadable = Periksa jumlahnya — gunakan pemisah ribuan dan desimal yang biasa dipakai toko
payment-qris-description = Hasilkan kode QR QRIS untuk dipindai pelanggan dengan aplikasi pembayaran mereka.
payment-qris-pay = Bayar dengan QR
payment-qris-dynamic-pay = Bayar dengan QR dinamis
payment-qris-countdown = Kadaluarsa dalam { $seconds } detik
payment-qris-expired-title = Kode QR telah kadaluarsa
payment-qris-reissue = Buat QR baru
payment-qris-cancel = Batalkan pembayaran
payment-qris-auto-charge-failed = Penagihan QRIS Otomatis gagal: { $reason }
payment-qris-auto-no-payload = Gerbang pembayaran tidak mengembalikan muatan QR
payment-qris-auto-cancelled = Pembayaran QRIS dibatalkan — penjualan tertunda dibatalkan
payment-qris-gateway-failed = Pembayaran QR gagal — periksa terminal dan coba lagi

# Aliran kartu EDC (agents-3 3.2)
payment-edc-description = Tagih total pada terminal kartu yang terhubung — tempel, masukkan, atau gesek.
payment-edc-pay = Bayar dengan terminal kartu
payment-edc-preflight = Memeriksa terminal kartu…
payment-edc-waiting = Silakan tempel, masukkan, atau gesek kartu…
payment-edc-declined = Kartu ditolak
payment-edc-not-ready = Terminal kartu belum siap ({ $status })
payment-edc-failed = Pembayaran kartu gagal: { $reason }
payment-edc-dismiss = Kembali ke pembayaran

# Lihat komentar versi en: dua bacaan terpisah dengan izin terpisah.
payment-currency-list-unknown = Daftar mata uang yang didukung tidak dapat dimuat
payment-default-currency-unknown = Mata uang default toko ini tidak dapat dimuat
payment-edc-select-terminal = Pilih Terminal Kartu
payment-toast-customers-failed = Gagal memuat pelanggan
payment-toast-loyalty-failed = Gagal memuat akun loyalitas
payment-toast-points-value-failed = Gagal memuat nilai poin
payment-toast-kds-failed = Pembayaran berhasil, tetapi tiket dapur gagal dibuat — beri tahu dapur secara manual
payment-toast-loyalty-redeem-failed = Pembayaran berhasil, tetapi poin loyalitas TIDAK dipotong — perbaiki poin pelanggan secara manual
payment-toast-print-failed = Tidak ada yang tercetak — periksa bahwa printer sudah diatur dan dapat dijangkau
payment-toast-receipt-unavailable = Pembayaran berhasil, tetapi struk gagal disiapkan — penjualan tersimpan, periksa riwayat penjualan untuk mencetak ulang
payment-toast-stock-warning = Peringatan stok: { $product } (dipesan { $requested }, tersedia { $available })
payment-toast-invoice-issued = Faktur pajak berhasil diterbitkan
payment-toast-invoice-failed = Gagal menerbitkan faktur pajak
payment-toast-finalize-failed = Penjualan gagal diselesaikan — periksa riwayat penjualan dan selesaikan secara manual
payment-toast-void-failed = Penjualan tertunda TIDAK bisa dibatalkan — masih terbuka dan harus dibersihkan secara manual
payment-toast-receivable-failed = Pembayaran berhasil, tetapi catatan piutang gagal dibuat — catat secara manual
payment-pay-later-select-customer = Pilih Pelanggan untuk Kasbon
payment-pay-later-customer-desc = Kasbon mencatat piutang atas nama akun pelanggan.
payment-pay-later-open-search = Pilih Pelanggan
payment-pay-later-loading = Memuat saldo kasbon...
payment-pay-later-outstanding = Saldo Kasbon Saat Ini
payment-pay-later-invoices = Tagihan Belum Lunas
payment-pay-later-overdue = Ada Kasbon Jatuh Tempo
payment-pay-later-projected = Total Kasbon Baru
payment-pay-later-unknown-debt = Saldo kasbon pelanggan tidak dapat dibaca. Pemeriksaan batas kredit dilewati — coba lagi sebelum menyetujui penjualan kredit ini.
payment-pay-later-limit-warning = Peringatan: Total kasbon melebihi batas kredit pelanggan.
payment-customer-placeholder = mis. John Doe
payment-loyalty-points-aria = Poin
payment-search-customers-aria = Cari pelanggan
payment-search-customers-placeholder = Cari berdasarkan nama, telepon, atau email...
payment-split-title = Pembayaran Terpisah
payment-split-ways-label = Bagi Rata:
payment-split-ways-aria = Bagi rata { $count } orang
payment-split-evenly = Bagi Rata
payment-split-add = + Tambah Pembagian
payment-split-method-cash = Tunai
payment-split-method-card = Kartu
payment-split-other-placeholder =
    .placeholder = Lainnya
    .aria-label = Nama metode pembayaran lain
payment-split-amount-placeholder =
    .placeholder = 0,00
    .aria-label = Jumlah pembagian
payment-split-remove-aria = Hapus pembagian
    .aria-label = Hapus pembagian
payment-split-remaining = Sisa
payment-split-toggle = Bagi pembayaran antar metode
payment-cancel = Batal
payment-open-bill = Tagihan Terbuka
payment-credit-sale = Penjualan Kredit
payment-credit-disabled = Fasilitas kredit toko saat ini dinonaktifkan di Pengaturan.
payment-credit-limit-exceeded = Total penjualan melebihi batas kredit maksimal.
payment-credit-settings-unavailable = Pengaturan kredit tidak dapat dimuat — batas kredit toko tidak dapat diperiksa.
payment-customer-name = Nama Pelanggan
payment-customer-change = Ganti
payment-customer-select = Pilih Pelanggan
payment-customer-remove-aria = Hapus pelanggan
payment-loyalty-use-points = Gunakan Poin
payment-loyalty-points-label = Poin
payment-loyalty-discount-label = Diskon: -{ $amount }
# LOYALTY-TENDER-NOT-IN-SALE-01: poin hanya bisa dipakai bersama pembayaran tunai.
payment-points-cash-only = Poin loyalti baru bisa dipakai dengan pembayaran tunai. Pilih tunai, atau hapus poinnya.
payment-customer-search-heading = Pilih Pelanggan
payment-customer-search-empty = Tidak ada pelanggan
payment-complete = Selesaikan
payment-retry-aria =
    .aria-label = Coba lagi pembayaran
payment-retry = Coba Lagi

# ── Shift (remaining) ──
pos-open-bill-title = Tagihan Terbuka
pos-shift-close-aria = Tutup shift saat ini
pos-shift-open-aria = Buka shift baru

# ── Spinner ──

# ── Retail POS load error / retry ──
retail-load-error = Gagal memuat produk. Menampilkan data demo.
retail-load-error-unavailable = Gagal memuat produk. Periksa koneksi lalu coba lagi.
retail-load-error-retry-aria = Coba lagi memuat produk

# ── Retail POS screen ──
retail-store-name-fallback = TOKO
retail-shift-label = Shift
retail-no-shift = Tidak ada shift
retail-shift-unknown = Shift tidak diketahui
retail-search-placeholder = Cari produk…
retail-search-clear-aria = Hapus pencarian
retail-no-products = Tidak ada produk
retail-no-products-match = Tidak ada produk yang cocok
retail-no-products-in-category = Tidak ada produk di kategori ini
retail-products-loading = Memuat produk…
retail-store-logo-alt = Logo toko
retail-sku-label = SKU
retail-sku-placeholder = Scan atau ketik barcode / SKU
retail-sku-go = CARI
retail-cart-items =
    { $count ->
        [one] { $count } item
       *[other] { $count } item
    }
retail-undo-items-removed =
    { $count ->
        [one] { $count } item dihapus
       *[other] { $count } item dihapus
    }
retail-total-discount = Diskon { $percent }%
retail-total-tax = PPN
retail-discount-button = Diskon
retail-resume-button = Lanjutkan
retail-credit-reminders = Piutang ({ $count })
retail-fn-void = Batal
retail-fn-diskon = Diskon
retail-fn-cari = Cari
retail-fn-history = Riwayat
retail-fn-pelanggan = Pelanggan
retail-fn-stok = Stok
retail-fn-shift = Shift
retail-fn-options = Opsi
retail-open-shift-opening-label = Saldo awal (Rp)
retail-open-shift-opening = Membuka…
retail-shift-closed-cash-sales = Penjualan Tunai:
retail-credit-reminders-title = Pengingat Piutang
retail-reminder-dismiss-aria = Tutup notifikasi
retail-reminder-low-stock-aria = Lihat { $count } produk stok menipis
retail-reminder-credit-aria = Lihat { $count } penjualan kredit
retail-reminder-held-cart-aria = Lihat { $count } pesanan ditahan
retail-held-cart-reminders =
    { $count ->
        [one] { $count } pesanan ditahan
       *[other] { $count } pesanan ditahan
    }
retail-credit-no-outstanding = Tidak ada piutang
retail-credit-col-customer = Pelanggan
retail-credit-col-amount = Jumlah
retail-credit-col-date = Tanggal
retail-credit-settle = Bayar
retail-clear-cart-title = Hapus Keranjang
retail-clear-cart-confirm =
    Hapus { $count ->
        [one] { $count } item dari keranjang?
       *[other] { $count } item dari keranjang?
    }
retail-clear-cart-clear = Hapus
retail-discount-title = Diskon
retail-discount-pct-tab = %
retail-discount-rp-tab = Rp
retail-discount-pct-label = Diskon (%)
retail-discount-rp-label = Diskon (Rp)
retail-customer-search-title = Pilih Pelanggan
retail-customer-search-placeholder = Cari berdasarkan nama, telepon, atau email…
retail-customer-search-loading = Memuat…
retail-customer-search-empty = Tidak ada pelanggan
retail-customer-clear = Hapus
retail-qty-total = Total:
retail-qty-picker-title = Pilih Jumlah
retail-qty-add = Tambah
retail-qty-backspace-aria = Hapus
retail-qty-input-aria = Jumlah
retail-qty-decrement-aria = Kurangi jumlah
retail-qty-increment-aria = Tambah jumlah
retail-shortcuts-title = Pintasan Keyboard
retail-shortcut-pay = Bayar / Charge
retail-shortcut-clear = Hapus keranjang (Void)
retail-shortcut-discount = Diskon
retail-shortcut-hold = Tahan / Lanjutkan
retail-shortcut-sku = Fokus input SKU
retail-shortcut-shift = Buka / Tutup shift
retail-shortcut-options = Opsi
# Restaurant POS keyboard shortcuts — manifest kunci di features/restaurant/restaurantShortcuts.ts.
# Dipilih terpisah dari RETAIL_SHORTCUTS (F1-F12, ?, Ctrl+K, Ctrl+L, Esc) dan dari F10 global
# milik AppShell, sehingga tidak mem-bayangi pintasan retail atau shell yang sedang berjalan.
restaurant-shortcut-send-kitchen = Kirim ke dapur
restaurant-shortcut-print-bill = Cetak bill
restaurant-shortcut-split-bill = Pisah bill
restaurant-shortcut-save-tab = Simpan tab
restaurant-shortcut-open-tables = Buka daftar meja
restaurant-shortcuts-help-title = Pintasan papan tipe
retail-shortcut-list = Daftar pintasan
retail-shortcut-close = Tutup modal / Opsi
retail-shortcut-credit = Pengingat kredit
retail-shortcut-low-stock = Filter produk stok menipis
retail-toast-failed-settings = Gagal memuat pengaturan toko
retail-toast-open-shift-first = Buka shift terlebih dahulu
retail-toast-order-held = Pesanan ditahan
retail-toast-failed-hold = Gagal menahan pesanan
retail-toast-failed-resume = Gagal melanjutkan pesanan
retail-toast-corrupt-cart = Data pesanan ditahan rusak dan telah dihapus
retail-toast-sale-complete = Transaksi selesai
retail-toast-credit-settled = Piutang dibayar
retail-toast-failed-settle = Gagal membayar piutang
retail-toast-failed-open-shift = Gagal membuka shift
retail-toast-failed-load-held = Gagal memuat pesanan ditahan
retail-toast-held-cart-deleted = Pesanan ditahan dihapus
retail-toast-failed-delete-held = Gagal menghapus pesanan ditahan
retail-toast-failed-cart = Gagal membuat keranjang penjualan
retail-toast-no-cart = Tidak ada keranjang penjualan aktif
retail-override-btn = Ganti Harga
retail-cart-course-aria = Kursus untuk { $name }
retail-cart-modifier-aria = Modifikasi untuk { $name }
retail-cart-modifier-btn = Modifikasi
retail-override-aria = Ganti harga untuk { $name }
retail-serial-placeholder = No. Seri
retail-serial-aria = Nomor seri untuk { $name }
retail-held-carts-title = Pesanan Ditahan
retail-held-carts-empty = Tidak ada pesanan ditahan
retail-fn-bar-aria = Bilah fungsi
retail-page-nav-aria = Halaman produk
retail-page-prev-aria = Halaman sebelumnya
retail-page-next-aria = Halaman berikutnya
retail-cart-qty-decrease-aria = Kurangi jumlah { $sku }
retail-cart-qty-increase-aria = Tambah jumlah { $sku }
retail-cart-remove-aria = Hapus { $sku } dari keranjang
retail-toast-insufficient-stock = Stok tidak mencukupi untuk { $name }
retail-toast-customers-failed = Gagal memuat pelanggan
retail-sku-not-found = Tidak ada produk yang cocok dengan SKU "{ $sku }"
retail-added-to-cart = { $name } ditambahkan
retail-no-low-stock-products = Tidak ada produk di bawah ambang stok minimum
retail-held-cart-delete-confirm = Hapus "{ $label }"? Tindakan ini tidak dapat dibatalkan.
retail-held-cart-delete-btn = Hapus
retail-low-stock-banner =
    { $count ->
        [one] { $count } produk stok menipis
       *[other] { $count } produk stok menipis
    }
retail-held-cart-delete-aria = Hapus pesanan ditahan
retail-held-cart-resume-aria = Lanjutkan pesanan
retail-held-cart-delete-title = Hapus Pesanan Ditahan
retail-fn-quick-return = Retur Cepat
retail-filtered-low-stock = Difilter: { $count } produk stok menipis
retail-filter-indicator-aria = Filter stok menipis aktif
retail-filter-clear = Hapus filter
retail-filter-clear-aria = Hapus filter stok menipis

# ── Quick Return ──────────────────────────────────────────────────────
retail-quick-return-title = Retur Cepat
retail-quick-return-desc = Pindai atau masukkan barcode struk untuk mencari transaksi retur.
retail-quick-return-placeholder = Barcode struk
retail-quick-return-aria = Input barcode struk
retail-quick-return-lookup = Cari
retail-quick-return-not-found = Transaksi tidak ditemukan untuk barcode ini
retail-quick-return-error = Gagal mencari struk
retail-resize-handle-aria = Ubah ukuran panel keranjang

# ── Retail skip-to-content ────────────────────────────────────────────
retail-skip-to-main = Lewati ke konten utama

# ── Retail POS table columns ──
retail-col-sku = SKU / Kode
retail-col-name = Nama Produk
retail-col-stock = Stok
retail-col-price = Harga
retail-col-action = Aksi
retail-product-out-of-stock = Stok habis
retail-product-add-title = Tambah ke Keranjang
retail-product-add-aria = Tambah { $name } ke keranjang
retail-product-edit-title = Edit Produk
retail-product-edit-aria = Edit { $name }
retail-product-weigh-aria = Timbang { $name }
retail-edit-modal-close-aria =
    .aria-label = Tutup

# ── Edit Product Modal ──
retail-edit-product-title = Edit Produk
retail-edit-field-sku = SKU / Kode
retail-edit-field-name = Nama Produk
retail-edit-field-price = Harga ({ $currency })
retail-edit-field-stock = Jumlah Stok
retail-edit-field-low-stock = Ambang Stok Menipis
retail-edit-field-high-stock = Ambang Stok Tinggi
retail-edit-save = Simpan Perubahan
retail-edit-cancel = Batal
retail-course-none = Tidak ada
retail-edit-btn-aria = Edit produk { $name }

# ── Add Category / Add Product Modals ──
retail-categories-aria = Kategori produk
retail-add-category-btn = + Kategori
retail-add-category-btn-aria = Tambah kategori baru
retail-add-category-btn-title = Tambah kategori baru
retail-add-category-title = Tambah Kategori
retail-add-category-field-name = Nama Kategori
retail-add-category-name-placeholder = mis. Penyimpanan, Periferal, Aksesoris
retail-add-product-btn = + Produk
retail-add-product-btn-aria = Tambah produk baru
retail-add-product-btn-title = Tambah produk baru
retail-add-product-title = Tambah Produk
retail-add-product-category-label = Kategori
retail-add-product-name-placeholder = mis. Logitech G Pro X Wireless Mouse
retail-sku-lookup-aria = Cari berdasarkan SKU

# ── Retail POS table columns (ADR #36 D4) ──
retail-col-barcode = Barcode
retail-col-category = Kategori
retail-col-brand = Merek
retail-col-rack = Rak
retail-col-notes = Catatan
retail-col-popularity = Populer
retail-col-popularity-title = Urutkan berdasarkan popularitas
retail-col-hide-inactive = Sembunyikan produk nonaktif
retail-col-toggle-btn = Kolom
retail-col-toggle-title = Tampilkan / sembunyikan kolom
retail-col-toggle-aria = Pilih kolom yang terlihat

# ── Retail view-mode toggle (spec 0046b §3.5) ──
retail-view-grid-label = Grid
retail-view-text-label = Teks
retail-view-grid-title = Tampilkan produk sebagai grid gambar
retail-view-text-title = Tampilkan produk sebagai tabel teks

# ── Retail product attributes (ADR #36 D5) ──
retail-edit-field-cost = HPP ({ $currency })
retail-edit-field-unit = Satuan
retail-edit-field-brand = Merek
retail-edit-field-rack = Rak
retail-edit-field-notes = Catatan
retail-edit-field-active = Aktif (dapat dijual)
retail-edit-cost-override-hint = Menambah stok — perbarui HPP ke harga beli terbaru
retail-toast-save-product-failed = Gagal menyimpan produk

# ── Retail row context menu (ADR #38) ──
retail-row-menu-aria = Aksi produk
retail-row-menu-view-images = Lihat gambar produk

# ── Product Lookup rack (ADR #36 D6) ──
product-lookup-rack-title = Posisi rak

# ── Scale indicator widget ────────────────────────────────────────────────────
scale-indicator-aria = Indikator timbangan
scale-idle = Timbangan
scale-stable = Stabil
scale-unstable = …
scale-read-error = Kesalahan timbangan
scale-weigh-add = Timbang & Tambah
scale-weigh-add-aria = Timbang & tambah { $name }
scale-weigh-added = Ditambahkan { $weight }g dari { $name }
scale-target-set = { $name } dipilih untuk ditimbang
scale-clear-aria = Hapus target timbangan

# ── Gift Cards ─────────────────────────────────────────────────────
gift-cards-status-all = Semua Status
gift-cards-status-active = Aktif
gift-cards-status-frozen = Dibekukan
gift-cards-status-redeemed = Ditukarkan
gift-cards-status-expired = Kedaluwarsa
gift-cards-info-initial-balance = Saldo Awal
gift-cards-info-issued = Diterbitkan
gift-cards-info-expires = Kedaluwarsa
gift-cards-freeze = Bekukan
gift-cards-unfreeze = Buka Bekuan
gift-cards-top-up = Top Up
gift-cards-confirm-topup = Konfirmasi Top-Up
gift-cards-cancel-topup = Batal
gift-cards-recent-transactions = Transaksi Terbaru
gift-cards-txn-type = Tipe
gift-cards-txn-amount = Jumlah
gift-cards-txn-balance = Saldo
gift-cards-txn-notes = Catatan
gift-cards-txn-date = Tanggal

# C2.2: QRIS adalah fitur Plus+ — ajakan tingkatkan paket di modal pembayaran.
payment-qris-upgrade-required = Pembayaran QRIS tidak tersedia pada status langganan Anda saat ini. Periksa paket Anda untuk menerima QRIS.
payment-qris-upgrade-cta = Lihat paket

# ── Receipt Preview ──
receipt-preview-aria = Pratinjau Struk
receipt-preview-store-name = Toko kasir.mu
receipt-preview-col-item = Item
receipt-preview-col-qty = Jum
receipt-preview-col-price = Harga
receipt-preview-col-total = Total
receipt-preview-subtotal = SUBTOTAL:
receipt-preview-discount = DISKON:
receipt-preview-tip = TIP:
receipt-preview-service-charge = SERVICE CHARGE:
receipt-preview-tax = PAJAK:
receipt-preview-total = TOTAL:
receipt-preview-change = KEMBALIAN:
receipt-preview-qr-label = Scan untuk bayar
receipt-preview-qr-aria = Kode QR pembayaran
receipt-preview-thanks = Terima kasih atas pembelian Anda!
receipt-preview-skip = Lewati
receipt-preview-print = Cetak Struk
receipt-preview-issue-invoice = Terbitkan Faktur Pajak
receipt-preview-table-number = Meja: { $table }
receipt-preview-invoice-number = No. Faktur: { $number }
receipt-preview-item-tax = Pajak: { $amount }

# ── Sales History ARIA (remaining) ──
sales-history-search-placeholder =
    .placeholder = Cari ID penjualan, pembayaran, kasir…
sales-history-search-aria =
    .aria-label = Cari penjualan
sales-history-filter-aria =
    .aria-label = Saring penjualan
sales-history-status-filter-aria =
    .aria-label = Saring berdasarkan status
sales-history-date-from-aria =
    .aria-label = Dari tanggal
sales-history-date-to-aria =
    .aria-label = Ke tanggal
sales-history-cashier-aria =
    .aria-label = Saring berdasarkan kasir
sales-history-table-aria =
    .aria-label = Riwayat penjualan
sales-history-prev-aria =
    .aria-label = Halaman sebelumnya
sales-history-next-aria =
    .aria-label = Halaman berikutnya
sales-history-per-page-aria =
    .aria-label = Hasil per halaman
sales-history-void-overlay-aria =
    .aria-label = Batalkan pesanan
sales-history-void-reason-aria =
    .aria-label = Alasan pembatalan
sales-history-detail-overlay-aria =
    .aria-label = Detail penjualan
sales-history-detail-close-aria =
    .aria-label = Tutup
sales-history-lines-aria =
    .aria-label = Item baris penjualan
sales-history-pagination-aria =
    .aria-label = Paginasi
sales-history-void-close-aria =
    .aria-label = Tutup dialog pembatalan
sales-history-refund-lines-aria =
    .aria-label = Item baris pengembalian

# ── Payment (remaining) ──
payment-customer-name-aria =
    .aria-label = Nama pelanggan untuk tagihan terbuka

# Daily Sales Dashboard — Free tier lock (C2.2, §6)
daily-dashboard-locked-title = Dasbor Penjualan Harian
daily-dashboard-locked-message = Lihat total pendapatan harian, jumlah penjualan, dan rincian item dalam sekilas. Fitur ini tersedia di Plus ke atas.
daily-dashboard-locked-cta = Upgrade ke Plus


pos-promotions-dialog-aria = Pemilih promosi
pos-promotions-close-aria = Tutup promosi
pos-promotions-title = Promosi
pos-promotions-loading = Memuat promosi…
pos-promotions-empty = Tidak ada promosi aktif
pos-promotions-load-failed = Gagal memuat promosi
pos-promotions-value-percent = Diskon { $value }%
pos-promotions-value-fixed = Potongan { $value }
pos-promotions-value-bxgy = Beli X dapat Y
pos-promotions-not-applicable = Belum dapat diterapkan di kasir
pos-promotions-min-order = Butuh pesanan minimum { $min }
pos-promotions-applied = Promosi diterapkan: { $name }
pos-promotions-toggle-aria = Aktif/nonaktifkan promosi { $name }
pos-promotions-selected-count = { $count } dipilih
pos-promotions-apply-selected = Terapkan promosi
pos-promotions-unavailable-aria = Promosi { $name } tidak dapat diterapkan

# ── Product image editor (spec 0046b §3.2–3.3) ──
retail-edit-image-title = Gambar Produk
retail-edit-image-primary = Gambar utama
retail-edit-image-alternatives = Gambar tambahan
retail-edit-image-set = Atur Gambar
retail-edit-image-set-aria = Pilih gambar baru untuk { $name }
retail-edit-image-set-alt-aria = Pilih gambar tambahan { $slot } untuk { $name }
retail-edit-image-replace = Ganti
retail-edit-image-replace-aria = Ganti gambar untuk { $name }
retail-edit-image-clear = Hapus
retail-edit-image-clear-aria = Hapus gambar untuk { $name }
retail-edit-image-clear-alt-aria = Hapus gambar tambahan { $slot } untuk { $name }
retail-edit-image-uploading = Mengunggah gambar…
retail-edit-image-error = Gagal memperbarui gambar. Coba lagi.
retail-edit-image-menu-note = Item menu selalu memiliki tepat satu gambar.
retail-edit-image-alt = Gambar { $name } { $slot }

# ── Cart line kitchen notes ──
pos-cart-line-add-note = Tambah Catatan
pos-cart-line-edit-note = Ubah Catatan
pos-cart-line-note-title = Permintaan Khusus
pos-cart-line-note-placeholder = cth. Tanpa bawang, kurangi es, alergi...
pos-cart-line-note-clear = Hapus

# ── Save Tab / Open Bills integration ──
pos-cart-save-tab = Simpan Tagihan
pos-cart-update-tab = Perbarui Tagihan
pos-cart-update-tab-aria = Perbarui tagihan terbuka untuk meja ini
pos-cart-customer-label = Pelanggan
pos-cart-customer-placeholder = Nama (opsional)...
pos-cart-customer-aria = Nama pelanggan (opsional)
pos-cart-new-tab = Tagihan Baru
pos-cart-guest-count-label = Tamu
pos-cart-order-type-dine-in = Makan di Tempat
pos-cart-order-type-takeaway = Bawa Pulang
pos-cart-order-type-delivery = Antar
pos-cart-guest-placeholder = Tamu
edit-modifiers = Ubah
pos-cart-line-customize-aria = Sesuaikan item
pos-cart-print-bill = Cetak Bill
pos-cart-print-bill-aria = Cetak bill sementara untuk diperiksa pelanggan
pos-cart-split-bill = Pisah Bill
pos-cart-split-bill-aria = Pisah bill per menu
pos-split-modal-title = Pisah Tagihan per Menu
pos-split-modal-pay-now = Bayar Pilihan Sekarang
pos-split-modal-remaining = Tetap di Tagihan
pos-split-modal-confirm-pay = Bayar Pilihan ({ $amount })
pos-split-modal-cancel = Batal
pos-toast-bill-printed = Bill dicetak untuk { $table }
pos-toast-bill-print-failed = Gagal mencetak bill
pos-cart-send-kitchen = Kirim ke Dapur
pos-cart-send-kitchen-aria = Kirim item baru ke printer dapur dan KDS
pos-toast-kitchen-dispatched = Pesanan dikirim ke dapur untuk { $table }
pos-toast-kitchen-dispatch-failed = Gagal mengirim pesanan ke dapur
pos-toast-kitchen-print-failed = Pesanan terkirim, tetapi tiket dapur tidak tercetak — periksa printer
pos-toast-bar-print-failed = Pesanan terkirim, tetapi tiket bar tidak tercetak — periksa printer
payment-toast-table-assign-failed = Transaksi berhasil, tetapi meja tidak ditandai terisi — tugaskan ulang di denah meja
pos-toast-held-cart-delete-failed = Gagal menghapus keranjang yang ditahan
pos-toast-auth-required = Silakan masuk kembali untuk melanjutkan
pos-toast-tab-balance-failed = Gagal memperbarui sisa saldo tagihan
pos-toast-drawer-opened = Laci kas terbuka
pos-toast-drawer-unconfirmed = Laci kas tidak mengonfirmasi terbuka — periksa perangkatnya
pos-line-status-sent = Terkirim
pos-line-status-new = Baru
pos-cart-tab-conflict-warning = { $terminal } sedang mengedit tagihan ini
pos-cart-tab-takeover-btn = Ambil Alih
pos-product-out-of-stock = { $name } habis (86)
pos-toast-product-not-found = Detail produk gagal dimuat
pos-toast-no-modifiers = Tidak ada pengubah (modifier) untuk item ini
pos-toast-cart-create-failed = Gagal memulai penjualan — coba lagi
pos-toast-override-recorded = Penggantian harga dicatat
pos-toast-override-failed = Gagal mencatat penggantian harga
pos-toast-no-active-cart = Tidak ada penjualan aktif untuk diubah harganya
pos-toast-open-bills-failed = Gagal memuat tagihan terbuka
pos-toast-bill-save-failed = Gagal menyimpan tagihan
pos-toast-bill-resume-failed = Gagal membuka kembali tagihan
pos-toast-tab-held-by-other = { $terminal } sedang mengerjakan tagihan ini. Minta mereka menyelesaikannya, atau gunakan Take Over pada tagihan.
# Melanjutkan tagihan LAIN di atas keranjang yang sudah berisi tagihan pertama.
# Pesanan tagihan pertama tidak boleh hilang karena salah ketuk, jadi dibatalkan.
pos-toast-resume-cart-not-empty = Selesaikan atau simpan tagihan saat ini sebelum membuka tagihan lain
# Perubahan harga ditolak karena mata uangnya berbeda dari keranjang. Keranjang
# hanya mendukung satu mata uang (MONEY-AUDIT-F1), jadi baris yang tersisa di mata
# uang lain tidak dapat dihargai ulang.
retail-toast-override-failed = Gagal menerapkan perubahan harga
pos-toast-line-price-currency-mismatch = Tidak dapat mengubah harga barang ini selama keranjang memuat mata uang lain
pos-toast-bill-saved = Tagihan untuk { $label } disimpan
pos-toast-bill-updated = Tagihan untuk { $label } diperbarui
pos-toast-printer-unconfirmed = Printer tidak mengonfirmasi cetakan — periksa perangkatnya
pos-toast-test-receipt-sent = Struk uji terkirim
pos-toast-drawer-kick-sent = Sinyal laci kas terkirim
pos-toast-drawer-unconfirmed-short = Laci kas tidak mengonfirmasi terbuka — periksa perangkatnya



# Round 212 - lanjutan round 211: label bagian course firing, dua lencana
# kegagalan panel utang, dan tombol tutup bantuan pintasan.
pos-cart-course-firing = Pengiriman Hidangan
dashboard-debt-receivables-failed = Gagal memuat piutang
dashboard-debt-payables-failed = Gagal memuat utang
restaurant-shortcuts-help-close-aria = Tutup pintasan papan tombol
# Placeholder untuk dua kolom teks bebas pada modal produk (round 212).
# "pcs / kg / box" adalah petunjuk satuan yang ditimpa operator.
retail-edit-unit-placeholder = pcs / kg / box
retail-edit-rack-placeholder = A-01
pos-discount-default-label = Diskon { $pct }%
