import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

/**
 * Erasure disclosure pin: deletion has honest limits, and both locales must
 * state the same ones. If a retention mechanism changes, this copy moves
 * deliberately with it.
 */
const en = readFileSync(join(import.meta.dirname, '..', 'content/legal/en/privacy.md'), 'utf8');
const id = readFileSync(join(import.meta.dirname, '..', 'content/legal/id/privacy.md'), 'utf8');

describe('privacy erasure disclosure', () => {
  it('states every retention limit in English', () => {
    for (const phrase of [
      'salted one-way hash of your email address and device identifier',
      'prevent repeat trial abuse',
      'cannot be reversed',
      'anonymized financial records',
      'tax and audit',
      'payment-provider transaction identifiers',
      'support questions and process refunds',
      'security audit logs are kept for two years',
      'tamper-evident chain',
      'not stored per account',
      'backups',
      'exports',
      'outside our control',
    ]) expect(en).toContain(phrase);
  });

  it('states every retention limit in Indonesian', () => {
    for (const phrase of [
      'hash satu arah bergaram dari alamat surel dan pengenal perangkat',
      'mencegah penyalahgunaan uji coba berulang',
      'tidak dapat dibalik',
      'catatan keuangan yang dianonimkan',
      'pajak dan audit',
      'pengenal transaksi penyedia pembayaran',
      'pertanyaan dukungan dan memproses pengembalian dana',
      'Log audit keamanan kami disimpan selama dua tahun',
      'rantai anti-pemalsuan',
      'tidak disimpan per akun',
      'cadangan',
      'ekspor',
      'di luar kendali kami',
    ]) expect(id).toContain(phrase);
  });
});
