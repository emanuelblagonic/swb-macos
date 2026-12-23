// Init script of the voxel game's probe cases (M23 step 1a; docs/testing.md,
// "Probe the voxel game"). The same file runs in Chromium and in swb, as the
// first script of each case's page (`html_replace` puts a <script src> after
// <body>, before the game's inline script). It makes the game's state and
// canvases depend only on the input and on the number of frames that a test
// asks for:
//
// - requestAnimationFrame callbacks run only inside window.__go(), at times
//   that are 1/60 s apart (the clock adds the step to a double, the same in
//   both browsers; __step(ms) changes it; the real frame loop never runs), each
//   frame a task of its own (a native setTimeout 0 between frames: swb stops a
//   task after 5 s);
// - performance.now() is virtual: the time of the last frame (1000 ms at the
//   start), the same for every call within a frame. The game reads it once, at
//   the start of its script (`previous`), and takes `now` from the callback
//   argument afterwards, so the step of its clock is 1/60 s: its
//   adaptive resolution (`adapt`: slow frames at more than 42 ms) never
//   changes `quality`, whatever the speed of the machine (unless __step);
// - the page's setTimeout runs at virtual times, as in rts-init.js (the page
//   has none; the code is kept for the contract case);
// - Math.random is a seeded generator (the page has its own seeded `rand`),
//   localStorage is empty, fetch rejects at once, no audio, no indexedDB;
// - Element.prototype.requestPointerLock is a stub that resolves and locks
//   nothing (document.pointerLockElement stays null, no pointerlockchange
//   event). document.exitPointerLock is a stub too, and a missing
//   document.pointerLockElement reads null. A page that sets
//   `window.__realLock = true` before this script keeps the browser's own
//   pointer lock and drops the mouse motions with a negative movementX or
//   movementY (tools/probes/voxel-lock.json);
// - canvas.getContext('webgl2', attrs) passes the page's attributes with
//   preserveDrawingBuffer: true (the one difference from the page: the page
//   does not preserve the drawing buffer), so that a query can read the last
//   frame. Every method of WebGL2RenderingContext.prototype is wrapped to
//   count the calls (a wrapper that does nothing else; it needs no extension).
//
// Helpers: __go(n) n frames; __frame(); __state() the game's state as one
// object; __view(x, y, z, yaw, pitch, gameTime, play) puts the camera at a
// place and time; __at(u, v, dy, fluid) a place by the game's view
// coordinates; __hash(id), __grid(id, step), __blocks(id, step) read the WebGL
// canvas 'world' (gl.readPixels of the default framebuffer, top row first) or
// the HUD canvas 'fx'; __calls(reset) the WebGL calls since the last reset;
// __shaders() the shader sources; __perframe(n) n frames with one summary
// each; __snap(label, level) and the list __snaps.
(() => {
  'use strict';
  const FRAME_MS = 1000 / 60;
  const T0 = 1000;
  let step = FRAME_MS; // the time between two frames, ms (__step changes it)
  let clock = T0; // the virtual time of the last frame, ms
  let frames = 0;
  let nextId = 1;
  let queue = [];
  const errors = [];
  const realNow = Date.now.bind(Date);
  const frameMs = [];
  window.__frameMs = frameMs;

  // Seeded Math.random: mulberry32.
  let seed = 0x2545f491;
  Math.random = function random() {
    seed = (seed + 0x6d2b79f5) >>> 0;
    let t = seed;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  try { localStorage.clear(); } catch (e) { /* no storage */ }
  for (const name of ['indexedDB', 'AudioContext', 'webkitAudioContext', 'OfflineAudioContext']) {
    try { Object.defineProperty(window, name, { value: undefined, configurable: true, writable: true }); } catch (e) { /* ignore */ }
  }
  window.fetch = () => Promise.reject(new TypeError('Failed to fetch'));

  // Pointer lock: the same stub in both browsers, unless the page that loads
  // this script has set `window.__realLock = true` before it (a script
  // `<script>window.__realLock = true</script>` ahead of the init script, as
  // in tools/probes/voxel-lock.json): then each browser keeps its own pointer
  // lock.
  if (!window.__realLock) {
    Element.prototype.requestPointerLock = function requestPointerLock() { return Promise.resolve(); };
    document.exitPointerLock = function exitPointerLock() {};
    if (!('pointerLockElement' in document)) {
      Object.defineProperty(Document.prototype, 'pointerLockElement', { get() { return null; }, configurable: true });
    }
  } else {
    // Headless Chromium measures the motion of a locked pointer from (0, 0):
    // it sends a motion of minus the pointer's position when a lock starts and
    // a motion back to (0, 0) after each `mouse.move(dx, dy)` (ADR 0062;
    // docs/testing.md, the step `lockmove`). The page would turn the camera
    // with them. A capture listener drops every `mousemove` with a negative
    // `movementX` or `movementY`, in both browsers, so that only the steps'
    // positive motions reach the page.
    document.addEventListener('mousemove', e => {
      if (e.movementX < 0 || e.movementY < 0) e.stopImmediatePropagation();
    }, true);
  }

  performance.now = () => clock;
  window.requestAnimationFrame = cb => { queue.push([nextId, cb]); return nextId++; };
  window.cancelAnimationFrame = id => { queue = queue.filter(e => e[0] !== id); };

  // Virtual timers.
  const nativeSetTimeout = window.setTimeout.bind(window);
  let timers = [];
  let nextTimer = 1;
  const frameTime = () => clock;
  window.setTimeout = (cb, delay, ...args) => {
    const id = nextTimer++;
    const d = Number(delay);
    timers.push({ id, at: frameTime() + (d > 0 ? d : 0), cb, args });
    return id;
  };
  window.clearTimeout = id => { timers = timers.filter(t => t.id !== id); };
  const runTimers = now => {
    for (;;) {
      let best = -1;
      for (let i = 0; i < timers.length; i++) {
        if (timers[i].at <= now + 1e-6 && (best < 0 || timers[i].at < timers[best].at)) best = i;
      }
      if (best < 0) return;
      const t = timers.splice(best, 1)[0];
      try { if (typeof t.cb === 'function') t.cb(...t.args); } catch (e) { errors.push(String(e)); }
    }
  };

  const drain = async () => { for (let i = 0; i < 12; i++) await 0; };
  const nextTask = () => new Promise(resolve => nativeSetTimeout(resolve, 0));

  // One frame: the virtual time moves on, the due timers run, then the
  // callbacks that were queued before the frame, then the microtasks.
  const frame = async () => {
    const started = realNow();
    frames++;
    clock += step;
    const now = clock;
    runTimers(now);
    const run = queue;
    queue = [];
    for (const [, cb] of run) {
      try { cb(now); } catch (e) { errors.push(String(e)); }
    }
    await drain();
    if (frameMs.length < 100000) frameMs.push(realNow() - started);
    await nextTask();
  };

  window.__go = async n => {
    for (let i = 0; i < n; i++) await frame();
    return frames;
  };
  window.__frame = () => frames;
  // The time between frames in ms (default 1000 / 60). A longer one makes the
  // game's adaptive resolution lower `quality` (frames over 42 ms).
  window.__step = ms => { step = ms === undefined ? FRAME_MS : ms; return step; };

  // ---- WebGL: the context's attributes and the call counters. ----
  const MODES = ['POINTS', 'LINES', 'LINE_LOOP', 'LINE_STRIP', 'TRIANGLES', 'TRIANGLE_STRIP', 'TRIANGLE_FAN'];
  const contexts = new WeakMap(); // canvas -> context made through the wrapper
  const shaders = []; // [type, source] in the order of shaderSource calls
  let stats = null;
  let trace = false;
  const seq = [];
  const fresh = () => ({ frame: frames, methods: {}, draws: {}, bytes: {}, total: 0 });
  stats = fresh();
  const names = new WeakMap(); // uniform location -> name
  const programIds = new WeakMap();
  let programCount = 0;
  let currentProgram = 0;
  let currentMode = -1;
  const sizeOf = v => {
    if (v === null || v === undefined) return 0;
    if (typeof v === 'number') return v;
    if (typeof v.byteLength === 'number') return v.byteLength;
    return 0;
  };
  const sourceSize = v => (v && typeof v.width === 'number' && typeof v.height === 'number' ? v.width * v.height * 4 : 0);
  const addBytes = (name, n) => {
    if (n > 0) stats.bytes[name] = (stats.bytes[name] || 0) + n;
  };
  const levelsBytes = (levels, w, h, d) => {
    let sum = 0;
    for (let i = 0; i < levels; i++) {
      sum += Math.max(1, w >> i) * Math.max(1, h >> i) * Math.max(1, d >> i) * 4;
    }
    return sum;
  };
  // What each method uploads (texels at 4 bytes: the page uses RGBA8 and a depth texture).
  const uploads = {
    bufferData: a => sizeOf(a[1]),
    bufferSubData: a => sizeOf(a[2]),
    texImage2D: a => (a.length >= 9 ? a[3] * a[4] * 4 : sourceSize(a[5])),
    texImage3D: a => a[3] * a[4] * a[5] * 4,
    texSubImage2D: a => (a.length >= 9 ? a[4] * a[5] * 4 : sourceSize(a[6])),
    texSubImage3D: a => (a.length >= 11 ? a[5] * a[6] * a[7] * 4 : 0),
    texStorage2D: a => levelsBytes(a[1], a[3], a[4], 1),
    texStorage3D: a => levelsBytes(a[1], a[3], a[4], a[5]),
  };
  const DRAWS = new Set(['drawElements', 'drawArrays', 'drawElementsInstanced', 'drawArraysInstanced', 'drawRangeElements']);
  const draw = (name, a) => {
    let mode;
    let count;
    if (name === 'drawElements' || name === 'drawElementsInstanced') { mode = a[0]; count = a[1]; }
    else if (name === 'drawArrays' || name === 'drawArraysInstanced') { mode = a[0]; count = a[2]; }
    else { mode = a[0]; count = a[3]; } // drawRangeElements
    const key = `p${currentProgram}/m${currentMode}/${MODES[mode] || mode}:${count}`;
    stats.draws[key] = (stats.draws[key] || 0) + 1;
    if (seq.length < 600) seq.push(key);
  };
  const brief = v => {
    if (v === null || v === undefined || typeof v === 'number' || typeof v === 'boolean') return v;
    if (typeof v === 'string') return v.length > 24 ? `str(${v.length})` : v;
    if (typeof v.length === 'number' && typeof v !== 'function') return `${v.constructor.name}(${v.length})`;
    return v.constructor ? v.constructor.name : typeof v;
  };
  const record = (name, a, result) => {
    stats.methods[name] = (stats.methods[name] || 0) + 1;
    stats.total++;
    if (DRAWS.has(name)) draw(name, a);
    const up = uploads[name];
    if (up) { try { addBytes(name, up(a)); } catch (e) { /* ignore */ } }
    if (name === 'shaderSource') shaders.push([a[0].__type, a[1]]);
    if (name === 'createShader') result.__type = a[0];
    if (name === 'useProgram') {
      if (a[0] && !programIds.has(a[0])) programIds.set(a[0], ++programCount);
      currentProgram = a[0] ? programIds.get(a[0]) : 0;
    }
    if (name === 'getUniformLocation' && result) names.set(result, a[1]);
    if (name === 'uniform1i' && names.get(a[0]) === 'mode') currentMode = a[1];
    if (trace && seq.length < 600 && !DRAWS.has(name)) seq.push(`${name}(${a.map(brief).join(',')})`);
  };
  const wrapProto = proto => {
    for (const name of Object.getOwnPropertyNames(proto)) {
      if (name === 'constructor') continue;
      const d = Object.getOwnPropertyDescriptor(proto, name);
      if (!d || typeof d.value !== 'function') continue;
      const original = d.value;
      Object.defineProperty(proto, name, {
        ...d,
        value: {
          [name](...a) {
            const result = original.apply(this, a);
            try { record(name, a, result); } catch (e) { /* counting must not break the page */ }
            return result;
          },
        }[name],
      });
    }
  };
  const gl2 = typeof WebGL2RenderingContext === 'function' ? WebGL2RenderingContext : null;
  const readPixels = gl2 ? gl2.prototype.readPixels : null; // the originals, before the wrapper
  const bindFramebuffer = gl2 ? gl2.prototype.bindFramebuffer : null;
  if (gl2) wrapProto(gl2.prototype);
  const nativeGetContext = HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.getContext = function getContext(type, attrs) {
    if (type === 'webgl2') {
      const c = nativeGetContext.call(this, type, { ...(attrs || {}), preserveDrawingBuffer: true });
      if (c) contexts.set(this, c);
      return c;
    }
    return nativeGetContext.call(this, type, attrs);
  };

  // The calls since the last reset: the frames, the total, the count per
  // method, the draws as `pPROGRAM/mMODE/GLMODE:COUNT` (the program's number
  // by first use, the page's `mode` uniform at the draw, the primitive and the
  // number of vertices or indices) with their counts, and the bytes uploaded
  // per method.
  window.__calls = (reset = false) => {
    const out = {
      frames: frames - stats.frame, total: stats.total, methods: sortKeys(stats.methods),
      draws: sortKeys(stats.draws), bytes: sortKeys(stats.bytes),
      drawCount: Object.values(stats.draws).reduce((a, b) => a + b, 0),
      bytesTotal: Object.values(stats.bytes).reduce((a, b) => a + b, 0),
    };
    if (trace) out.seq = seq.slice();
    if (reset) { stats = fresh(); seq.length = 0; }
    return out;
  };
  window.__trace = on => { trace = !!on; seq.length = 0; };
  window.__shaders = () => shaders.map(([t, s]) => [t === 35633 ? 'vertex' : t === 35632 ? 'fragment' : t, s]);
  const sortKeys = o => Object.fromEntries(Object.keys(o).sort().map(k => [k, o[k]]));
  // n frames, one summary each: [frame, calls, draws, bytes, bufferData calls].
  // `__peak` is the full __calls() of the frame that uploaded the most bytes
  // (the first of equal ones), `__peakAt` its frame.
  window.__perframe = async n => {
    const out = [];
    window.__peak = null;
    window.__peakAt = 0;
    for (let i = 0; i < n; i++) {
      window.__calls(true);
      await frame();
      const c = window.__calls(false);
      out.push([frames, c.total, c.drawCount, c.bytesTotal, c.methods.bufferData || 0]);
      if (!window.__peak || c.bytesTotal > window.__peak.bytesTotal) { window.__peak = c; window.__peakAt = frames; }
    }
    window.__calls(true);
    return out;
  };

  // ---- The game's state. ----
  const r3 = v => Math.round(v * 1000) / 1000;
  const r4 = v => Math.round(v * 10000) / 10000;
  const text = el => (el ? el.textContent.replace(/\s+/g, ' ').trim() : null);
  const $ = s => document.querySelector(s);
  const fnv = s => {
    let h = 0x811c9dc5;
    for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619);
    return (h >>> 0).toString(16);
  };
  // The page's `let` and `const` are in the global lexical scope: a script of
  // this file reads them by name when the page has defined them.
  const pageState = () => {
    const p = player;
    const alive = critters.filter(m => m.life > 0).length;
    return {
      player: [r4(p.x), r4(p.y), r4(p.z), r4(p.yaw), r4(p.pitch), r4(p.vx), r4(p.vy), r4(p.vz), p.ground ? 1 : 0, p.health],
      gameTime: r3(gameTime), tick: r3(tick), daylight: r4(daylight), playing, started, menu, quality,
      slow: [slowFrames, fastFrames], bob: r4(bob), stride: r4(stride), submerged: !!submerged,
      selected, bar: bar.slice(), counts: counts.slice(0, 20), lastBlock,
      chunks: [chunks.length, chunks.filter(c => c.land.count > 0).length, dirty.size],
      chunkVerts: [chunks.reduce((a, c) => a + c.land.count, 0), chunks.reduce((a, c) => a + c.water.count, 0),
        chunks.reduce((a, c) => a + c.plants.count, 0)],
      meshes: [rangeMesh.count, cloudMesh.count, skyMesh.count, moving.count, shadows.count, outline.count],
      critters: [critters.length, alive], parts: parts.length, edits: edits.size, kills,
      aim: aim ? (aim.mob ? ['mob', r3(aim.dist)] : [aim.x, aim.y, aim.z, aim.block, aim.normal.join(), r3(aim.dist)]) : null,
      mining: mining ? [mining.x, mining.y, mining.z] : null, progress: r3(progress),
      eye: eye ? eye.map(r4) : null,
    };
  };
  window.__state = () => {
    const w = $('#world');
    const f = $('#fx');
    const out = { f: frames, queued: queue.length, timers: timers.length, errors: errors.length ? errors.slice(0, 3) : 0 };
    out.canvas = [w ? w.width : 0, w ? w.height : 0, f ? f.width : 0, f ? f.height : 0];
    out.lock = document.pointerLockElement ? document.pointerLockElement.id : null;
    out.hud = {
      hint: [text($('#hint')), $('#hint').className, $('#hint').style.opacity],
      toast: [!!$('#toast').hidden, text($('#toast'))],
      clock: text($('#clock')), hearts: $('#hearts').getAttribute('aria-label'),
      bar: [...$('#bar').children].map(b => [b.getAttribute('aria-label'), text(b.querySelector('small')), text(b.querySelector('span')),
        b.classList.contains('selected') ? 1 : 0]),
      meter: [!!$('#meter').hidden, $('#meter i').style.width], reticle: $('#reticle').style.color,
      body: document.body.className, focus: document.activeElement ? document.activeElement.id || document.activeElement.tagName : null,
    };
    out.veil = [!!$('#veil').hidden, $('#panel').className, text($('#panel h1')), text($('#panel')).slice(0, 300)];
    try {
      out.game = pageState();
    } catch (e) {
      out.game = null;
      out.noGame = String(e).slice(0, 80);
    }
    return out;
  };

  // ---- Views. ----
  // A place by the game's view coordinates (u across, v ahead of the spawn;
  // the game's `fromView`): [x, y, z] with y the top of the land (or of the
  // water, `fluid`) plus dy.
  window.__at = (u, v, dy = 0, fluid = false) => {
    const x = C * u + S * v;
    const z = S * u - C * v;
    return [x, landTop(Math.floor(x), Math.floor(z), fluid) + dy, z];
  };
  // The camera at a place and time. The player stands still (zero speed, on the
  // ground, no bob, no stride); `play` false (the default) also stops the
  // game's clock (the game redraws every 70 ms while not playing, so the next
  // frame draws at once and the clock `tick` restarts at 0), `play` true calls
  // the game's `begin()` (the world runs: the next frames move the clock by 1/60
  // s each and the player is invulnerable).
  window.__view = (x, y, z, yaw, pitch, time, play = false) => {
    const p = player;
    p.x = x; p.y = y; p.z = z; p.yaw = yaw; p.pitch = pitch;
    p.vx = p.vy = p.vz = 0; p.ground = true;
    bob = 0; stride = 0; swap = 0; attack = 0; hitTime = 0; parts.length = 0;
    gameTime = time; invulnerable = 1e9; mining = null; progress = 0;
    mineHeld = useHeld = queued = false;
    if (play) {
      begin();
    } else {
      playing = false; menu = ''; lastDraw = -1e9; tick = 0;
    }
    camera();
    return true;
  };

  // ---- Canvas readers. ----
  // [canvas, Uint32Array of its pixels (little-endian RGBA words), width,
  // height], the top row first. The WebGL canvas through readPixels.
  const pixels = id => {
    const cv = document.getElementById(id);
    const w = cv.width;
    const h = cv.height;
    if (id === 'fx') {
      const d = cv.getContext('2d').getImageData(0, 0, w, h).data;
      return [cv, new Uint32Array(d.buffer, d.byteOffset, w * h), w, h];
    }
    const gl = contexts.get(cv);
    if (!gl) return [cv, new Uint32Array(w * h), w, h];
    const raw = new Uint8Array(w * h * 4);
    bindFramebuffer.call(gl, gl.FRAMEBUFFER, null);
    readPixels.call(gl, 0, 0, w, h, gl.RGBA, gl.UNSIGNED_BYTE, raw);
    const flipped = new Uint32Array(w * h);
    const words = new Uint32Array(raw.buffer);
    for (let y = 0; y < h; y++) flipped.set(words.subarray(y * w, (y + 1) * w), (h - 1 - y) * w);
    return [cv, flipped, w, h];
  };
  // FNV-1a over the 32-bit words of the pixels (RGBA bytes, little endian).
  window.__hash = (id = 'world') => {
    const [, d] = pixels(id);
    let h = 0x811c9dc5;
    for (let i = 0; i < d.length; i++) h = Math.imul(h ^ d[i], 16777619);
    return (h >>> 0).toString(16);
  };
  const hex = v => (v < 16 ? '0' : '') + v.toString(16);
  // The RGB of the points at the middle of each square of `step` pixels (32),
  // 6 hex digits each, row by row.
  window.__grid = (id = 'world', gs = 32) => {
    const [, d, w, h] = pixels(id);
    let s = '';
    for (let y = gs >> 1; y < h; y += gs) {
      for (let x = gs >> 1; x < w; x += gs) {
        const v = d[y * w + x];
        s += hex(v & 255) + hex((v >> 8) & 255) + hex((v >> 16) & 255);
      }
    }
    return s;
  };
  // The mean RGB of each square of `step` pixels (64; the last ones partial).
  window.__blocks = (id = 'world', gs = 64) => {
    const [, d, w, h] = pixels(id);
    let s = '';
    for (let by = 0; by < h; by += gs) {
      for (let bx = 0; bx < w; bx += gs) {
        let r = 0, g = 0, b = 0, n = 0;
        for (let y = by; y < Math.min(h, by + gs); y++) {
          for (let x = bx; x < Math.min(w, bx + gs); x++) {
            const v = d[y * w + x];
            r += v & 255; g += (v >> 8) & 255; b += (v >> 16) & 255; n++;
          }
        }
        s += hex(Math.round(r / n)) + hex(Math.round(g / n)) + hex(Math.round(b / n));
      }
    }
    return s;
  };

  // One entry of `window.__snaps` per `__snap(label, level)` (a step
  // `{"eval": "__snap('a', 1)"}`; a case ends with the query `__snaps`):
  // level 0 the state, 1 also the hashes of both canvases and the WebGL
  // calls since the last snapshot (then reset), 2 also the grids and the
  // block means of both canvases.
  window.__snaps = [];
  window.__snap = (label, level = 0) => {
    const entry = { label, state: window.__state() };
    if (level >= 1) {
      entry.hash = [window.__hash('world'), window.__hash('fx')];
      entry.calls = window.__calls(true);
    }
    if (level >= 2) {
      entry.grid = [window.__grid('world'), window.__grid('fx')];
      entry.blocks = [window.__blocks('world'), window.__blocks('fx')];
    }
    return window.__snaps.push(entry);
  };
})();
