import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import {
  INTERACTION_SOUND_KEY,
  INTERACTION_VIBRATION_KEY,
  isInteractionSoundEnabled,
  isInteractionVibrationEnabled,
  setInteractionSoundEnabled,
  setInteractionVibrationEnabled,
  triggerInteraction,
} from '@/utils/interaction';

describe('interaction utilities (real implementation)', () => {
  beforeEach(() => {
    localStorage.clear();
  });

  afterEach(() => {
    localStorage.clear();
  });

  it('pins the storage keys the runtime reads', () => {
    // These literals are the CONTRACT: the POS runtime reads them, and
    // `storageKeyPins.test.ts` pins the same pair. Asserting the constants against
    // the literals (rather than using one for both) is what makes a rename fail
    // here — a test that wrote and read through the same constant would move both
    // sides together and stay green while every device's saved preference was
    // orphaned.
    expect(INTERACTION_SOUND_KEY).toBe('pos.interaction_sound');
    expect(INTERACTION_VIBRATION_KEY).toBe('pos.interaction_vibration');
  });

  it('defaults sound and vibration to enabled', () => {
    expect(isInteractionSoundEnabled()).toBe(true);
    expect(isInteractionVibrationEnabled()).toBe(true);
  });

  it('updates sound preference via setInteractionSoundEnabled and reads from localStorage', () => {
    setInteractionSoundEnabled(false);
    expect(isInteractionSoundEnabled()).toBe(false);
    expect(localStorage.getItem('pos.interaction_sound')).toBe('false');

    setInteractionSoundEnabled(true);
    expect(isInteractionSoundEnabled()).toBe(true);
    expect(localStorage.getItem('pos.interaction_sound')).toBe('true');
  });

  it('updates vibration preference via setInteractionVibrationEnabled and reads from localStorage', () => {
    setInteractionVibrationEnabled(false);
    expect(isInteractionVibrationEnabled()).toBe(false);
    expect(localStorage.getItem('pos.interaction_vibration')).toBe('false');

    setInteractionVibrationEnabled(true);
    expect(isInteractionVibrationEnabled()).toBe(true);
    expect(localStorage.getItem('pos.interaction_vibration')).toBe('true');
  });

  it('vibrates device when vibration is enabled and navigator.vibrate is available', () => {
    const mockVibrate = vi.fn();
    vi.stubGlobal('navigator', { ...navigator, vibrate: mockVibrate });

    setInteractionVibrationEnabled(true);
    triggerInteraction('add-to-cart');
    expect(mockVibrate).toHaveBeenCalledWith(15);

    mockVibrate.mockClear();
    setInteractionVibrationEnabled(false);
    triggerInteraction('add-to-cart');
    expect(mockVibrate).not.toHaveBeenCalled();

    vi.unstubAllGlobals();
  });

  it('plays nothing when the operator turned interaction sound off', () => {
    localStorage.setItem(INTERACTION_SOUND_KEY, 'false');
    const built = vi.fn();
    vi.stubGlobal('Audio', function StubAudio() { built(); return { volume: 0, currentTime: 0, play: () => Promise.resolve() }; });
    try {
      vi.resetModules();
      // The setter and the reader share one key, so this also pins that a
      // stored 'false' is what the sound arm reads.
      triggerInteraction('add-to-cart');
      expect(built).not.toHaveBeenCalled();
      expect(isInteractionSoundEnabled()).toBe(false);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('treats a storage that refuses to be read as the defaults', () => {
    // Spy on BOTH storage shapes, as useKdsOffline/topologyExport do: an
    // instance-only spy is silently ignored when localStorage is jsdom's
    // Storage instance (methods on the prototype), while the plain-object
    // memory store test-setup.ts installs on some Node versions is only
    // reachable through the instance. Exactly one spy intercepts, so their
    // call counts add -- and the count assertion below is what stops this
    // case passing vacuously when neither does.
    const refuse = () => {
      throw new Error('storage denied');
    };
    const protoSpy = typeof Storage !== 'undefined' && localStorage instanceof Storage
      ? vi.spyOn(Storage.prototype, 'getItem').mockImplementation(refuse)
      : null;
    const getItem = vi.spyOn(localStorage, 'getItem').mockImplementation(refuse);
    try {
      // A private-mode WebView throws on getItem; the module must still answer
      // (sound + vibration default ON) rather than propagating into a tap handler.
      expect(isInteractionSoundEnabled()).toBe(true);
      expect(isInteractionVibrationEnabled()).toBe(true);
      expect(() => triggerInteraction('add-to-cart')).not.toThrow();
      // Both preference reads really were refused.
      expect(getItem.mock.calls.length + (protoSpy?.mock.calls.length ?? 0)).toBeGreaterThan(1);
    } finally {
      getItem.mockRestore();
      protoSpy?.mockRestore();
    }
  });

  it('ignores a name that has no interaction config', () => {
    const audioCtor = vi.fn();
    vi.stubGlobal('Audio', audioCtor);
    try {
      triggerInteraction('not-an-interaction' as never);
      // The lookup runs before any audio is fetched, so an unknown name costs
      // nothing and must never touch the constructor.
      expect(audioCtor).not.toHaveBeenCalled();
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('survives an Audio constructor that throws', async () => {
    vi.stubGlobal('Audio', function ThrowingAudio() {
      throw new Error('no audio element');
    });
    try {
      // The module caches ONE element per sound FILE (`audioCache` keyed by
      // filename), and every interaction here shares click.mp3 — so a case
      // that must reach the constructor starts from a fresh module instance
      // rather than inheriting the element an earlier case built.
      vi.resetModules();
      const fresh = await import('@/utils/interaction');
      // getAudio catches the construction failure and answers null; the
      // interaction still completes (vibration is independent of audio).
      expect(() => fresh.triggerInteraction('pay')).not.toThrow();
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('swallows a blocked play() promise instead of leaking a rejection', async () => {
    const catchSpy = vi.fn();
    const audio = {
      volume: 0,
      currentTime: 0,
      // A real rejected promise, not a hand-rolled catch: the module's own
      // handler must RUN (it is a statement of its own), and an unhandled
      // rejection would fail the suite if the swallow were dropped.
      play: () => { const p = Promise.reject(new Error('blocked by autoplay')); catchSpy(p); return p; },
    };
    vi.stubGlobal('Audio', function StubAudio() { return audio; });
    try {
      // Same cache, same reason: a fresh module instance is what makes the
      // stub constructor the one this call reaches.
      vi.resetModules();
      const fresh = await import('@/utils/interaction');
      fresh.triggerInteraction('pay');
      // Autoplay rejection is the common case on a locked-down WebView; the
      // handler is attached so the rejection never reaches the console.
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(catchSpy).toHaveBeenCalledTimes(1);
    } finally {
      vi.unstubAllGlobals();
    }
  });
});
