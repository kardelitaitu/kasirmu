/** Fetch with a bounded wait; abort surfaces as the caller's network fault. */
export function timedFetch(url: string, init: RequestInit = {}, timeoutMs = 15_000): Promise<Response> {
  const signal = typeof AbortSignal !== 'undefined' && 'timeout' in AbortSignal
    ? AbortSignal.timeout(timeoutMs)
    : init.signal;
  return fetch(url, { ...init, signal });
}
