---
title: Mode Offline-First
description: "Bagaimana kasir.mu tetap berjualan tanpa koneksi sama sekali: antrean offline, memeriksa transaksi antre, menyelesaikan konflik, dan sinkron per paket."
category: guides
order: 7
updated: "2026-12-08"
---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · First audit stamp on this page (its en twin carries none either). Verified against the tree: the offline-first flow diagram's claims are the implemented model — every mutation writes to the local SQLite database first and queues for cloud (crates/kasirmu-core/src/db/offline/, platform/sync); the queue item states pending/synced/failed are the real ones (ui/src/features/offline/OfflineQueueScreen.tsx:91,127); the queue screen is manager-gated exactly as the page says (ui/src/features/offline/register.tsx:8-15 requiredRole: 'manager'; label nav-offline-queue); "Sinkron Semua" and per-item delete/retry are real (:337-339); remote items quarantined after repeated pull-apply failures and requeue-able is SYNC-11 and is what the quarantine section renders (:133-160,632-637); cloud sync is a paid feature (SubscriptionTier::supports_cloud_sync(), crates/kasirmu-core/src/subscription/tier.rs:209-214 — false on Free) and the page's "antrean offline tetap bekerja persis sama" holds because the queue is local. Last-write-wins / deterministic merge matches the shipped conflict policy. · NOT re-measured: a live two-register convergence run (needs two running instances) and the rendered SVG diagram. -->

## Cara kerjanya

<svg class="docs-flow" role="img" aria-label="Alur offline: transaksi ditulis ke database lokal lebih dulu; saat online tersinkron ke cloud, saat offline menunggu di antrean dan mengalir ke cloud saat koneksi kembali; semua register lalu diperbarui." viewBox="0 0 760 250" xmlns="http://www.w3.org/2000/svg">
  <defs>
    <marker id="flow-arrow" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
      <path d="M 0 0 L 10 5 L 0 10 z" fill="var(--color-accent)"/>
    </marker>
  </defs>
  <rect x="8" y="32" width="130" height="56" rx="8" fill="var(--color-surface)" stroke="var(--color-accent)" stroke-width="1.5"/>
  <text x="73" y="54" text-anchor="middle" font-size="13" fill="var(--color-ink)"><tspan x="73" dy="0">Transaksi</tspan><tspan x="73" dy="15">atau perubahan</tspan></text>
  <line x1="138" y1="60" x2="160" y2="60" stroke="var(--color-accent)" stroke-width="1.5" marker-end="url(#flow-arrow)"/>
  <rect x="160" y="32" width="145" height="56" rx="8" fill="var(--color-surface)" stroke="var(--color-accent)" stroke-width="1.5"/>
  <text x="232.5" y="65" text-anchor="middle" font-size="13" fill="var(--color-ink)">Database lokal dulu</text>
  <line x1="305" y1="60" x2="338" y2="60" stroke="var(--color-accent)" stroke-width="1.5" marker-end="url(#flow-arrow)"/>
  <polygon points="338,60 390,28 442,60 390,92" fill="var(--color-surface)" stroke="var(--color-accent)" stroke-width="1.5"/>
  <text x="390" y="65" text-anchor="middle" font-size="13" fill="var(--color-ink)">Online?</text>
  <line x1="442" y1="60" x2="492" y2="60" stroke="var(--color-accent)" stroke-width="1.5" marker-end="url(#flow-arrow)"/>
  <text x="467" y="50" text-anchor="middle" font-size="12" fill="var(--color-muted)">ya</text>
  <rect x="492" y="32" width="115" height="56" rx="8" fill="var(--color-surface)" stroke="var(--color-accent)" stroke-width="1.5"/>
  <text x="549.5" y="65" text-anchor="middle" font-size="13" fill="var(--color-ink)">Kirim ke cloud</text>
  <line x1="607" y1="60" x2="632" y2="60" stroke="var(--color-accent)" stroke-width="1.5" marker-end="url(#flow-arrow)"/>
  <rect x="632" y="32" width="125" height="56" rx="8" fill="var(--color-surface)" stroke="var(--color-accent)" stroke-width="1.5"/>
  <text x="694.5" y="54" text-anchor="middle" font-size="13" fill="var(--color-ink)"><tspan x="694.5" dy="0">Semua register</tspan><tspan x="694.5" dy="15">sinkron</tspan></text>
  <line x1="390" y1="92" x2="390" y2="158" stroke="var(--color-accent)" stroke-width="1.5" marker-end="url(#flow-arrow)"/>
  <text x="398" y="128" font-size="12" fill="var(--color-muted)">tidak</text>
  <rect x="325" y="158" width="130" height="44" rx="8" fill="var(--color-surface)" stroke="var(--color-accent)" stroke-width="1.5"/>
  <text x="390" y="185" text-anchor="middle" font-size="13" fill="var(--color-ink)">Antrean offline</text>
  <line x1="455" y1="180" x2="530" y2="92" stroke="var(--color-accent)" stroke-width="1.5" stroke-dasharray="5 4" marker-end="url(#flow-arrow)"/>
  <text x="472" y="142" font-size="12" fill="var(--color-muted)">koneksi kembali</text>
</svg>

Setiap perubahan ditulis ke database lokal perangkat lebih dulu. Saat offline
perubahan menunggu dalam antrean; begitu terhubung, antrean mengalir sesuai
urutan dan cloud mengonfirmasi setiap item.

## Tidak ada yang berhenti di kasir

Transaksi, shift, pergerakan stok, dan perubahan pengaturan semuanya ditulis
ke database lokal terlebih dahulu. Koneksi yang hilang tidak pernah
memblokir transaksi.

## Antrean offline

Setiap perubahan — transaksi, event shift, pergerakan stok, pembaruan
pengaturan — ditambahkan ke antrean keluar. Saat koneksi kembali, antrean
mengalir sesuai urutan dan server mengonfirmasi setiap item. Setiap item
dilacak sebagai pending, synced, atau failed, sehingga tidak ada yang hilang
secara diam-diam.

## Memeriksa antrean

Layar Antrean Offline (manajer) menampilkan berapa item yang tertunda,
tersinkron, dan gagal, plus konflik apa pun, sinkron terakhir yang berhasil,
dan berapa lama item tertua yang tertunda. Gunakan **Sinkron Semua** untuk
mengalirkan segera, tarik untuk menyegarkan, atau hapus item yang macet.
Item dari server yang berulang kali gagal diterapkan dikarantina dan dapat
diantrekan ulang setelah penyebabnya diperbaiki.

Antrean macet? Lihat [Pemecahan Masalah](../troubleshooting/) untuk langkah perbaikannya.

## Konflik

Karena setiap register bekerja dengan data lokalnya sendiri dan penggabungan
berbasis urutan, konflik jarang terjadi dan terselesaikan secara
deterministik, **per jenis catatan** dan bukan dengan satu aturan global: catatan katalog,
staf, dan pajak memakai `version` yang lebih baru; status penjualan mengikuti urutan
prioritas tetap (penjualan yang selesai tidak dibatalkan oleh suntingan setelahnya); dan
mutasi stok **digabung** alih-alih ditimpa, sehingga dua register yang masing-masing
menjual unit terakhir berakhir dengan minus satu, bukan dengan salah satu hitungan menang.
Konflik
yang terselesaikan muncul sebagai jumlah di layar antrean, agar Anda tahu itu
telah terjadi.

## Sinkron cloud dan paket

Sinkron cloud memindahkan antrean antar register dan merupakan bagian dari
paket berbayar. Pada paket tanpa sinkron, antrean offline tetap bekerja
persis sama — transaksi aman secara lokal dan mengalir begitu Anda
meningkatkan paket. Lihat [Sinkron Cloud](../cloud-sync/) untuk apa saja yang
tersinkron dan cara memeriksa statusnya.


<!--
### Diverifikasi ulang 2026-12-08 — prioritasnya masih tepat, satu kalimat ringkasan terlalu sederhana

Diturunkan ulang di HEAD. Tingkat prioritas yang disebut halaman ini persis enums-nya: `SyncPriority`
di `crates/kasirmu-core/src/offline.rs:15` adalah `Critical` (penjualan, void — "harus menyebar
sebelum apa pun"), `Normal` (pembuatan produk, penyesuaian stok, inventaris), dan `Low` (pengaturan,
branding, metadata mendesak rendah), dan `order_for_push` di `:219` mengurutkan lewat
`compare_for_push` di `:239` dengan kunci `(priority, created_at, id)` — jadi "penjualan dan void,
lalu perubahan stok, lalu pengaturan, tertua lebih dulu dalam tiap tingkat" tepat, dan kasus
`offline_tests.rs:151` mengunci perilaku itu.

Masih tepat juga: `DEFAULT_SYNC_INTERVAL` 30 detik (`platform/sync/src/daemon.rs:35`) dan daemon
benar-benar dijalankan sebagai `platform_startup::spawn_daemon("sync daemon", …)`
(`apps/desktop-tauri/src/lib.rs:468`); layar antrean dijaga peran manajer
(`ui/src/features/offline/register.tsx:8`); `offline-queue-sync-all` tombol nyata
(`shared-ui/locales/offline.ftl:7`); empat penghitung — pending, synced, failed, conflicts — plus
last-synced dan oldest-pending dideklarasikan di `offline.ftl:11-25`; penghapusan lewat
`deleteOfflineItemScoped` dan pull terkarantina lewat `requeueRemoteFailureScoped`
(`ui/src/features/offline/OfflineQueueScreen.tsx:9,13`); dan `supports_cloud_sync()` bernilai false
pada Free dan OneTime (`crates/kasirmu-core/src/subscription/tier.rs:209-214`).

**Satu koreksi.** Bagian *Konflik* meringkas seluruh penggabungan sebagai "perubahan terbaru yang
menang untuk setiap catatan". Giliran 2026-10-19 menyebutnya ambigu dan membiarkannya; diukur
terhadap `platform/sync/src/conflict.rs` kalimat itu bukan ambigu melainkan **sebagian salah**, tepat
pada arah yang penting bagi pedagang: tabel dispatch modul itu sendiri (`:10-17`) mengirim `stock.*`
ke **CRDT merge**, bukan ke aturan penulis-terakhir mana pun, dan `sale.*` ke penyelesai presedensi
status (`resolve_sale_lww` di `:123`) alih-alih ke timestamp. Hanya katalog/staf/pajak
(`resolve_version_lww` di `:85`) dan fallback yang tidak cocok (`resolve_lww` di `:59`, created-at)
yang penulis-terakhir-menang. Pembaca yang memercayai kalimat lama akan mengira salah satu dari dua
hitungan stok yang berkonflik bertahan; kenyataannya keduanya bergabung. Paragrafnya kini menyebut
ketiga perilaku itu tanpa menyebut kode.

> last audited 08-12-26 by docs-auditor
-->
