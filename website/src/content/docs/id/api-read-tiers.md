---
title: Tingkat Akses Baca API
description: "Kontrol akses GET API dengan izin JWT terbatas: preset, pembuatan token, kredensial terminal, kunci admin, dan peta kunci baca."
category: reference
order: 3
updated: "2026-12-08"
---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 1 minor, parity) · Cap audit pertama untuk halaman ini. Halaman ini adalah pasangan bahasa Indonesia dari en/api-read-tiers.md, dan seluruh klaim teknisnya diverifikasi ulang terhadap kode, bukan disalin dari kembarannya.
 · PERBAIKAN (paritas): tabel peta kunci baca hanya memuat 11 baris, sedangkan kembaran bahasa Inggrisnya — dan kode — memuat 12. Baris yang hilang adalah `GET /api/v1/memos/active` → `sales:view` → tidak PII, yang ada di `kasirmu_api::read_tiers::READ_KEY_MAP`. Baris itu ditambahkan pada posisi yang sama seperti di halaman Inggris, sehingga kedua tabel kini identik baris demi baris.
 · DIVERIFIKASI TERHADAP KODE: seluruh 12 rute dan pasangan (rute, kunci, PII) cocok dengan `READ_KEY_MAP`; ketiga preset cocok huruf demi huruf dengan `TERMINAL_PRESET`, `DASHBOARD_PRESET`, dan `AUDIT_PRESET`; kontrak galat nyata — `403 {"error":"insufficient_scope"}` berasal dari `read_tiers::insufficient_scope`, dan `422` dengan `unknown_preset` / `unknown_permission` dari `routes/tokens.rs`; pintu darurat `OZ_TERMINAL_READ_TIER=full` nyata dan memang mencetak peringatan saat start; rujukan ke `platform/core/src/permission_registry.rs` benar; dan tautan ke panduan peran menunjuk ke rute lokalnya sendiri (`/id/docs/user-roles/`), bukan ke halaman Inggris.
 · TIDAK diukur ulang: percobaan mint → panggil terhadap server yang berjalan, dan hasil render situs (footer audit ini dihapus saat build, jadi tidak sampai ke pembaca).
 · Ditandai untuk pemilik, TIDAK diperbaiki di sini karena bukan klaim dokumentasi: baris terakhir halaman menyebut kanal Slack `#api`, dan tidak ada rujukan Slack lain di seluruh korpus situs. -->

## Ikhtisar

Setiap JWT dapat membawa klaim `permissions` — daftar kunci
[registri izin](/id/docs/user-roles/) yang membatasi akses GET.
Token tanpa klaim ini tetap memiliki akses **baca penuh** (kompatibel
mundur — integrasi yang ada tetap berfungsi seperti sebelumnya).

Pintu baca berjalan di server cloud REST API (spesifikasi 0047).
Semua rute GET yang dilindungi (produk, kategori, kurs, rencana,
penjualan, gambar) mengembalikan `403 insufficient_scope` jika daftar
izin token tidak memiliki kunci yang diperlukan.

## Preset

Preset adalah daftar kunci bernama yang dapat ditentukan saat
pembuatan token, bukan mendaftarkan kunci satu per satu.

| Preset | Izin | Untuk |
|---|---|---|
| `terminal` *(otomatis)* | `products:read`, `categories:read`, `reference:read`, `plan:read` | Terminal POS via kredensial klien |
| `dashboard` | `products:read`, `reports:view`, `analytics:view` | Dasbor pihak ketiga (bebas PII) |
| `audit` | `audit:view`, `reports:view` | Akuntan dan auditor |

> **Perlindungan PII (keputusan 3):** rute yang ditandai `pii: true`
> (saat ini hanya `GET /api/v1/sales/{id}`) dikecualikan dari preset
> `dashboard`. Menambahkan rute baru yang mengandung PII memerlukan
> pengaturan flag `pii` di `READ_KEY_MAP` — tes invarian PII
> (`dashboard ∩ rute-pii = ∅`) akan gagal hingga preset dashboard
> diperbarui.

## Membuat token terbatas

### Kredensial klien terminal (otomatis)

Terminal POS menggunakan `client_id` + `client_secret` (terdaftar
melalui halaman Terminal). Server secara otomatis mengikat preset
`terminal`:

```bash
curl -X POST https://server-anda/api/v1/tokens \
  -H "Content-Type: application/json" \
  -d '{"label":"register-depan","client_id":"term-1","client_secret":"s3cret"}'
```

**Pintu darurat:** `OZ_TERMINAL_READ_TIER=full` di server mengembalikan
akses baca penuh untuk token terminal. Ini **tidak digunakan lagi** dan
akan dihapus setelah satu siklus rilis.

### Kunci admin (berdasarkan preset)

```bash
curl -X POST https://server-anda/api/v1/tokens \
  -H "X-Admin-Key: kunci-admin-anda" \
  -H "Content-Type: application/json" \
  -d '{"label":"dasbor-pihak-ketiga","read_preset":"dashboard"}'
```

### Kunci admin (daftar izin kustom)

```bash
curl -X POST https://server-anda/api/v1/tokens \
  -H "X-Admin-Key: kunci-admin-anda" \
  -H "Content-Type: application/json" \
  -d '{"label":"tampilan-terbatas","read_permissions":["products:read","sales:view"]}'
```

Nama preset yang tidak dikenal atau kunci izin yang tidak terdaftar
mengembalikan `422 UNPROCESSABLE_ENTITY` dengan:
- `"error": "unknown_preset"`
- `"error": "unknown_permission"`

## Memanggil dengan token terbatas

Sertakan JWT di header `Authorization` standar:

```bash
curl https://server-anda/api/v1/products \
  -H "Authorization: Bearer eyJhbGciOiJIUzI1NiIs..."
```

Jika token tidak memiliki izin yang diperlukan, server mengembalikan
`403 Forbidden` dengan:

```json
{"error": "insufficient_scope"}
```

Token lama (tanpa klaim `permissions`) melewati semua rute seperti
sebelumnya.

## Peta kunci baca

Setiap rute GET yang dilindungi dipetakan ke kunci registri:

| Rute | Kunci | PII |
|---|---|---|
| GET /api/v1/products | `products:read` | tidak |
| GET /api/v1/products/{sku} | `products:read` | tidak |
| GET /api/v1/categories | `categories:read` | tidak |
| GET /api/v1/exchange-rates | `reference:read` | tidak |
| GET /api/v1/exchange-rates/latest | `reference:read` | tidak |
| GET /api/v1/exchange-rates/latest/{from}/{to} | `reference:read` | tidak |
| GET /api/v1/tenants/me/plan | `plan:read` | tidak |
| GET /api/v1/sales/{id} | `sales:view` | **ya** |
| GET /api/v1/memos/active | `sales:view` | tidak |
| GET /api/v1/images:pack | `products:read` | tidak |
| GET /api/v1/images:missing | `products:read` | tidak |
| GET /api/v1/images/{hash16} | `products:read` | tidak |
| GET /api/v1/topology/revisions/pull | `topology:write` | tidak |

Penjaga penyimpangan (`every_spec_get_operation_has_read_key_entry`
di `openapi_tests.rs`) memastikan peta ini tetap sinkron dengan
spesifikasi OpenAPI. Rute GET apa pun di spesifikasi dengan
`bearerAuth` harus memiliki entri di sini.

## Registri izin

Kumpulan lengkap kunci izin didefinisikan di
`platform/core/src/permission_registry.rs`. Kunci diatur berdasarkan
keluarga (`products`, `sales`, `staff`, dll.) dan masing-masing
memiliki klasifikasi (sensitif / tidak sensitif). Kunci baca yang
digunakan oleh tingkat akses:

- `products:read`
- `categories:read`
- `reference:read`
- `plan:read`
- `sales:view`
- `reports:view`
- `analytics:view`
- `audit:view`
- `topology:write`

`topology:write` adalah satu-satunya kunci bernama tulis dalam kumpulan itu, dan ada di
sana karena rute yang dijaganya — `GET /api/v1/topology/revisions/pull` — adalah
pembacaan yang registri catat di bawah izin tulis keluarga topologi. Batasi dengan kunci
tulis secara sengaja bila pull itu memang mengubah replika; jangan mengganti nama kunci
agar tabelnya tampak rapi.

Kembangkan sistem dengan menambahkan kunci di sini — jangan dengan
menciptakan taksonomi paralel. Lihat [panduan peran pengguna](/id/docs/user-roles/)
untuk registri lengkap.

## Pertanyaan?

Buka issue dengan tag `auth-read-tiers` atau tanyakan di Slack
`#api`.


<!--
### Diverifikasi ulang 2026-12-08 — satu rute hilang dari halaman ini

`kasirmu_api::read_tiers::READ_KEY_MAP` kini memuat **13** entri, bukan dua belas seperti yang
dicatat stempel 2026-10-11. Entri ketiga belas adalah
`GET /api/v1/topology/revisions/pull` → `topology:write` → PII `false`, ditambahkan oleh `2907a50e4`
("fix(api): gate the topology replication pull route in READ_KEY_MAP") pada 2026-10-23 — dua belas
hari setelah halaman ini distempel ACCURATE. Rute itu terdaftar di `crates/kasirmu-api/src/lib.rs`
dan dijelaskan di `crates/kasirmu-api/src/routes/topology.rs`, jadi ia rute hidup yang
terdokumentasi yang tidak tercantum di tabel — persis satu-satunya mode kegagalan yang tidak boleh
terjadi pada halaman ini: pembaca yang menganggap tabel itu sebagai seluruh permukaan baca akan
membuat token tanpa kunci tersebut dan menerima `403` pada rute yang menurut halaman tidak ada.

Selebihnya diturunkan ulang di HEAD dan tetap berlaku: dua belas baris asli masih cocok persis dengan
entri `(method, path, key, pii)`-nya; `GET /api/v1/sales/{id}` masih satu-satunya entri `pii: true`;
`TERMINAL_PRESET`, `DASHBOARD_PRESET`, dan `AUDIT_PRESET` masih memuat persis kunci yang tercantum
di atas; `insufficient_scope` masih membentuk badan `403 {"error":"insufficient_scope"}`;
`routes/tokens.rs` masih menjawab `422` dengan `unknown_permission` dan `unknown_preset`;
`OZ_TERMINAL_READ_TIER=full` masih dibaca dan masih memperingatkan sekali; dan kedua tes yang
disebut ada — `every_spec_get_operation_has_read_key_entry` di
`apps/cloud-server/src/openapi_tests.rs` dan `dashboard_preset_disjoint_from_pii_routes` di
`crates/kasirmu-api/src/read_tiers_tests.rs`.

Mengapa penyimpangan ini bertahan: peta kunci baca adalah satu-satunya tabel di situs ini yang
*seharusnya dapat diturunkan* dari kode, dan penjaga penyimpangan yang seharusnya menangkapnya
(`every_spec_get_operation_has_read_key_entry`) memeriksa `READ_KEY_MAP` terhadap spesifikasi
OpenAPI — bukan halaman ini. Sebuah rute bisa dibatasi dengan benar di kode, dijaga dengan benar di
CI, dan tetap tidak tercantum dalam prosa. Tidak ada yang rusak; tabelnya kurang satu baris dan kini
tidak lagi.

> last audited 08-12-26 by docs-auditor
-->
