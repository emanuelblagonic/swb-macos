// Init script of the voxel game's timing cases (M23 step 1b; docs/testing.md,
// "Renderers and times of the voxel game"). It only measures: no time control, the
// page runs in real time. The same file runs in Chromium and in swb, as the first
// script after <body> (`html_replace`), before the game's inline script; a second
// call, `__m.scriptEnd()`, after the game's script marks the end of its top level
// (the world generated, not yet meshed: the meshing is the first frame).
//
// - requestAnimationFrame is wrapped: each callback's start, duration and timestamp
//   are recorded (the page's own frame callback; the wrapper adds two
//   performance.now() calls);
// - the long tasks (PerformanceObserver 'longtask') are recorded where the browser has
//   them;
// - `quality` (the page's adaptive resolution) and the WebGL canvas's width are read
//   after each callback;
// - no audio: AudioContext and webkitAudioContext are undefined;
// - `__m.start()`: the start (times in ms from the navigation start);
// - `__m.run(seconds, mode)`: after a click that started the game, `seconds` of play
//   with `mode` 'idle' (no input) or 'walk' (W held, a mouse turn of 4 px a frame that
//   changes direction every 3 s, a jump every 1.5 s: events sent to `document`); the
//   player's health is set to 20 after each frame (the mobs would end an idle game);
//   resolves to the statistics of the callbacks in the window.
(() => {
  'use strict';
  for (const name of ['AudioContext', 'webkitAudioContext', 'OfflineAudioContext']) {
    try { Object.defineProperty(window, name, { value: undefined, configurable: true, writable: true }); } catch (e) { /* ignore */ }
  }
  const initAt = performance.now();
  const frames = []; // [rafTimestamp, callbackStart, callbackDuration, quality, canvasWidth]
  const longTasks = []; // [start, duration]
  const marks = {};
  // The time of the page's own functions (top-level function declarations of its script,
  // wrapped in `scriptEnd`): the durations of each call since the last `parts.reset`.
  const parts = {};
  const PART_NAMES = ['update', 'camera', 'scene', 'rebuild', 'drawHand', 'hitBar', 'sunClock', 'adapt'];
  let driver = null;
  try {
    new PerformanceObserver(list => {
      for (const e of list.getEntries()) longTasks.push([e.startTime, e.duration]);
    }).observe({ entryTypes: ['longtask'] });
  } catch (e) { /* no long task entries */ }
  const rawRaf = window.requestAnimationFrame.bind(window);
  window.requestAnimationFrame = callback => rawRaf(timestamp => {
    const begin = performance.now();
    try { callback(timestamp); } finally {
      const end = performance.now();
      let adaptive = null;
      let width = null;
      try { adaptive = eval('quality'); width = document.getElementById('world').width; } catch (e) { /* not yet defined */ }
      frames.push([timestamp, begin, end - begin, adaptive, width]);
      if (driver) driver(frames.length);
    }
  });

  const round = v => Math.round(v * 100) / 100;
  const quantile = (sorted, p) => sorted.length ? round(sorted[Math.min(sorted.length - 1, Math.floor(p * sorted.length))]) : null;
  const stats = values => {
    const s = values.slice().sort((a, b) => a - b);
    return {
      n: s.length,
      mean: s.length ? round(s.reduce((a, b) => a + b, 0) / s.length) : null,
      median: quantile(s, 0.5), p95: quantile(s, 0.95), p99: quantile(s, 0.99), max: quantile(s, 1),
    };
  };
  const summary = (from, to) => {
    const slice = frames.slice(from, to);
    const intervals = [];
    for (let i = 1; i < slice.length; i++) intervals.push(slice[i][0] - slice[i - 1][0]);
    const calls = slice.map(f => f[2]);
    const first = slice.length ? slice[0][1] : 0;
    const last = slice.length ? slice[slice.length - 1][1] : 0;
    return {
      frames: slice.length,
      seconds: round((last - first) / 1000),
      interval: stats(intervals),
      over20: intervals.filter(v => v > 20).length,
      over34: intervals.filter(v => v > 34).length,
      over50: intervals.filter(v => v > 50).length,
      over100: intervals.filter(v => v > 100).length,
      callback: stats(calls),
      longTasks: longTasks.filter(t => t[0] >= first).map(t => Math.round(t[1])),
      qualityAtEnd: slice.length ? slice[slice.length - 1][3] : null,
      qualityMin: slice.length ? Math.min(...slice.map(f => f[3] ?? 1)) : null,
      canvasWidthAtEnd: slice.length ? slice[slice.length - 1][4] : null,
      canvasWidthMin: slice.length ? Math.min(...slice.map(f => f[4] ?? 1e9)) : null,
    };
  };

  window.__m = {
    scriptEnd() {
      marks.scriptEnd = performance.now();
      for (const name of PART_NAMES) {
        const original = window[name];
        if (typeof original !== 'function') continue;
        parts[name] = [];
        window[name] = function wrapped(...args) {
          const begin = performance.now();
          try { return original.apply(this, args); } finally { parts[name].push(performance.now() - begin); }
        };
      }
    },
    frames,
    start() {
      const nav = performance.getEntriesByType('navigation')[0];
      const paints = {};
      for (const e of performance.getEntriesByType('paint')) paints[e.name] = round(e.startTime);
      const first = frames[0];
      // The first callback runs with a timestamp from before the long script and the
      // page skips it (not 70 ms past its start); the first draw has the world build.
      const built = frames.find(f => f[2] > 5);
      return {
        initAt: round(initAt),
        scriptEnd: round(marks.scriptEnd),
        scriptMs: round(marks.scriptEnd - initAt),
        domContentLoaded: nav ? round(nav.domContentLoadedEventStart) : null,
        loadEvent: nav ? round(nav.loadEventStart) : null,
        firstCallbackStart: first ? round(first[1]) : null,
        worldCallbackStart: built ? round(built[1]) : null,
        worldCallbackMs: built ? round(built[2]) : null,
        firstFrameEnd: built ? round(built[1] + built[2]) : null,
        callbacksFirst10: frames.slice(0, 10).map(f => round(f[2])),
        firstParts: Object.fromEntries(Object.entries(parts).map(([name, list]) => [name, list.slice(0, 3).map(round)])),
        paints,
        framesSoFar: frames.length,
        longTasks: longTasks.map(t => [Math.round(t[0]), Math.round(t[1])]),
        quality: built ? built[3] : null,
      };
    },
    run(seconds, mode) {
      return new Promise(resolve => {
        for (const name of Object.keys(parts)) parts[name].length = 0;
        const from = frames.length;
        const begun = performance.now();
        const key = (type, code) => document.dispatchEvent(new KeyboardEvent(type, { code, key: code, bubbles: true }));
        // The player does not die (a slime kills an idle player in 22 s): the health is
        // set to 20 after each frame, in both modes.
        if (mode === 'walk') key('keydown', 'KeyW');
        driver = count => {
          eval('player.health = 20');
          if (mode !== 'walk') return;
          const n = count - from;
          const direction = Math.floor((performance.now() - begun) / 3000) % 2 ? -4 : 4;
          document.dispatchEvent(new MouseEvent('mousemove', { movementX: direction, movementY: 0, bubbles: true }));
          if (n % 90 === 0) { key('keydown', 'Space'); key('keyup', 'Space'); }
        };
        const finish = () => {
          if (performance.now() - begun < seconds * 1000) { rawRaf(finish); return; }
          if (mode === 'walk') key('keyup', 'KeyW');
          driver = null;
          const game = (() => { try { return eval('({playing, menu, x: player.x, z: player.z, y: player.y, gameTime})'); } catch (e) { return null; } })();
          const total = frames.length - from;
          const calls = {};
          for (const [name, list] of Object.entries(parts)) {
            const sum = list.reduce((a, b) => a + b, 0);
            calls[name] = { calls: list.length, perFrameMs: round(sum / Math.max(1, total)), perCall: stats(list) };
          }
          resolve({ mode, ...summary(from, frames.length), calls, game });
        };
        rawRaf(finish);
      });
    },
  };
})();
