/**
 * @vitest-environment node
 *
 * receiptLogic's PRINT half: the currency-symbol table, the test-print result
 * formatter and the printer error classifier.
 *
 * Why a separate file from receiptLogic.test.ts: that suite covers the geometry
 * and preview arithmetic and never touched these three symbols, so on the
 * round-98 board the module read 56/102 statements and 43/129 branches. The two
 * functions below were at ZERO — formatTestPrintResult and classifyTestPrintError
 * had never been called by any suite in this repo, even though the receipts
 * screen routes every test print and every thrown error through them
 * (RestaurantReceiptsScreen.tsx:850-1130).
 *
 * Node environment: the import graph is '@/types/domain' only, no DOM.
 */
import { describe, it, expect } from 'vitest';
import {
  TEST_PRINT_CODES,
  formatTestPrintResult,
  classifyTestPrintError,
  receiptCurrencySymbol,
} from '@/features/restaurant/screens/receiptLogic';
import type { TestPrintCode } from '@/features/restaurant/screens/receiptLogic';

describe('receiptCurrencySymbol', () => {
  it('maps every currency the printed receipt maps, arm for arm', () => {
    // kasirmu-hal/src/drivers/receipt.rs:403-421 is the table this mirrors;
    // receiptPreviewPrintAgreement.test.ts reads that source and fails on drift.
    const table: Array<[string, string]> = [
      ['USD', '$'],
      ['SGD', '$'],
      ['HKD', '$'],
      ['EUR', '\u20ac'],
      ['GBP', '\u00a3'],
      ['JPY', '\u00a5'],
      ['IDR', 'Rp'],
      ['MYR', 'RM'],
      ['PHP', '\u20b1'],
      ['THB', '\u0e3f'],
      ['KRW', '\u20a9'],
      ['BRL', 'R$'],
    ];
    for (const [code, symbol] of table) {
      expect(receiptCurrencySymbol(code)).toBe(symbol);
    }
    // The three dollars are one arm: a regression that split them would still
    // pass a per-case assertion, so pin the grouping too.
    expect(receiptCurrencySymbol('USD')).toBe(receiptCurrencySymbol('SGD'));
    expect(receiptCurrencySymbol('SGD')).toBe(receiptCurrencySymbol('HKD'));
  });

  it('upper-cases before matching, so a lower-case code still gets its symbol', () => {
    expect(receiptCurrencySymbol('idr')).toBe('Rp');
    expect(receiptCurrencySymbol('Myr')).toBe('RM');
    expect(receiptCurrencySymbol('bRl')).toBe('R$');
  });

  it('falls back to the upper-cased code for a currency it does not know', () => {
    // Exactly what the printer does: an unmapped code prints as itself.
    expect(receiptCurrencySymbol('CHF')).toBe('CHF');
    expect(receiptCurrencySymbol('aud')).toBe('AUD');
    expect(receiptCurrencySymbol('XYZ')).toBe('XYZ');
  });

  it('treats a missing code as empty text, never as a crash', () => {
    expect(receiptCurrencySymbol(null)).toBe('');
    expect(receiptCurrencySymbol(undefined)).toBe('');
    expect(receiptCurrencySymbol('')).toBe('');
  });
});

describe('formatTestPrintResult', () => {
  it('answers the success code as a success with its own message key', () => {
    expect(formatTestPrintResult(TEST_PRINT_CODES.SUCCESS)).toEqual({
      code: TEST_PRINT_CODES.SUCCESS,
      type: 'success',
      messageId: 'restaurant-test-print-msg-success',
    });
  });

  it('maps each error code to its own message key', () => {
    const expected: Array<[TestPrintCode, string]> = [
      [TEST_PRINT_CODES.ERR_AUTH_REQUIRED, 'restaurant-test-print-msg-auth-required'],
      [TEST_PRINT_CODES.ERR_PRINTER_DISABLED, 'restaurant-test-print-msg-printer-disabled'],
      [TEST_PRINT_CODES.ERR_MISSING_HOST, 'restaurant-test-print-msg-missing-host'],
      [TEST_PRINT_CODES.ERR_MISSING_PORT, 'restaurant-test-print-msg-missing-port'],
      [TEST_PRINT_CODES.ERR_PRINTER_NOT_FOUND, 'restaurant-test-print-msg-printer-not-found'],
      [TEST_PRINT_CODES.ERR_PAPER_FAULT, 'restaurant-test-print-msg-paper-fault'],
      [TEST_PRINT_CODES.ERR_TIMEOUT, 'restaurant-test-print-msg-timeout'],
      [TEST_PRINT_CODES.ERR_BUSY, 'restaurant-test-print-msg-busy'],
      [TEST_PRINT_CODES.ERR_PERMISSION_DENIED, 'restaurant-test-print-msg-permission-denied'],
      [TEST_PRINT_CODES.ERR_UNCONFIRMED, 'restaurant-test-print-msg-unconfirmed'],
    ];
    const keys = new Set<string>();
    for (const [code, messageId] of expected) {
      const res = formatTestPrintResult(code);
      expect(res.code).toBe(code);
      expect(res.type).toBe('error');
      expect(res.messageId).toBe(messageId);
      // No detail unless the caller supplies one: the plain variants carry none.
      expect(res.detail).toBeUndefined();
      keys.add(res.messageId);
    }
    // A copy-paste that pointed two codes at one key would leave a distinct
    // count short.
    expect(keys.size).toBe(expected.length);
  });

  it('names the communication failure by its -detail key only when a detail exists', () => {
    expect(formatTestPrintResult(TEST_PRINT_CODES.ERR_COMMUNICATION)).toEqual({
      code: TEST_PRINT_CODES.ERR_COMMUNICATION,
      type: 'error',
      messageId: 'restaurant-test-print-msg-communication',
    });
    expect(formatTestPrintResult(TEST_PRINT_CODES.ERR_COMMUNICATION, 'write EPIPE')).toEqual({
      code: TEST_PRINT_CODES.ERR_COMMUNICATION,
      type: 'error',
      messageId: 'restaurant-test-print-msg-communication-detail',
      detail: 'write EPIPE',
    });
  });

  it('names the general failure by its -detail key only when a detail exists', () => {
    expect(formatTestPrintResult(TEST_PRINT_CODES.ERR_GENERAL)).toEqual({
      code: TEST_PRINT_CODES.ERR_GENERAL,
      type: 'error',
      messageId: 'restaurant-test-print-msg-general',
    });
    expect(formatTestPrintResult(TEST_PRINT_CODES.ERR_GENERAL, 'unexpected')).toEqual({
      code: TEST_PRINT_CODES.ERR_GENERAL,
      type: 'error',
      messageId: 'restaurant-test-print-msg-general-detail',
      detail: 'unexpected',
    });
  });

  it('normalises a code it does not recognise to the general failure', () => {
    // What a new HAL revision returning an unseen PRN_ code must do: the card
    // shows the generic message rather than rendering a raw identifier.
    const unknown = 'PRN_ERR_FROM_THE_FUTURE' as unknown as TestPrintCode;
    expect(formatTestPrintResult(unknown)).toEqual({
      code: TEST_PRINT_CODES.ERR_GENERAL,
      type: 'error',
      messageId: 'restaurant-test-print-msg-general',
    });
    expect(formatTestPrintResult(unknown, 'boom')).toEqual({
      code: TEST_PRINT_CODES.ERR_GENERAL,
      type: 'error',
      messageId: 'restaurant-test-print-msg-general-detail',
      detail: 'boom',
    });
  });
});

describe('classifyTestPrintError', () => {
  it('reads the text out of every carrier shape the IPC layer can throw', () => {
    // Four carriers: string, Error, an object with a message, and one without.
    expect(classifyTestPrintError('printer not found')).toEqual({
      code: TEST_PRINT_CODES.ERR_PRINTER_NOT_FOUND,
    });
    expect(classifyTestPrintError(new Error('Paper jam in the feed'))).toEqual({
      code: TEST_PRINT_CODES.ERR_PAPER_FAULT,
    });
    expect(classifyTestPrintError({ message: 'device busy' })).toEqual({
      code: TEST_PRINT_CODES.ERR_BUSY,
    });
    expect(classifyTestPrintError({ code: 'EACCES' })).toEqual({
      code: TEST_PRINT_CODES.ERR_GENERAL,
      detail: '{"code":"EACCES"}',
    });
    // Serialisation means the KEY NAMES join the text being classified. A
    // carrier whose code is 'epipe' serialises to a string containing 'pipe',
    // which is a communication keyword, so the general arm is NOT reached.
    // Pinned because it is surprising and correct-by-accident: it still lands
    // on the right family for the real IPC case.
    expect(classifyTestPrintError({ code: 'epipe' })).toEqual({
      code: TEST_PRINT_CODES.ERR_COMMUNICATION,
      detail: '{"code":"epipe"}',
    });
  });

  it('treats a carrier with no text at all as an empty message', () => {
    // null takes the typeof-object arm and then the null guard; a number and a
    // boolean take neither, so raw stays empty rather than becoming 'null'.
    for (const empty of [null, undefined, 42, true]) {
      expect(classifyTestPrintError(empty)).toEqual({
        code: TEST_PRINT_CODES.ERR_GENERAL,
        detail: '',
      });
    }
  });

  it('matches every spelling of a printer that is not there', () => {
    const phrases = [
      'no receipt printer registered',
      'no printer registered for this terminal',
      'printer not registered',
      'printer not found',
      'device not found',
    ];
    for (const phrase of phrases) {
      expect(classifyTestPrintError(phrase).code).toBe(TEST_PRINT_CODES.ERR_PRINTER_NOT_FOUND);
    }
  });

  it('matches every spelling of a paper or cover fault', () => {
    const phrases = [
      'paper supply empty',
      'cover open',
      'OUT OF PAPER',
      'paper jam',
      'printer not ready',
      'Please check paper',
    ];
    for (const phrase of phrases) {
      expect(classifyTestPrintError(phrase).code).toBe(TEST_PRINT_CODES.ERR_PAPER_FAULT);
    }
  });

  it('matches every spelling of an unreachable host', () => {
    const phrases = [
      'timed out after 3000ms',
      'connection timeout',
      'connection refused',
      'host unreachable',
      'ECONNREFUSED',
      'ETIMEDOUT',
      'network is unreachable',
    ];
    for (const phrase of phrases) {
      expect(classifyTestPrintError(phrase).code).toBe(TEST_PRINT_CODES.ERR_TIMEOUT);
    }
  });

  it('matches every spelling of a busy device', () => {
    const phrases = ['printer busy', 'port in use', 'resource conflict', 'device locked'];
    for (const phrase of phrases) {
      expect(classifyTestPrintError(phrase).code).toBe(TEST_PRINT_CODES.ERR_BUSY);
    }
  });

  it('matches every spelling of a permission refusal', () => {
    const phrases = [
      'permission denied',
      'access denied to /dev/lp0',
      'operation forbidden',
      'unauthorized to open the port',
    ];
    for (const phrase of phrases) {
      expect(classifyTestPrintError(phrase).code).toBe(TEST_PRINT_CODES.ERR_PERMISSION_DENIED);
    }
  });

  it('classifies an I/O phrase as a communication failure and keeps the raw text', () => {
    const phrases = [
      'io error while writing',
      'serial port closed',
      'usb write failed',
      'socket hang up',
      'broken pipe',
      'pipe closed by peer',
    ];
    for (const phrase of phrases) {
      const res = classifyTestPrintError(phrase);
      expect(res.code).toBe(TEST_PRINT_CODES.ERR_COMMUNICATION);
      // The detail is the RAW text (never lower-cased): the card prints it under
      // the localized headline, so a driver's own wording survives.
      expect(res.detail).toBe(phrase);
    }
  });

  it('keeps the raw text as the detail of an unclassifiable failure', () => {
    expect(classifyTestPrintError('something odd happened')).toEqual({
      code: TEST_PRINT_CODES.ERR_GENERAL,
      detail: 'something odd happened',
    });
  });

  it('applies the rules in order, so the earliest match wins', () => {
    // A message often names two conditions. Order decides which one the operator
    // is told to fix, and each of these pairs straddles two rules.
    expect(classifyTestPrintError('printer not found while the connection timed out').code).toBe(
      TEST_PRINT_CODES.ERR_PRINTER_NOT_FOUND,
    );
    expect(classifyTestPrintError('paper jam on a device that is busy').code).toBe(
      TEST_PRINT_CODES.ERR_PAPER_FAULT,
    );
    expect(classifyTestPrintError('timed out waiting for a device that is busy').code).toBe(
      TEST_PRINT_CODES.ERR_TIMEOUT,
    );
    // permission precedes communication, which matters for a path like the one
    // below: it contains both 'permission' and 'usb'.
    expect(classifyTestPrintError('permission denied opening /dev/usb/lp0').code).toBe(
      TEST_PRINT_CODES.ERR_PERMISSION_DENIED,
    );
  });
});
