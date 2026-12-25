// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { labelMap } from '../../i18n';
import { RUNTIME_CONFIG_EVENT } from '../../lib/runtime-config';

(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;

/** Deliver config as the Worker does: global, then event (late answer). */
async function configArrives(config: Window['__OZ_CONFIG__']): Promise<void> {
  await act(async () => {
    window.__OZ_CONFIG__ = config;
    window.dispatchEvent(new Event(RUNTIME_CONFIG_EVENT));
    await new Promise((r) => setTimeout(r, 10));
  });
}

/** Set React-controlled value via native setter so React picks it up. */
function setNativeValue(el: HTMLInputElement | HTMLTextAreaElement, value: string): void {
  const proto = el instanceof HTMLTextAreaElement
    ? HTMLTextAreaElement.prototype
    : HTMLInputElement.prototype;
  const nativeSetter = Object.getOwnPropertyDescriptor(proto, 'value')!.set!;
  nativeSetter.call(el, value);
  el.dispatchEvent(new Event('input', { bubbles: true }));
}

async function renderContact(locale: string) {
  const container = document.createElement('div');
  document.body.appendChild(container);
  const root = createRoot(container);
  const { default: ContactForm, SUPPORT_LABELS } = await import('../ContactForm');
  await act(async () => {
    root.render(<ContactForm labels={labelMap(locale, SUPPORT_LABELS)} />);
    await new Promise((r) => setTimeout(r, 10));
  });
  return { container, root };
}

function getSubmitButton(container: HTMLElement): HTMLButtonElement {
  return container.querySelector('button[type="submit"]') as HTMLButtonElement;
}

function getInputByName(container: HTMLElement, name: string): HTMLInputElement {
  return container.querySelector(`input[name="${name}"], textarea[name="${name}"], input[type="${name}"], input[type="${name}"]`) as HTMLInputElement;
}

function getInputByPlaceholder(container: HTMLElement, placeholder: string): HTMLInputElement | HTMLTextAreaElement {
  const inputs = container.querySelectorAll('input, textarea');
  for (const input of inputs) {
    if (input.getAttribute('placeholder')?.includes(placeholder)) return input as HTMLInputElement | HTMLTextAreaElement;
  }
  throw new Error(`Input with placeholder containing "${placeholder}" not found`);
}

beforeEach(() => {
  vi.clearAllMocks();
  // Production shape: config advertises the route; read at submit.
  window.__OZ_CONFIG__ = { contactEndpoint: '/api/contact' };
});

afterEach(() => {
  vi.unstubAllGlobals();
  document.body.innerHTML = '';
});

describe('ContactForm', () => {
  it('renders the form with name, email, and message fields', async () => {
    const { container, root } = await renderContact('en');
    try {
      expect(container.querySelector('form')).not.toBeNull();
      expect(container.querySelector('input[type="text"]')).not.toBeNull();
      expect(container.querySelector('input[type="email"]')).not.toBeNull();
      expect(container.querySelector('textarea')).not.toBeNull();
      expect(getSubmitButton(container)).not.toBeNull();
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('renders i18n labels for Indonesian locale', async () => {
    const { container, root } = await renderContact('id');
    try {
      expect(container.textContent).toContain('Kirim pesan');
      expect(container.textContent).toContain('Nama');
      expect(container.textContent).toContain('Pesan');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('submits form data and shows success state', async () => {
    const fetchMock = vi.fn().mockResolvedValue({ ok: true });
    vi.stubGlobal('fetch', fetchMock);
    const { container, root } = await renderContact('en');
    try {
      const nameInput = getInputByPlaceholder(container, 'Your name');
      const emailInput = getInputByPlaceholder(container, 'you@example.com');
      const messageInput = getInputByPlaceholder(container, 'How can we help?');

      await act(async () => {
        setNativeValue(nameInput as HTMLInputElement, 'Test User');
      });
      await act(async () => {
        setNativeValue(emailInput as HTMLInputElement, 'test@example.com');
      });
      await act(async () => {
        setNativeValue(messageInput as HTMLTextAreaElement, 'Hello, I need help with something specific.');
      });

      await act(async () => {
        const form = container.querySelector('form') as HTMLFormElement;
        form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
      });

      expect(container.textContent).toContain('Thanks! Your message is on its way');
      expect(fetchMock).toHaveBeenCalledWith('/api/contact', {
        method: 'POST',
        signal: expect.any(AbortSignal),
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          name: 'Test User',
          email: 'test@example.com',
          message: 'Hello, I need help with something specific.',
        }),
      });
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('shows error state when fetch fails', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({ ok: false, status: 500 }));
    const { container, root } = await renderContact('en');
    try {
      await act(async () => {
        const form = container.querySelector('form') as HTMLFormElement;
        form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
      });

      expect(container.textContent).toContain("Couldn't send your message");
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('offers a mailto fallback with the entered message in the error state', async () => {
    // POST failure must still offer a prefilled mailto.
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({ ok: false, status: 500 }));
    const { container, root } = await renderContact('en');
    try {
      const nameInput = getInputByPlaceholder(container, 'Your name');
      const emailInput = getInputByPlaceholder(container, 'you@example');
      const messageInput = getInputByPlaceholder(container, 'How can we help?');
      await act(async () => {
        setNativeValue(nameInput as HTMLInputElement, 'Bob');
        setNativeValue(emailInput as HTMLInputElement, 'bob@example.com');
        setNativeValue(messageInput as HTMLTextAreaElement, 'My printer stopped working.');
      });
      await act(async () => {
        const form = container.querySelector('form') as HTMLFormElement;
        form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
      });

      const mailto = container.querySelector('a[href^="mailto:"]') as HTMLAnchorElement | null;
      expect(mailto).not.toBeNull();
      expect(mailto?.getAttribute('href')).toContain('support@kasir.mu');
      expect(mailto?.getAttribute('href')).toContain(encodeURIComponent('Support: Bob'));
      expect(mailto?.getAttribute('href')).toContain(encodeURIComponent('My printer stopped working.'));
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('honeypot field triggers fake success without sending', async () => {
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);
    const { container, root } = await renderContact('en');
    try {
      // Honeypot: name="website", visually hidden.
      const honeypot = container.querySelector('input[name="website"]') as HTMLInputElement;
      expect(honeypot).not.toBeNull();
      expect(honeypot.closest('label')?.getAttribute('aria-hidden')).toBe('true');

      await act(async () => {
        setNativeValue(honeypot, 'https://spam-bot.example');
      });

      const nameInput = getInputByPlaceholder(container, 'Your name');
      const emailInput = getInputByPlaceholder(container, 'you@example.com');
      const messageInput = getInputByPlaceholder(container, 'How can we help?');
      await act(async () => {
        setNativeValue(nameInput as HTMLInputElement, 'Bot Name');
        setNativeValue(emailInput as HTMLInputElement, 'bot@spam.com');
        setNativeValue(messageInput as HTMLTextAreaElement, 'Buy cheap watches now!!!');
      });

      await act(async () => {
        const form = container.querySelector('form') as HTMLFormElement;
        form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
      });

      expect(fetchMock).not.toHaveBeenCalled();
      expect(container.textContent).toContain('Thanks! Your message is on its way');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('moves focus to the confirmation when the form is replaced by it', async () => {
    // Disabled submit + replaced form stranded focus on <body>
    // (measured 2026-09-23, 390/1440px, en/id).
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({ ok: true }));
    const { container, root } = await renderContact('en');
    try {
      const submit = getSubmitButton(container);
      act(() => submit.focus());
      expect(document.activeElement).toBe(submit);

      await act(async () => {
        const form = container.querySelector('form') as HTMLFormElement;
        form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
      });
      await act(async () => {
        await new Promise((r) => setTimeout(r, 20));
      });

      const confirmation = container.querySelector('p[tabindex="-1"]') as HTMLParagraphElement;
      expect(confirmation).not.toBeNull();
      expect(document.activeElement).toBe(confirmation);
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('puts focus back on the retry button when sending fails', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({ ok: false }));
    const { container, root } = await renderContact('en');
    try {
      // Start focus in a field: jsdom doesn't model focus falling to <body>.
      const email = container.querySelector('input[type="email"]') as HTMLInputElement;
      act(() => email.focus());
      expect(document.activeElement).toBe(email);

      await act(async () => {
        const form = container.querySelector('form') as HTMLFormElement;
        form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
      });
      await act(async () => {
        await new Promise((r) => setTimeout(r, 20));
      });

      // Form survives; focus returns to the retry button.
      expect(container.querySelector('[role="alert"]')).not.toBeNull();
      expect(document.activeElement).toBe(getSubmitButton(container));
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('focuses the first field when "Send another message" brings the form back', async () => {
    // Panel control removed by the press; focus must not fall to <body>.
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({ ok: true }));
    const { container, root } = await renderContact('en');
    try {
      await act(async () => {
        const form = container.querySelector('form') as HTMLFormElement;
        form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
      });
      await act(async () => {
        await new Promise((r) => setTimeout(r, 20));
      });
      const sendAnother = Array.from(container.querySelectorAll('button')).find((b) =>
        b.textContent?.includes('Send another'),
      ) as HTMLButtonElement;
      act(() => sendAnother.focus());
      await act(async () => {
        sendAnother.click();
      });
      await act(async () => {
        await new Promise((r) => setTimeout(r, 20));
      });

      const firstField = container.querySelector('form input[type="text"]') as HTMLInputElement;
      expect(document.activeElement).toBe(firstField);
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('"Send another message" button returns to form', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({ ok: true }));
    const { container, root } = await renderContact('en');
    try {
      await act(async () => {
        const form = container.querySelector('form') as HTMLFormElement;
        form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
      });
      expect(container.textContent).toContain('Thanks!');

      const sendAnother = Array.from(container.querySelectorAll('button')).find(
        (b) => b.textContent?.includes('Send another'),
      ) as HTMLButtonElement;
      expect(sendAnother).not.toBeNull();

      await act(async () => {
        sendAnother.click();
      });

      expect(container.querySelector('form')).not.toBeNull();
      expect(getSubmitButton(container)).not.toBeNull();
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('submit button is disabled while sending', async () => {
    let resolveFetch: (v: unknown) => void;
    vi.stubGlobal(
      'fetch',
      vi.fn(() => new Promise((resolve) => { resolveFetch = resolve; })),
    );
    const { container, root } = await renderContact('en');
    try {
      await act(async () => {
        const form = container.querySelector('form') as HTMLFormElement;
        form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
      });

      const btn = getSubmitButton(container);
      expect(btn.disabled).toBe(true);
      expect(btn.textContent).toContain('Sending');

      await act(async () => {
        resolveFetch!({ ok: true });
        await new Promise((r) => setTimeout(r, 10));
      });
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('trims whitespace and lowercases email on submit', async () => {
    const fetchMock = vi.fn().mockResolvedValue({ ok: true });
    vi.stubGlobal('fetch', fetchMock);
    const { container, root } = await renderContact('en');
    try {
      const nameInput = getInputByPlaceholder(container, 'Your name');
      const emailInput = getInputByPlaceholder(container, 'you@example.com');
      const messageInput = getInputByPlaceholder(container, 'How can we help?');

      await act(async () => {
        setNativeValue(nameInput as HTMLInputElement, '  Padded Name  ');
        setNativeValue(emailInput as HTMLInputElement, '  USER@EXAMPLE.COM  ');
        setNativeValue(messageInput as HTMLTextAreaElement, '   Padded message body.   ');
      });

      await act(async () => {
        const form = container.querySelector('form') as HTMLFormElement;
        form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
      });

      expect(fetchMock).toHaveBeenCalledWith('/api/contact', {
        method: 'POST',
        signal: expect.any(AbortSignal),
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          name: 'Padded Name',
          email: 'user@example.com',
          message: 'Padded message body.',
        }),
      });
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('posts to the endpoint the runtime config advertises', async () => {
    const fetchMock = vi.fn().mockResolvedValue({ ok: true });
    vi.stubGlobal('fetch', fetchMock);
    window.__OZ_CONFIG__ = { contactEndpoint: 'https://license.example/api/v1/web/contact' };
    const { container, root } = await renderContact('en');
    try {
      await act(async () => {
        setNativeValue(getInputByPlaceholder(container, 'Your name') as HTMLInputElement, 'A');
        setNativeValue(getInputByPlaceholder(container, 'you@example.com') as HTMLInputElement, 'a@example.com');
        setNativeValue(getInputByPlaceholder(container, 'How can we help?') as HTMLTextAreaElement, 'Body long enough.');
      });
      await act(async () => {
        container.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
      });
      expect(fetchMock).toHaveBeenCalledTimes(1);
      expect(fetchMock.mock.calls[0][0]).toBe('https://license.example/api/v1/web/contact');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('offers the mailto fallback and posts nothing when the form is used with no route', async () => {
    // Empty PUBLIC_CONTACT_ENDPOINT contract: no hardcoded '/api/contact'
    // POST to a route static hosts lack (measured 2026-09-23).
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);
    // Engaged path: form was up when config answered, degrades on submit.
    window.__OZ_CONFIG__ = undefined;
    const { container, root } = await renderContact('en');
    try {
      await act(async () => {
        setNativeValue(getInputByPlaceholder(container, 'Your name') as HTMLInputElement, 'Audit Tester');
        setNativeValue(getInputByPlaceholder(container, 'you@example.com') as HTMLInputElement, 'audit@example.com');
        setNativeValue(getInputByPlaceholder(container, 'How can we help?') as HTMLTextAreaElement, 'Body long enough.');
      });
      await configArrives({ contactEndpoint: null });
      await act(async () => {
        container.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
      });
      expect(fetchMock).not.toHaveBeenCalled();
      const mailto = container.querySelector('a[href^="mailto:"]');
      expect(mailto?.getAttribute('href')).toContain('support@kasir.mu');
      expect(mailto?.getAttribute('href')).toContain('Audit%20Tester');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Up-front state: does this deployment have a route? ──
// Live 2026-09-23: 503 on every submit while form was offered. No route
// in config => lead with mailto; other deployments unchanged.

describe('ContactForm — route availability', () => {
  const mailtoPrimary = (container: HTMLElement) =>
    container.querySelector('form') === null && container.querySelector('a[href^="mailto:"]') !== null;

  it('leads with the mailto path, and no form, when the config says there is no route', async () => {
    window.__OZ_CONFIG__ = { contactEndpoint: null };
    const { container, root } = await renderContact('en');
    try {
      expect(container.querySelector('form')).toBeNull();
      const mailto = container.querySelector('a[href^="mailto:"]');
      expect(mailto?.getAttribute('href')).toContain('support@kasir.mu');
      // The only control left: primary affordance, not a footnote.
      expect(container.querySelectorAll('a, button').length).toBe(1);
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('states why, in the reader\u2019s own language', async () => {
    window.__OZ_CONFIG__ = { contactEndpoint: null };
    const en = await renderContact('en');
    try {
      expect(en.container.textContent).toContain('available right now');
    } finally {
      act(() => en.root.unmount());
      en.container.remove();
    }
    const id = await renderContact('id');
    try {
      expect(id.container.textContent).toContain('Formulir kontak tidak tersedia');
    } finally {
      act(() => id.root.unmount());
      id.container.remove();
    }
  });

  it('keeps the form when the config arrives after the visitor has started', async () => {
    window.__OZ_CONFIG__ = undefined;
    const { container, root } = await renderContact('en');
    try {
      expect(container.querySelector('form')).not.toBeNull();
      await act(async () => {
        setNativeValue(getInputByPlaceholder(container, 'Your name') as HTMLInputElement, 'Audit Tester');
      });
      await configArrives({ contactEndpoint: null });
      // Work survives; warning moves above the form.
      expect(container.querySelector('form')).not.toBeNull();
      expect((container.querySelector('input[type="text"]') as HTMLInputElement).value).toBe('Audit Tester');
      expect(container.textContent).toContain('available right now');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('does not swap the form out of the field a keyboard user is sitting in', async () => {
    // Focus inside the form must survive the config landing.
    window.__OZ_CONFIG__ = undefined;
    const { container, root } = await renderContact('en');
    try {
      const name = getInputByPlaceholder(container, 'Your name') as HTMLInputElement;
      await act(async () => { name.focus(); });
      await configArrives({ contactEndpoint: null });
      expect(container.querySelector('form')).not.toBeNull();
      expect(document.activeElement).toBe(name);
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('leaves a configured deployment on the form, with nothing extra rendered', async () => {
    window.__OZ_CONFIG__ = { contactEndpoint: '/api/contact' };
    const { container, root } = await renderContact('en');
    try {
      expect(container.querySelector('form')).not.toBeNull();
      expect(mailtoPrimary(container)).toBe(false);
      expect(container.textContent).not.toContain('available right now');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('leaves a host that never answers on the form', async () => {
    // Silence is not an answer: no config (static host) keeps the form.
    window.__OZ_CONFIG__ = undefined;
    const { container, root } = await renderContact('en');
    try {
      expect(container.querySelector('form')).not.toBeNull();
      expect(container.textContent).not.toContain('available right now');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Regression: input background ──
// Inputs must use bg-surface, never bg-primary (solid-blue fields bug).

describe('ContactForm — input field styling regression', () => {
  it('name input does not have a blue (bg-primary) background', async () => {
    const { container, root } = await renderContact('en');
    try {
      const nameInput = container.querySelector('input[type="text"]') as HTMLInputElement | null;
      expect(nameInput, 'name input should be rendered').not.toBeNull();
      expect(nameInput!.className).not.toContain('bg-primary');
      expect(nameInput!.className).toContain('bg-surface');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('email input does not have a blue (bg-primary) background', async () => {
    const { container, root } = await renderContact('en');
    try {
      const emailInput = container.querySelector('input[type="email"]') as HTMLInputElement | null;
      expect(emailInput, 'email input should be rendered').not.toBeNull();
      expect(emailInput!.className).not.toContain('bg-primary');
      expect(emailInput!.className).toContain('bg-surface');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });

  it('message textarea does not have a blue (bg-primary) background', async () => {
    const { container, root } = await renderContact('en');
    try {
      const textarea = container.querySelector('textarea') as HTMLTextAreaElement | null;
      expect(textarea, 'message textarea should be rendered').not.toBeNull();
      expect(textarea!.className).not.toContain('bg-primary');
      expect(textarea!.className).toContain('bg-surface');
    } finally {
      act(() => root.unmount());
      container.remove();
    }
  });
});

// ── Notify-me platform prefill ──
// ?platform=<p> must reach message/mailto subject; unknown values ignored.
describe('ContactForm — notify-me platform', () => {
  it('prefills the message and shows the platform for a valid ?platform=', async () => {
    window.history.replaceState(null, '', '/en/contact/?platform=macos');
    const { container, root } = await renderContact('en');
    try {
      const textarea = container.querySelector('textarea') as HTMLTextAreaElement;
      expect(textarea.value).toContain('macOS');
      expect(container.textContent).toContain('macOS');
    } finally {
      act(() => root.unmount());
      container.remove();
      window.history.replaceState(null, '', '/');
    }
  });

  it('leads with mailto, not the dead form, when unconfigured and only prefilled', async () => {
      // Live 2026-12-26: prefill counted as engagement, dead form shown.
    window.__OZ_CONFIG__ = { contactEndpoint: null };
    window.history.replaceState(null, '', '/en/contact/?platform=macos');
    const { container, root } = await renderContact('en');
    try {
      expect(container.querySelector('form')).toBeNull();
      const href = container.querySelector('a[href^="mailto:"]')?.getAttribute('href') ?? '';
      expect(href).toContain('support@kasir.mu');
      expect(href).toContain('subject=Interested%20in%20macOS');
      expect(decodeURIComponent(href)).toContain('I am interested in kasir.mu for macOS');
    } finally {
      act(() => root.unmount());
      container.remove();
      window.history.replaceState(null, '', '/');
    }
  });

  it('swaps to mailto when the unconfigured answer arrives after prefill only', async () => {
    window.__OZ_CONFIG__ = undefined;
    window.history.replaceState(null, '', '/en/contact/?platform=macos');
    const { container, root } = await renderContact('en');
    try {
      expect(container.querySelector('form')).not.toBeNull();
      await configArrives({ contactEndpoint: null });
      expect(container.querySelector('form')).toBeNull();
      expect(container.querySelector('a[href^="mailto:"]')).not.toBeNull();
    } finally {
      act(() => root.unmount());
      container.remove();
      window.history.replaceState(null, '', '/');
    }
  });

  it('keeps the form when a prefilled visitor has actually typed', async () => {
    window.__OZ_CONFIG__ = undefined;
    window.history.replaceState(null, '', '/en/contact/?platform=macos');
    const { container, root } = await renderContact('en');
    try {
      await act(async () => {
        setNativeValue(getInputByPlaceholder(container, 'Your name') as HTMLInputElement, 'Audit Tester');
      });
      await configArrives({ contactEndpoint: null });
      expect(container.querySelector('form')).not.toBeNull();
      expect(container.textContent).toContain('available right now');
    } finally {
      act(() => root.unmount());
      container.remove();
      window.history.replaceState(null, '', '/');
    }
  });

  it('ignores an unknown ?platform= value', async () => {
    window.history.replaceState(null, '', '/en/contact/?platform=evil-platform');
    const { container, root } = await renderContact('en');
    try {
      const textarea = container.querySelector('textarea') as HTMLTextAreaElement;
      expect(textarea.value).toBe('');
      expect(container.textContent).not.toContain('evil-platform');
    } finally {
      act(() => root.unmount());
      container.remove();
      window.history.replaceState(null, '', '/');
    }
  });
});

describe('ContactForm — funnel leftovers', () => {
  it('message field carries the min-length hint, describedby-linked', async () => {
    const { container, root } = await renderContact('id');
    const area = container.querySelector('textarea');
    expect(container.textContent).toContain('Minimal 10 karakter.');
    const describedBy = area?.getAttribute('aria-describedby') ?? '';
    expect(describedBy).not.toBe('');
    expect(container.querySelector(`#${describedBy}`)?.textContent).toContain('Minimal 10 karakter.');
    act(() => root.unmount());
    container.remove();
  });
});
