import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import type { CrashReportPayload } from '@/api/system';

const { mockRecordCrashReport } = vi.hoisted(() => ({
  mockRecordCrashReport: vi.fn().mockResolvedValue(undefined),
}));

vi.mock('@/api/system', () => ({
  recordCrashReport: mockRecordCrashReport,
}));

vi.mock('@/utils/shellKind', () => ({
  getShellKind: () => 'desktop',
}));

vi.mock('@/build-id', () => ({
  buildId: () => '0.0.41',
}));

import {
  sanitizeClientCrashText,
  reportClientCrash,
  installCrashReporter,
  resetCrashReporterForTesting,
} from '@/utils/crashReporter';

describe('crashReporter', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    resetCrashReporterForTesting();
  });

  describe('sanitizeClientCrashText', () => {
    it('redacts Bearer tokens', () => {
      const input = 'Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.test and Bearer sec123';
      const output = sanitizeClientCrashText(input);
      expect(output).toBe('Authorization: Bearer [REDACTED] and Bearer [REDACTED]');
      expect(output).not.toContain('eyJhbGciOiJIUzI1NiJ9.test');
      expect(output).not.toContain('sec123');
    });

    it('redacts JSON PIN fields', () => {
      const input = 'Received error with {"pin": "1234", "owner_pin": "5678"}';
      const output = sanitizeClientCrashText(input);
      expect(output).toBe('Received error with {"pin": "[REDACTED]", "owner_pin": "[REDACTED]"}');
      expect(output).not.toContain('1234');
      expect(output).not.toContain('5678');
    });

    it('redacts JSON password and session token fields', () => {
      const input = 'Crash data: {"password": "mypassword1", "session_token": "tok_abc999"}';
      const output = sanitizeClientCrashText(input);
      expect(output).toBe('Crash data: {"password": "[REDACTED]", "session_token": "[REDACTED]"}');
      expect(output).not.toContain('mypassword1');
      expect(output).not.toContain('tok_abc999');
    });
  });

  describe('reportClientCrash', () => {
    it('sends sanitized crash report payload with shell and app version defaults', () => {
      reportClientCrash({
        kind: 'window_error',
        message: 'Uncaught TypeError at http://localhost/app with Bearer secret_tok',
        stack: 'Error with {"password": "secret"}',
        componentStack: 'at Component with {"pin": "4321"}',
        location: 'App.tsx:10:5',
      });

      expect(mockRecordCrashReport).toHaveBeenCalledTimes(1);
      const call = mockRecordCrashReport.mock.calls[0]![0];
      expect(call.kind).toBe('window_error');
      expect(call.message).toBe('Uncaught TypeError at http://localhost/app with Bearer [REDACTED]');
      expect(call.stack).toBe('Error with {"password": "[REDACTED]"}');
      expect(call.componentStack).toBe('at Component with {"pin": "[REDACTED]"}');
      expect(call.appVersion).toBe('0.0.41');
      expect(call.shell).toBe('desktop');
      expect(call.location).toBe('App.tsx:10:5');
      expect(call.timestamp).toBeDefined();
    });

    it('deduplicates identical crash reports to avoid spamming', () => {
      reportClientCrash({
        kind: 'unhandled_rejection',
        message: 'Network request failed',
      });
      reportClientCrash({
        kind: 'unhandled_rejection',
        message: 'Network request failed',
      });

      expect(mockRecordCrashReport).toHaveBeenCalledTimes(1);
    });
  });

  describe('installCrashReporter', () => {
    it('registers window error and unhandledrejection handlers', () => {
      const addEventListenerSpy = vi.spyOn(window, 'addEventListener');
      installCrashReporter();

      expect(addEventListenerSpy).toHaveBeenCalledWith('error', expect.any(Function));
      expect(addEventListenerSpy).toHaveBeenCalledWith('unhandledrejection', expect.any(Function));

      addEventListenerSpy.mockRestore();
    });
  });
});

describe('crashReporter — telemetry failures and window listeners', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockRecordCrashReport.mockResolvedValue(undefined);
    resetCrashReporterForTesting();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  const payloadAt = (index: number): CrashReportPayload =>
    mockRecordCrashReport.mock.calls[index]![0] as CrashReportPayload;

  it('forgets older fingerprints once the dedupe cap is reached', () => {
    // MAX_SAVED_FINGERPRINTS is 50: the 51st DISTINCT crash clears the set, so a
    // crash reported earlier becomes reportable again — without the clear, one
    // very noisy session would silence the reporter for the rest of the process.
    for (let i = 0; i <= 50; i += 1) {
      reportClientCrash({ kind: 'window_error', message: `crash ${i}` });
    }
    expect(mockRecordCrashReport).toHaveBeenCalledTimes(51);

    reportClientCrash({ kind: 'window_error', message: 'crash 0' });
    expect(mockRecordCrashReport).toHaveBeenCalledTimes(52);
    expect(payloadAt(51).message).toBe('crash 0');
  });

  it('warns instead of throwing when the sink rejects', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const failure = new Error('sink down');
    mockRecordCrashReport.mockRejectedValueOnce(failure);

    reportClientCrash({ kind: 'window_error', message: 'boom' });
    await Promise.resolve();
    await Promise.resolve();

    expect(warn).toHaveBeenCalledWith('[crashReporter] failed to record crash report:', failure);
  });

  it('swallows an unexpected error while building the payload', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    const poisoned = {
      toString() {
        throw new Error('unprintable message');
      },
    };

    // A crash whose message cannot even be stringified must not escalate:
    // telemetry is the last thing standing between a merchant and a white screen.
    expect(() =>
      reportClientCrash({ kind: 'window_error', message: poisoned as unknown as string }),
    ).not.toThrow();

    expect(warn).toHaveBeenCalledWith(
      '[crashReporter] unexpected error during reportClientCrash:',
      expect.any(Error),
    );
    expect(mockRecordCrashReport).not.toHaveBeenCalled();
  });

  it('installs the listeners exactly once', () => {
    const addEventListenerSpy = vi.spyOn(window, 'addEventListener');
    installCrashReporter();
    installCrashReporter();

    const calls = addEventListenerSpy.mock.calls as unknown as [string, ...unknown[]][];
    expect(calls.filter(([type]) => type === 'error')).toHaveLength(1);
    expect(calls.filter(([type]) => type === 'unhandledrejection')).toHaveLength(1);
  });

  it('turns window error events into crash reports', () => {
    installCrashReporter();

    // The earlier describe already installed a pair of listeners and module
    // reset cannot detach them, so this dispatch reaches two handlers; the
    // fingerprint dedupe is what keeps it to one record.
    window.dispatchEvent(
      new ErrorEvent('error', {
        message: 'Uncaught TypeError: x is undefined',
        filename: 'http://localhost/app.js',
        lineno: 12,
        colno: 3,
        error: new Error('Uncaught TypeError: x is undefined'),
      }),
    );

    expect(mockRecordCrashReport).toHaveBeenCalledTimes(1);
    const payload = payloadAt(0);
    expect(payload.kind).toBe('window_error');
    expect(payload.message).toBe('Uncaught TypeError: x is undefined');
    expect(payload.location).toBe('http://localhost/app.js:12:3');
    expect(payload.stack).toContain('Uncaught TypeError');

    // A shell can raise an error event with neither a message nor an Error.
    window.dispatchEvent(new Event('error'));
    expect(mockRecordCrashReport).toHaveBeenCalledTimes(2);
    const bare = payloadAt(1);
    expect(bare.message).toBe('Unknown window error');
    expect(bare.location).toBeUndefined();
    expect(bare.stack).toBeUndefined();
  });

  it('turns unhandled rejections into crash reports and keeps the reason stack', () => {
    installCrashReporter();
    const rejection = (reason: unknown): Event => {
      const event = new Event('unhandledrejection');
      Object.defineProperty(event, 'reason', { value: reason });
      return event;
    };

    window.dispatchEvent(rejection(new Error('async boom')));
    window.dispatchEvent(rejection('plain string failure'));
    window.dispatchEvent(rejection({ message: '' }));

    const payloads = [0, 1, 2].map(payloadAt);
    expect(payloads.map((p) => p.kind)).toEqual([
      'unhandled_rejection',
      'unhandled_rejection',
      'unhandled_rejection',
    ]);
    expect(payloads[0]!.message).toBe('async boom');
    expect(payloads[0]!.stack).toContain('async boom');
    expect(payloads[1]!.message).toBe('plain string failure');
    expect(payloads[1]!.stack).toBeUndefined();
    // An Error-like reason carrying an empty message still has to say something.
    expect(payloads[2]!.message).toBe('Unhandled promise rejection');
  });
});
