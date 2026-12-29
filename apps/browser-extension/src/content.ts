// Floating "Download Video" button. Runs only after the user turned on
// media detection. It sees whether audio or video elements exist and talks
// to the extension worker. Only when the user picks a quality does it read
// the text around the playing element, to name the file sent to DKM.
import { caption, choose as pickTitle, fallbackName, pageTitle } from './title.ts';
(() => {
  type Item = { key: string; kind: string; label: string };
  // Text comes from the worker in the user's language; English until then.
  let t: Record<string, string> = {
    downloadVideo: 'Download Video',
    detected: 'Detected media',
    reading: 'Reading',
    sending: 'Sending',
    choose: 'Choose a quality',
    noStreams: 'No downloadable streams.',
    failed: 'Request failed.',
  };
  type Option = { label: string; index: number };
  // After the extension is reloaded or updated, this copy of the script is
  // orphaned: the runtime throws "Extension context invalidated". Remove the
  // button and stop watching the page instead of throwing.
  let stopped = false;
  const send = <T>(message: object) =>
    new Promise<{ value?: T; error?: string }>((resolve) => {
      try {
        // Reading runtime.id can itself throw once the context is gone.
        if (stopped || !chrome.runtime?.id) throw Error('orphaned');
        chrome.runtime.sendMessage(message, (reply) => {
          void chrome.runtime.lastError;
          resolve(reply ?? { error: 'offline' });
        });
      } catch {
        stop();
        resolve({ error: 'offline' });
      }
    });
  const hostEl = document.createElement('dkm-media');
  const root = hostEl.attachShadow({ mode: 'closed' });
  root.innerHTML = `<style>
  :host{all:initial}
  .b{position:fixed;z-index:2147483647;font:600 12px system-ui,sans-serif;background:#2854dc;color:#fff;border:0;border-radius:6px;padding:6px 10px;cursor:pointer;box-shadow:0 2px 8px #0006}
  .p{position:fixed;z-index:2147483647;width:280px;max-height:320px;overflow:auto;font:12px system-ui,sans-serif;background:#111827;color:#e5e7eb;border:1px solid #263244;border-radius:8px;padding:8px;box-shadow:0 4px 16px #0008}
  .p{overflow-x:hidden}.p button{display:block;width:100%;text-align:left;white-space:normal;overflow-wrap:anywhere;margin:2px 0;padding:6px;background:#0d1320;color:#e5e7eb;border:1px solid #263244;border-radius:4px;cursor:pointer}
  .p button:hover{border-color:#2854dc}.m{color:#94a3b8;margin:4px 2px}.x{float:right;width:auto!important;display:inline!important}
  </style><button class="b" hidden>Download Video</button><div class="p" hidden></div>`;
  const button = root.querySelector('.b') as HTMLButtonElement;
  const panel = root.querySelector('.p') as HTMLDivElement;
  let items: Item[] = [];
  let target: HTMLMediaElement | null = null;

  /** Caption-like text in the nearest container of the playing element
   * that is still smaller than the whole page. */
  function nearbyCaption(el: Element | null): string {
    // A post or reel (Facebook and most feeds mark one as an article):
    // its own text names the video, however large its markup is.
    const post = el?.closest('[role="article"], article, [aria-posinset]');
    if (post instanceof HTMLElement) {
      const text = caption(post.innerText || '');
      if (text) return text;
    }
    // A reel or short in a carousel shows no text; its link is labelled.
    // Only a label unique on the page names this one video: a generic
    // "Open reel" on every card would name them all alike.
    const label = el
      ?.closest('a[aria-label], [role="link"][aria-label]')
      ?.getAttribute('aria-label');
    if (label && document.querySelectorAll(`[aria-label="${CSS.escape(label)}"]`).length === 1) {
      const named = caption(label);
      if (named) return named;
    }
    for (
      let node = el?.parentElement, depth = 0;
      node && depth < 12;
      node = node.parentElement, depth++
    ) {
      if (node === document.body || node === document.documentElement) break;
      if (node.getElementsByTagName('*').length > 3000) break;
      const text = caption(node.innerText || '');
      if (text) return text;
    }
    return '';
  }
  function mediaTitle(): string {
    let session: string;
    try {
      const m = navigator.mediaSession?.metadata;
      // Sites often set only their own name here ("Facebook").
      session = m?.title
        ? pageTitle(m.title + (m.artist ? ' - ' + m.artist : ''), location.hostname)
        : '';
    } catch {
      session = '';
    }
    const og = document.querySelector<HTMLMetaElement>('meta[property="og:title"]')?.content;
    return pickTitle([
      session,
      nearbyCaption(target),
      og && pageTitle(og, location.hostname),
      pageTitle(document.title, location.hostname),
      fallbackName(location.hostname, new Date()),
    ]).slice(0, 200);
  }
  /** The video the user is watching: the largest visible area, a playing
   * element first. Feeds keep preloaded videos off screen at full size. */
  function largest() {
    let best: HTMLMediaElement | null = null,
      score = 0;
    for (const el of Array.from(document.querySelectorAll<HTMLMediaElement>('video, audio'))) {
      let area: number;
      if (el instanceof HTMLAudioElement) area = 1;
      else {
        const r = el.getBoundingClientRect();
        if (r.width < 120 || r.height < 68) continue;
        const w = Math.min(r.right, innerWidth) - Math.max(r.left, 0);
        const h = Math.min(r.bottom, innerHeight) - Math.max(r.top, 0);
        if (w <= 0 || h <= 0) continue;
        area = w * h;
      }
      const s = area * (el.paused ? 1 : 4);
      if (s > score) {
        best = el;
        score = s;
      }
    }
    return best;
  }
  function place() {
    if (!target || !target.isConnected) return hide();
    const r = target.getBoundingClientRect();
    const top = Math.max(4, Math.min(innerHeight - 40, r.top + 8));
    const left = Math.max(4, Math.min(innerWidth - 140, r.right - 140));
    button.style.top = top + 'px';
    button.style.left = left + 'px';
    panel.style.top = Math.min(innerHeight - 330, top + 34) + 'px';
    panel.style.left = Math.max(4, Math.min(innerWidth - 290, r.right - 290)) + 'px';
  }
  function hide() {
    button.hidden = true;
    panel.hidden = true;
  }
  async function refresh() {
    target = largest();
    if (!target) return hide();
    const reply = await send<{ items: Item[]; text: Record<string, string> }>({ op: 'mediaList' });
    items = Array.isArray(reply.value?.items) ? reply.value.items : [];
    if (reply.value?.text) t = { ...t, ...reply.value.text };
    button.textContent = t.downloadVideo!;
    // No valid media from the network: no download option.
    if (!items.length) return hide();
    if (!hostEl.isConnected) document.documentElement.append(hostEl);
    button.hidden = false;
    place();
  }
  function row(text: string, action?: () => void) {
    const el = document.createElement(action ? 'button' : 'div');
    el.textContent = text;
    if (action) el.addEventListener('click', (e) => e.isTrusted && action());
    else el.className = 'm';
    panel.append(el);
    return el;
  }
  function heading(text: string) {
    panel.replaceChildren();
    const close = row('✕', () => (panel.hidden = true));
    close.className = 'x';
    row(text);
  }
  async function choose(item: Item) {
    heading(t.reading + ' ' + item.label + '…');
    if (item.kind === 'direct') {
      const r = await send<string>({ op: 'mediaDirect', key: item.key });
      return heading(r.value ?? r.error ?? t.failed!);
    }
    const length = target && Number.isFinite(target.duration) ? target.duration : undefined;
    const r = await send<Option[]>({ op: 'mediaInspect', key: item.key, duration: length });
    if (!r.value) return heading(r.error ?? t.failed!);
    heading(r.value.length ? t.choose! : t.noStreams!);
    for (const o of r.value)
      row(o.label, async () => {
        heading(t.sending + ' ' + o.label + '…');
        const res = await send<string>({
          op: 'mediaAdd',
          key: item.key,
          index: o.index,
          title: mediaTitle(),
        });
        heading(res.value ?? res.error ?? t.failed!);
      });
  }
  button.addEventListener('click', (e) => {
    if (!e.isTrusted) return;
    if (!panel.hidden) return void (panel.hidden = true);
    panel.hidden = false;
    if (items.length === 1) return void choose(items[0]!).catch(stop);
    heading(t.detected!);
    for (const item of items) row(item.label, () => void choose(item).catch(stop));
  });
  // Throttle, not debounce: a page that mutates constantly must still be
  // checked, and at most once per 800 ms.
  let pending = 0;
  const later = () => {
    if (pending || stopped) return;
    pending = window.setTimeout(() => {
      pending = 0;
      refresh().catch(stop);
    }, 800);
  };
  // Media requests usually start after playback begins.
  const observer = new MutationObserver(later);
  const onMove = () => requestAnimationFrame(place);
  function stop() {
    if (stopped) return;
    stopped = true;
    clearTimeout(pending);
    observer.disconnect();
    document.removeEventListener('play', later, true);
    document.removeEventListener('loadedmetadata', later, true);
    removeEventListener('scroll', onMove);
    removeEventListener('resize', onMove);
    hostEl.remove();
  }
  document.addEventListener('play', later, true);
  document.addEventListener('loadedmetadata', later, true);
  observer.observe(document.documentElement, { childList: true, subtree: true });
  addEventListener('scroll', onMove, { passive: true });
  addEventListener('resize', onMove);
  later();
})();
