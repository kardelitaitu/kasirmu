// @vitest-environment jsdom
import React from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createRoot, type Root } from 'react-dom/client';
import { act } from 'react';
import OtpInput, { OTP_LABELS } from '../OtpInput';
import AccountRegion from '../account/AccountRegion';
import AccountLicense from '../account/AccountLicense';
import { labelMap } from '../../i18n';
import { DWELL_MS, initHeroCarousel, initHeroCarousels, pillClass } from '../../lib/hero-carousel';

(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;

const LABELS: Record<string, string> = {
  'account.region': 'Billing region',
  'account.regionHint': 'hint',
  'account.regionSaved': 'Region saved',
  'signup.regionGlobal': 'Global',
  'signup.regionIndonesia': 'Indonesia',
  'account.license': 'License',
  'account.licenseKey': 'License key',
  'account.noLicenseKey': 'No license key yet',
  'account.tier': 'Tier',
  'account.status': 'Status',
  'account.expires': 'Expires',
  'account.copyKey': 'Copy key',
  'account.copied': 'Copied!',
  'account.statusActive': 'Active',
  'account.statusExpired': 'Expired',
  'account.statusRevoked': 'Revoked',
  'account.statusSuspended': 'Suspended',
  'account.statusActivated': 'Activated',
  'account.statusUnavailable': 'Status unavailable',
};

let roots: Root[] = [];
let containers: HTMLElement[] = [];
async function render(node: React.ReactNode) {
  const container = document.createElement('div');
  document.body.appendChild(container);
  const root = createRoot(container);
  roots.push(root); containers.push(container);
  await act(async () => { root.render(node); });
  return container;
}
afterEach(async () => {
  for (const r of roots) await act(async () => { r.unmount(); });
  roots = []; containers.forEach((c) => c.remove()); containers = [];
  vi.useRealTimers(); vi.restoreAllMocks();
  document.body.innerHTML = '';
});
const key = async (el: Element, k: string) => {
  await act(async () => {
    el.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }));
  });
};

describe('OtpInput keyboard boundaries', () => {
  it('arrows move within bounds and stop at both ends; backspace on empty deletes previous', async () => {
    const onChange = vi.fn();
    const c = await render(<OtpInput labels={labelMap('en', OTP_LABELS)} value="12" onChange={onChange} autoFocus={false} />);
    const inputs = [...c.querySelectorAll('input')];
    inputs[0].focus(); await key(inputs[0], 'ArrowLeft');
    expect(document.activeElement).toBe(inputs[0]);
    await key(inputs[0], 'ArrowRight');
    expect(document.activeElement).toBe(inputs[1]);
    inputs[5].focus(); await key(inputs[5], 'ArrowRight');
    expect(document.activeElement).toBe(inputs[5]);
    // Empty box 2 (index 2): backspace deletes digit 1 and focuses box 1.
    inputs[2].focus(); await key(inputs[2], 'Backspace');
    expect(onChange).toHaveBeenLastCalledWith('1');
    expect(document.activeElement).toBe(inputs[1]);
    // Backspace on a filled box is left to the browser (no custom onChange).
    onChange.mockClear();
    await key(inputs[0], 'Backspace');
    expect(onChange).not.toHaveBeenCalled();
    // Unrelated key is ignored.
    await key(inputs[0], 'a');
    expect(onChange).not.toHaveBeenCalled();
  });

  it('clearing a digit and non-digit paste are honest no-ops for completion', async () => {
    const onChange = vi.fn(); const onComplete = vi.fn();
    const c = await render(<OtpInput labels={labelMap('en', OTP_LABELS)} value="123456" onChange={onChange} onComplete={onComplete} autoFocus={false} />);
    const inputs = [...c.querySelectorAll('input')];
    await act(async () => {
      Object.defineProperty(inputs[2], 'value', { value: '', configurable: true, writable: true });
      inputs[2].dispatchEvent(new Event('input', { bubbles: true }));
    });
    expect(onChange).toHaveBeenLastCalledWith('12456');
    onChange.mockClear();
    await act(async () => {
      const ev = new Event('paste', { bubbles: true, cancelable: true }) as ClipboardEvent;
      Object.defineProperty(ev, 'clipboardData', { value: { getData: () => 'abcdef' } });
      inputs[0].dispatchEvent(ev);
    });
    expect(onChange).not.toHaveBeenCalled();
    expect(onComplete).not.toHaveBeenCalled();
    // Partial paste fills without completing.
    await act(async () => {
      const ev = new Event('paste', { bubbles: true, cancelable: true }) as ClipboardEvent;
      Object.defineProperty(ev, 'clipboardData', { value: { getData: () => '98' } });
      inputs[0].dispatchEvent(ev);
    });
    expect(onChange).toHaveBeenLastCalledWith('98');
    expect(onComplete).not.toHaveBeenCalled();
  });
});

describe('AccountRegion listbox edges', () => {
  it('keyboard open/navigate bounds/escape/select and blur rules', async () => {
    vi.useFakeTimers();
    const onRegionChange = vi.fn();
    const c = await render(<AccountRegion labels={LABELS} region="global" onRegionChange={onRegionChange} />);
    const trigger = c.querySelector<HTMLButtonElement>('[aria-haspopup="listbox"]')!;
    trigger.focus();
    await key(trigger, 'ArrowUp'); // opens too
    await act(async () => { vi.advanceTimersByTime(1); });
    let options = [...c.querySelectorAll<HTMLButtonElement>('[data-region-option]')];
    expect(options).toHaveLength(2);
    expect(document.activeElement).toBe(options[0]);
    await key(options[0], 'ArrowUp'); // at top: stays
    expect(document.activeElement).toBe(options[0]);
    await key(options[0], 'ArrowDown');
    expect(document.activeElement).toBe(options[1]);
    await key(options[1], 'ArrowDown'); // at bottom: stays
    expect(document.activeElement).toBe(options[1]);
    // Blur into the listbox keeps it open.
    await act(async () => {
      trigger.dispatchEvent(new FocusEvent('focusout', { bubbles: true, relatedTarget: options[1] }));
      trigger.dispatchEvent(new FocusEvent('blur', { bubbles: false, relatedTarget: options[1] }));
    });
    // React onBlur is focusout-based; directly exercise via focus move:
    options[1].focus();
    expect(c.querySelector('[role="listbox"]')).not.toBeNull();
    // Escape from an option closes and refocuses trigger.
    await key(options[1], 'Escape');
    expect(c.querySelector('[role="listbox"]')).toBeNull();
    expect(document.activeElement).toBe(trigger);
    // Reopen by click, Escape on trigger closes.
    await act(async () => { trigger.click(); });
    expect(c.querySelector('[role="listbox"]')).not.toBeNull();
    await key(trigger, 'Escape');
    expect(c.querySelector('[role="listbox"]')).toBeNull();
    // Select via Enter on option; saved message appears then expires.
    await act(async () => { trigger.click(); });
    options = [...c.querySelectorAll<HTMLButtonElement>('[data-region-option]')];
    await key(options[1], 'Enter');
    expect(onRegionChange).toHaveBeenCalledWith('id');
    expect(c.textContent).toContain('Region saved');
    expect(document.activeElement).toBe(trigger);
    await act(async () => { vi.advanceTimersByTime(3001); });
    expect(c.textContent).not.toContain('Region saved');
    // Blur outside closes after the guard delay.
    await act(async () => { trigger.click(); });
    expect(c.querySelector('[role="listbox"]')).not.toBeNull();
    await act(async () => {
      trigger.dispatchEvent(new FocusEvent('focusout', { bubbles: true, relatedTarget: document.body }));
    });
    await act(async () => { vi.advanceTimersByTime(151); });
    expect(c.querySelector('[role="listbox"]')).toBeNull();
  });
});

describe('AccountLicense status and copy edges', () => {
  const base = { locale: 'en', labels: LABELS, tierKey: 'pro' };
  it('missing licence: suspended/revoked tenant shows through, active tenant does not invent active', async () => {
    for (const [tenantStatus, shown] of [['suspended', 'Suspended'], ['revoked', 'Revoked']] as const) {
      const c = await render(<AccountLicense {...base} tenantStatus={tenantStatus} />);
      expect(c.textContent).toContain(shown);
      expect(c.textContent).toContain('No license key yet');
    }
    const c = await render(<AccountLicense {...base} tenantStatus="active" />);
    expect(c.textContent).not.toContain('Active');
  });

  it('activated licence past expiry reads expired; future expiry keeps activated', async () => {
    const past = await render(<AccountLicense {...base} tenantStatus="active" license={{ key: 'OZ-1', tierKey: 'pro', status: 'activated', expiresAt: '2020-01-01' }} />);
    expect(past.textContent).toContain('Expired');
    const future = await render(<AccountLicense {...base} tenantStatus="active" license={{ key: 'OZ-2', tierKey: 'pro', status: 'activated', expiresAt: '2999-01-01' }} />);
    expect(future.textContent).toContain('Activated');
  });

  it('copy: clipboard success shows Copied then expires; failure paths never claim success', async () => {
    vi.useFakeTimers();
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    const c = await render(<AccountLicense {...base} tenantStatus="active" license={{ key: 'OZ-KEY', tierKey: 'pro', status: 'active' }} />);
    const btn = [...c.querySelectorAll('button')].find((b) => b.textContent?.includes('Copy'))!;
    await act(async () => { btn.click(); });
    expect(writeText).toHaveBeenCalledWith('OZ-KEY');
    expect(c.textContent).toContain('Copied!');
    await act(async () => { vi.advanceTimersByTime(2501); });
    expect(c.textContent).not.toContain('Copied!');

    // Clipboard rejects -> execCommand fallback true -> Copied.
    writeText.mockRejectedValue(new Error('denied'));
    const exec = vi.fn().mockReturnValue(true);
    Object.defineProperty(document, 'execCommand', { value: exec, configurable: true });
    await act(async () => { btn.click(); });
    expect(exec).toHaveBeenCalledWith('copy');
    expect(c.textContent).toContain('Copied!');
    await act(async () => { vi.advanceTimersByTime(2501); });

    // execCommand false -> no success claim.
    exec.mockReturnValue(false);
    await act(async () => { btn.click(); });
    expect(c.textContent).not.toContain('Copied!');

    // execCommand throws -> swallowed, still no claim.
    exec.mockImplementation(() => { throw new Error('nope'); });
    await act(async () => { btn.click(); });
    expect(c.textContent).not.toContain('Copied!');
  });
});

describe('hero carousel ready/resume/dispose edges', () => {
  function skeleton(ready: boolean[]) {
    const slides = ready.map((r, i) => `<div data-slide-id="s${i}" data-slide-ready="${r}"></div>`).join('');
    const pills = ready.map((_, i) => `<button type="button" data-carousel-pill class="${pillClass(i === 0)}">${i}</button>`).join('');
    return `<div data-carousel><div data-carousel-track></div><div data-carousel-pills>${pills}</div>${slides}</div>`;
  }
  it('auto-advance skips not-ready slides; single ready slide never schedules', async () => {
    vi.useFakeTimers();
    window.matchMedia = vi.fn().mockImplementation((q: string) => ({ matches: false, media: q, addEventListener: vi.fn(), removeEventListener: vi.fn() })) as unknown as typeof window.matchMedia;
    document.body.innerHTML = skeleton([true, false, true]);
    const root = document.querySelector<HTMLElement>('[data-carousel]')!;
    const dispose = initHeroCarousel(root)!;
    const track = root.querySelector<HTMLElement>('[data-carousel-track]')!;
    await act(async () => { vi.advanceTimersByTime(DWELL_MS); });
    expect(track.style.transform).toBe('translateX(-200%)');
    await act(async () => { vi.advanceTimersByTime(DWELL_MS); });
    expect(track.style.transform).toBe('translateX(0%)');
    dispose();
    document.body.innerHTML = skeleton([true, false, false]);
    const root2 = document.querySelector<HTMLElement>('[data-carousel]')!;
    const dispose2 = initHeroCarousel(root2)!;
    await act(async () => { vi.advanceTimersByTime(DWELL_MS * 3); });
    expect(root2.querySelector<HTMLElement>('[data-carousel-track]')!.style.transform).toBe('');
    dispose2();
  });

  it('releasing an unheld pause does not reset dwell; initHeroCarousels skips ready roots and disposes on swap', async () => {
    vi.useFakeTimers();
    window.matchMedia = vi.fn().mockImplementation((q: string) => ({ matches: false, media: q, addEventListener: vi.fn(), removeEventListener: vi.fn() })) as unknown as typeof window.matchMedia;
    document.body.innerHTML = skeleton([true, true]);
    initHeroCarousels();
    const root = document.querySelector<HTMLElement>('[data-carousel]')!;
    const bar = root.querySelector<HTMLElement>('[data-carousel-pills]')!;
    const track = root.querySelector<HTMLElement>('[data-carousel-track]')!;
    // mouseleave without enter: dwell from init must still fire on time.
    await act(async () => { vi.advanceTimersByTime(DWELL_MS - 1); });
    bar.dispatchEvent(new MouseEvent('mouseleave', { bubbles: true }));
    await act(async () => { vi.advanceTimersByTime(1); });
    expect(track.style.transform).toBe('translateX(-100%)');
    // Second init is a no-op for the ready root (no double timer).
    initHeroCarousels();
    document.dispatchEvent(new Event('astro:before-swap'));
    await act(async () => { vi.advanceTimersByTime(DWELL_MS * 2); });
    expect(track.style.transform).toBe('translateX(-100%)');
    // Incomplete markup: no disposer, no throw.
    document.body.innerHTML = '<div data-carousel></div>';
    expect(() => initHeroCarousels()).not.toThrow();
  });
});
