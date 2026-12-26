/**
 * Docs/guide article enhancements, externalised from DocsLayout's and the
 * guide template's inline scripts so CSP can drop script 'unsafe-inline'
 * for these pages. Locale strings arrive as data attributes on the
 * DocsFeatures marker element (an external script cannot import the
 * dictionaries without shipping them); variant="guide" runs only the TOC
 * disclosure behaviour, variant="docs" adds copy-code buttons, the TOC
 * scroll spy, and the feedback widget.
 */
export interface DocsFeatureStrings {
  copyCode: string;
  copiedCode: string;
  copyCodeLabel: string;
  feedbackThanksYes: string;
  feedbackThanksNo: string;
}

export function setupDocsFeatures(strings: DocsFeatureStrings): void {
  const { copyCode, copiedCode, copyCodeLabel, feedbackThanksYes, feedbackThanksNo } =
    strings;

  // 1. Copy code buttons on pre blocks
  document.querySelectorAll('.docs-content pre').forEach((pre) => {
    if (pre.parentElement?.classList.contains('code-block-wrapper')) return;
    const wrapper = document.createElement('div');
    wrapper.className = 'code-block-wrapper';
    pre.parentNode?.insertBefore(wrapper, pre);
    wrapper.appendChild(pre);

    const btn = document.createElement('button');
    btn.className = 'copy-code-btn';
    btn.type = 'button';
    btn.textContent = copyCode;
    btn.setAttribute('aria-label', copyCodeLabel);
    btn.addEventListener('click', async () => {
      const code = pre.querySelector('code')?.innerText || (pre as HTMLElement).innerText;
      try {
        await navigator.clipboard.writeText(code);
        btn.textContent = copiedCode;
        btn.classList.add('text-green-500');
        setTimeout(() => {
          btn.textContent = copyCode;
          btn.classList.remove('text-green-500');
        }, 2000);
      } catch {}
    });
    wrapper.appendChild(btn);
  });

  // 2. Active TOC scroll spy
  const headings = Array.from(
    document.querySelectorAll<HTMLElement>('.docs-content h2, .docs-content h3'),
  );
  const tocLinks = Array.from(document.querySelectorAll('[data-toc-link]'));
  if (headings.length && tocLinks.length) {
    // rAF-throttled: a raw scroll listener reading offsetTop per event
    // forces layout on every trackpad tick (Safari fires scroll at display
    // rate during momentum), which reads as scroll jank on docs pages.
    // Heading positions are cached and refreshed on resize instead.
    let tops = headings.map((h) => h.offsetTop);
    let ticking = false;
    const update = () => {
      ticking = false;
      const scrollPos = window.scrollY + 120;
      let currentId = '';
      headings.forEach((h, i) => {
        if (tops[i] <= scrollPos) currentId = h.id;
      });
      tocLinks.forEach((link) => {
        const isActive = link.getAttribute('href') === `#${currentId}`;
        link.classList.toggle('text-link', isActive);
        link.classList.toggle('font-medium', isActive);
        link.classList.toggle('text-muted', !isActive);
      });
    };
    const onScroll = () => {
      if (!ticking) {
        ticking = true;
        requestAnimationFrame(update);
      }
    };
    window.addEventListener('scroll', onScroll, { passive: true });
    window.addEventListener('resize', () => {
      tops = headings.map((h) => h.offsetTop);
      onScroll();
    }, { passive: true });
    update();
  }

  // 3. Feedback buttons
  const fbWrap = document.querySelector('[data-doc-feedback-wrap]');
  const btnYes = document.querySelector('[data-doc-feedback-yes]');
  const btnNo = document.querySelector('[data-doc-feedback-no]');
  if (fbWrap && btnYes && btnNo) {
    // Answering replaces the two buttons, which removes the element the
    // press landed on — an element that no longer exists cannot hold
    // focus, so it fell to <body> and a keyboard user was restarted at
    // the top of the page (measured in a browser 2026-09-23 at 390px
    // and 1440px, en and id). The acknowledgement takes focus instead: it
    // IS the outcome, it is read once when focused, and it is deliberately
    // NOT also a live region — focus plus a live region would announce
    // the same sentence twice.
    const acknowledge = (text: string, tone: string) => {
      const ack = document.createElement('span');
      ack.className = 'text-xs font-semibold ' + tone;
      ack.textContent = text;
      ack.tabIndex = -1;
      fbWrap.replaceChildren(ack);
      ack.focus();
    };
    btnYes.addEventListener('click', () => {
      acknowledge('✓ ' + feedbackThanksYes, 'text-green-500');
    });
    btnNo.addEventListener('click', () => {
      acknowledge(feedbackThanksNo, 'text-muted');
    });
  }
}

/** Guide TOC starts collapsed on small screens, open where there is room.
 * Geometry at >=1024px is already expanded by CSS (global.css
 * [data-guide-toc] rule) so this only syncs the `open` state —
 * flipping it after load must never move layout (CLS pin). */
export function applyGuideToc(): void {
  const toc = document.querySelector<HTMLDetailsElement>('[data-guide-toc]');
  if (!toc) return;
  toc.open = window.matchMedia('(min-width: 1024px)').matches;
  // CSS keeps the content visible at >=1024px even while closed (CLS
  // geometry reserve), which would make a deliberate collapse a no-op
  // with aria-expanded lying. A summary click at that width marks the
  // intent; CSS then stops forcing visibility. Click fires before the
  // native toggle, so toc.open still holds the pre-click state.
  if (!toc.dataset.tocBound) {
    toc.dataset.tocBound = '';
    toc.querySelector('summary')?.addEventListener('click', () => {
      if (!window.matchMedia('(min-width: 1024px)').matches) return;
      if (toc.open) toc.dataset.tocUserClosed = '';
      else delete toc.dataset.tocUserClosed;
    });
  }
}

function init(): void {
  const marker = document.querySelector<HTMLElement>('[data-docs-features]');
  if (!marker) return;
  if (marker.dataset.variant === 'guide') {
    applyGuideToc();
    return;
  }
  setupDocsFeatures({
    copyCode: marker.dataset.copyCode ?? '',
    copiedCode: marker.dataset.copiedCode ?? '',
    copyCodeLabel: marker.dataset.copyCodeLabel ?? '',
    feedbackThanksYes: marker.dataset.feedbackThanksYes ?? '',
    feedbackThanksNo: marker.dataset.feedbackThanksNo ?? '',
  });
}

init();
document.addEventListener('astro:page-load', init);
document.addEventListener('astro:after-swap', applyGuideToc);
