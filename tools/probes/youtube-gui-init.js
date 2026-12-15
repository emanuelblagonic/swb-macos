// Init script of `tools/probes/youtube-gui.json` (M20 step 7): records the
// requestAnimationFrame intervals, the long tasks and the time from an input
// event to the next animation frame callback of the top frame. The record
// expression `window.__ytGuiTake()` returns what happened since the last call
// and clears it.
(() => {
  if (window !== window.top) return;
  const g = { iv: [], lt: [], pending: [], lat: { wheel: [], click: [] }, last: 0 };
  const frame = (now) => {
    if (g.last) g.iv.push(now - g.last);
    g.last = now;
    for (const p of g.pending) g.lat[p.kind].push(now - p.t);
    g.pending = [];
    requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);
  try {
    new PerformanceObserver((list) => {
      for (const e of list.getEntries()) g.lt.push(Math.round(e.duration));
    }).observe({ entryTypes: ['longtask'] });
  } catch (e) {}
  const mark = (kind) => (e) => g.pending.push({ kind, t: e.timeStamp });
  addEventListener('wheel', mark('wheel'), { capture: true, passive: true });
  addEventListener('click', mark('click'), { capture: true, passive: true });
  const stats = (a) => {
    const s = a.slice().sort((x, y) => x - y);
    const q = (p) => (s.length ? Math.round(s[Math.min(s.length - 1, Math.floor(p * s.length))] * 10) / 10 : null);
    return { n: s.length, median: q(0.5), p90: q(0.9), p99: q(0.99), max: q(1) };
  };
  window.__ytGuiTake = () => {
    const iv = g.iv;
    const out = {
      frames: stats(iv),
      over50: iv.filter((v) => v > 50).length,
      over100: iv.filter((v) => v > 100).length,
      longtasks: g.lt.slice(),
      wheelToRaf: stats(g.lat.wheel),
      clickToRaf: stats(g.lat.click),
      scrollY: Math.round(window.scrollY),
      consent: !!document.querySelector('ytd-consent-bump-v2-lightbox'),
      comments: document.querySelectorAll('ytd-comment-thread-renderer').length,
      expanded: !!document.querySelector('ytd-watch-metadata #description-inline-expander[is-expanded]'),
      heap: performance.memory ? Math.round(performance.memory.usedJSHeapSize / 1048576) : null,
    };
    g.iv = []; g.lt = []; g.lat = { wheel: [], click: [] };
    return out;
  };
})();
