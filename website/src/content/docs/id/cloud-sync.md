---
title: Sinkron Cloud
description: "Cara sinkron cloud kasir.mu bekerja lintas lokasi dan register: status sinkron, data yang tersinkron, dan hak paket di baliknya."
category: guides
order: 8
updated: "2026-12-08"
---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · First audit stamp on this page; Indonesian translation of en/cloud-sync.md, audited the same day. Verified against the code, not inherited from the twin: the push/pull-per-register model matches the shipped offline queue plus delta-ledger sync (queue in crates/kasirmu-core, transport in platform/sync); the status screen's named fields — queue depth, last successful sync, pending items — are real on the offline queue screen (ui/src/features/offline/OfflineQueueScreen.tsx:122,212,324-326) backed by ui/src/api/offline.ts; the `docs-flow` SVG class is the shipped branded-diagram rule (website/src/styles/global.css:378, :382) with `role="img"` and an `aria-label` describing the flow, which is the convention docs-authoring.md documents. · Tenant isolation per account is the shipped model (the offline queue and every syncable row carry a tenant scope). · NOT re-measured: multi-register sync convergence, which needs two running instances. · The footer below is an internal marker, stripped from the built site by rehype-strip-audit-footer.mjs. -->

## Cara kerja sinkron

<svg class="docs-flow" role="img" aria-label="Alur sinkron: setiap register menyimpan salinan lokal dan mengirim serta menarik perubahan melalui server cloud bersama." viewBox="0 0 760 200" xmlns="http://www.w3.org/2000/svg">
  <defs>
    <marker id="flow-arrow" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
      <path d="M 0 0 L 10 5 L 0 10 z" fill="var(--color-accent)"/>
    </marker>
  </defs>
  <rect x="20" y="70" width="150" height="60" rx="8" fill="var(--color-surface)" stroke="var(--color-accent)" stroke-width="1.5"/>
  <text x="95" y="92" text-anchor="middle" font-size="13" fill="var(--color-ink)"><tspan x="95" dy="0">Register 1</tspan><tspan x="95" dy="15">salinan lokal</tspan></text>
  <line x1="170" y1="100" x2="305" y2="100" stroke="var(--color-accent)" stroke-width="1.5" marker-start="url(#flow-arrow)" marker-end="url(#flow-arrow)"/>
  <text x="237.5" y="88" text-anchor="middle" font-size="12" fill="var(--color-muted)">kirim &amp; tarik</text>
  <rect x="305" y="70" width="150" height="60" rx="8" fill="var(--color-surface)" stroke="var(--color-accent)" stroke-width="1.5"/>
  <text x="380" y="102" text-anchor="middle" font-size="13" fill="var(--color-ink)">Cloud</text>
  <line x1="455" y1="100" x2="590" y2="100" stroke="var(--color-accent)" stroke-width="1.5" marker-start="url(#flow-arrow)" marker-end="url(#flow-arrow)"/>
  <text x="522.5" y="88" text-anchor="middle" font-size="12" fill="var(--color-muted)">kirim &amp; tarik</text>
  <rect x="590" y="70" width="150" height="60" rx="8" fill="var(--color-surface)" stroke="var(--color-accent)" stroke-width="1.5"/>
  <text x="665" y="92" text-anchor="middle" font-size="13" fill="var(--color-ink)"><tspan x="665" dy="0">Register 2</tspan><tspan x="665" dy="15">salinan lokal</tspan></text>
</svg>

Setiap perangkat menyimpan salinan lokal dari semua yang dibutuhkannya.
Perubahan dikirim ke server cloud dan ditarik oleh semua perangkat lain,
sehingga semua register melihat produk, harga, dan stok yang sama.

Sinkron cloud adalah fitur paket berbayar — **Plus ke atas**, atau paket apa pun
yang menyertakan multi-toko. Pada paket Gratis dan sekali-bayar, antrean lokal
tetap bekerja persis seperti pada paket lain; tidak ada yang hilang, dan antrean
terkuras begitu akun di-upgrade. Bagian Sinkron di Pengaturan adalah tempat Anda
menjalankan sinkron manual, dan permukaan itulah yang memberi tahu Anda ketika
yang menghalangi adalah perubahan paket.

## Status sinkron

Layar status menampilkan kedalaman antrean, sinkron terakhir yang berhasil,
dan item yang tertunda. Antrean yang sehat mengalir dalam hitungan detik
setelah terhubung kembali.

## Yang tersinkron

Transaksi, pergerakan stok, shift, staf, produk, dan perubahan topologi semua
tersinkron. Tenant diisolasi per akun, sehingga data tidak pernah tercampur
antar usaha.

Sinkronisasi adalah separuh cerita saat terhubung; apa yang tetap bisa
berjualan saat koneksi putus dibahas di [Mode Offline-First](../offline-mode/).


<!--
### Diverifikasi ulang 2026-12-08 — hak akses yang tak pernah disebut halaman ini

Model push/pull, tiga bidang status (kedalaman antrean, sinkron terakhir yang berhasil, item
tertunda), dan cakupan tenant per akun semuanya diturunkan ulang dan tetap berlaku. Isolasi tenant
bahkan lebih kuat dari "per akun": penangan tulis di cloud mengambil tenant dari klaim JWT yang
terverifikasi, bukan dari badan permintaan, dengan komentar "to prevent tenant spoofing"
(`apps/cloud-server/src/sync_api.rs:534-536`).

**Koreksinya.** Halaman ini menggambarkan sinkron lintas perangkat sebagai tanpa syarat. Itu adalah
hak akses: `supports_cloud_sync()` bernilai false pada `Free` dan `OneTime` dan true mulai `Plus`
(`crates/kasirmu-core/src/subscription/tier.rs:209-214`), lapisan ketersediaan menyebutnya
"Cloud database sync … (Plus+)" (`crates/kasirmu-core/src/availability.rs:52`), dan fiturnya punya
prasyarat — `Feature::CloudSync` membutuhkan `Feature::MultiStore`
(`crates/kasirmu-core/src/features.rs:157`), sehingga mengaktifkan multi-terminal ikut
menyalakannya (`crates/kasirmu-bridge/src/features.rs:296-299`). Akibat yang terlihat pengguna adalah
penolakan, bukan kemacetan diam: `offline-queue-plan-required = Cloud sync requires a paid plan`
dengan petunjuk "Your local sales keep working — upgrade to sync them to the cloud"
(`shared-ui/locales/offline.ftl:19-20`), dikunci oleh tes berlabel ADR `shows the localized
plan-required prompt instead of a fake success on Sync All`
(`ui/src/__tests__/OfflineQueueScreen.test.tsx:616`). Pedagang pada paket Gratis yang membaca halaman
lama akan mengharapkan sinkron lalu menyimpulkan produknya rusak. Halaman ini kini menyatakan hak
aksesnya dan menyebut dua permukaan yang menegakkannya.

> last audited 08-12-26 by docs-auditor
-->
