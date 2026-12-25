/**
 * Fetch with a bounded wait; abort surfaces as the caller's network fault.
 *
 * `AbortSignal.timeout` is Chrome/WebView 103+/Safari 16+; where it is
 * absent (or present-but-undefined) an AbortController + timer gives the
 * same bound instead of an un-timed fetch — or worse, a TypeError from
 * calling the missing static, which broke every auth call on older
 * browsers (the admin B20 regression). A caller-supplied signal is
 * composed with the timeout, never clobbered by it. The timer is not
 * cleared when headers arrive: the bound covers the body read too, and
 * aborting an already-consumed response is a no-op.
 */
export function timedFetch(url: string, init: RequestInit = {}, timeoutMs = 15_000): Promise<Response> {
  const caller = init.signal ?? undefined;
  if (!caller && typeof AbortSignal !== 'undefined' && typeof AbortSignal.timeout === 'function') {
    return fetch(url, { ...init, signal: AbortSignal.timeout(timeoutMs) });
  }
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  if (caller) {
    if (caller.aborted) controller.abort();
    else caller.addEventListener('abort', () => controller.abort(), { once: true });
  }
  controller.signal.addEventListener('abort', () => clearTimeout(timer), { once: true });
  return fetch(url, { ...init, signal: controller.signal });
}
