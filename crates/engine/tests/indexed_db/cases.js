// The cases of `indexed_db.rs`: each is an async function that notes lines with `log`. They run
// in Chromium too (`run.html` of docs/testing.md "IndexedDB"), whose lines are `cases.json`.
// The names of the databases are those of the cases, so the cases do not touch each other.
'use strict';

function show(v) {
  if (typeof v === 'string') return `'${v.replace(/\p{Cs}/gu, (c) => `\\u${c.charCodeAt(0).toString(16)}`)}'`;
  if (typeof v === 'bigint') return `${v}n`;
  if (v === null || typeof v !== 'object') return Object.is(v, -0) ? '-0' : String(v);
  if (v instanceof Date) return `Date(${v.getTime()})`;
  if (v instanceof ArrayBuffer) return `Buffer(${[...new Uint8Array(v)]})`;
  if (ArrayBuffer.isView(v)) return `${v.constructor.name}(${[...new Uint8Array(v.buffer, v.byteOffset, v.byteLength)]})`;
  if (Array.isArray(v)) return `[${v.map(show).join(', ')}]`;
  if (v instanceof Map) return `Map{${[...v].map(show).join(', ')}}`;
  if (v instanceof Set) return `Set{${[...v].map(show).join(', ')}}`;
  if (v instanceof RegExp) return String(v);
  if (v instanceof DOMStringList) return `<${[...v].map(show).join(', ')}>`;
  if (v instanceof File) return `File(${v.name}, ${v.type}, ${v.size}, ${v.lastModified})`;
  if (v instanceof Blob) return `Blob(${v.type}, ${v.size})`;
  if (v instanceof IDBKeyRange) return `Range${v.lowerOpen ? '(' : '['}${show(v.lower)}, ${show(v.upper)}${v.upperOpen ? ')' : ']'}`;
  if (v instanceof IDBCursor) return `${v.constructor.name}(${show(v.key)}, ${show(v.primaryKey)}${'value' in v ? ', ' + show(v.value) : ''})`;
  if (typeof IDBRecord === 'function' && v instanceof IDBRecord) return `Record(${show(v.key)}, ${show(v.primaryKey)}, ${show(v.value)})`;
  if (v instanceof DOMException || v instanceof Error) return `${v.name}: ${v.message}`;
  if (Object.getPrototypeOf(v) === Object.prototype) return `{${Object.keys(v).map((k) => `${k}: ${show(v[k])}`).join(', ')}}`;
  return Object.prototype.toString.call(v);
}

/** What `f` returns or throws. */
function attempt(f) {
  try { return show(f()); } catch (e) { return show(e); }
}

/** The result of a request. */
function done(request) {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = (e) => { e.preventDefault(); reject(request.error); };
  });
}

/** The end of a transaction: 'complete' or 'abort'. */
function end(tx) {
  return new Promise((resolve) => {
    tx.oncomplete = () => resolve('complete');
    tx.onabort = () => resolve('abort');
  });
}

/** Opens a database; `upgrade(db, tx, event)` makes its stores. */
function open(name, version, upgrade) {
  return new Promise((resolve, reject) => {
    const request = version === undefined ? indexedDB.open(name) : indexedDB.open(name, version);
    request.onupgradeneeded = (e) => upgrade && upgrade(request.result, request.transaction, e);
    request.onsuccess = () => resolve(request.result);
    request.onerror = (e) => { e.preventDefault(); reject(request.error); };
  });
}

const later = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const cases = {
  async factory(log) {
    log(show(indexedDB), indexedDB === indexedDB, attempt(() => new IDBFactory()));
    log(attempt(() => indexedDB.open()));
    for (const v of [0, -1, 'x', null, 2 ** 53, NaN, Infinity]) log(show(v), attempt(() => { const r = indexedDB.open('factory-v', v); r.onerror = (e) => e.preventDefault(); r.onsuccess = () => r.result.close(); return r; }));
    log(attempt(() => indexedDB.cmp(1)), attempt(() => indexedDB.cmp(1, {})), attempt(() => indexedDB.cmp({}, 1)));
    const request = indexedDB.open('factory');
    log(show(request), request.readyState, show(request.source), show(request.transaction));
    log(attempt(() => request.result), attempt(() => request.error));
    request.onupgradeneeded = (e) => log('upgrade', show(e), e.oldVersion, e.newVersion, e.dataLoss, show(e.dataLossMessage), e.bubbles, e.cancelable, request.readyState, show(request.transaction), show(request.source), request.transaction.mode, request.transaction.durability);
    const db = await done(request);
    log(request.readyState, show(request.transaction), show(request.error), db.name, db.version, show(db.objectStoreNames), db.objectStoreNames === db.objectStoreNames);
    db.close();
    log(await open('factory', 3).then((db) => { const v = db.version; db.close(); return v; }));
    log(show(await open('factory', 2).catch((e) => e)));
    const list = (await indexedDB.databases()).filter((d) => d.name === 'factory');
    log(show(list));
    const gone = indexedDB.deleteDatabase('factory');
    gone.onsuccess = (e) => log(show(e), e.type, e.oldVersion, show(e.newVersion), show(gone.result), show(gone.source), show(gone.transaction));
    await end(new Proxy(gone, { set(t, k, v) { if (k === 'oncomplete') t.addEventListener('success', () => v()); return true; } }));
    log((await indexedDB.databases()).filter((d) => d.name === 'factory').length);
    log(show(await done(indexedDB.deleteDatabase('never there'))));
  },

  async compare(log) {
    const keys = [-Infinity, -2.5, -0, 0, 1, Infinity, new Date(-1), new Date(0), '', '\u0000', 'a', 'ab', 'b', 'é', '\uFFFF', '\u{1F600}', new Uint8Array([]), new Uint8Array([0]), new Uint8Array([1, 2]).buffer, new Uint8Array([255]), new DataView(new ArrayBuffer(1)), [], [[]], [1], [1, 'a'], ['a'], [[1]]];
    for (const a of keys) log(show(a), keys.map((b) => indexedDB.cmp(a, b)).join(' '));
    const cycle = []; cycle.push(cycle);
    const holes = [1, , 2];
    const detached = new ArrayBuffer(4); structuredClone(detached, { transfer: [detached] });
    const extra = [1]; extra.x = 1;
    for (const bad of [NaN, new Date(NaN), undefined, null, true, {}, [undefined], [{}], /x/, new Map(), 1n, Symbol('s'), () => 1, cycle, holes, new Boolean(true), new Number(1), new String('a'), detached]) log(attempt(() => typeof bad), attempt(() => indexedDB.cmp(bad, 0)));
    log(indexedDB.cmp(extra, [1]));
    const shared = [1]; log(indexedDB.cmp([shared, shared], [[1], [1]]));
    const getter = []; Object.defineProperty(getter, 0, { get() { throw new Error('mine'); }, enumerable: true });
    log(attempt(() => indexedDB.cmp(getter, 1)));
    const deep = (n) => { let k = []; for (let i = 1; i < n; i++) k = [k]; return k; };
    log(attempt(() => indexedDB.cmp(deep(100), deep(101))));
  },

  async ranges(log) {
    const R = IDBKeyRange;
    for (const f of [() => R.only(1), () => R.lowerBound('a'), () => R.lowerBound('a', true), () => R.upperBound([1]), () => R.upperBound(1, true), () => R.bound(1, 2), () => R.bound(1, 2, true, true), () => R.bound(1, 1), () => R.bound(1, 1, true), () => R.bound(1, 1, false, true), () => R.bound(2, 1), () => R.only(), () => R.only(null), () => R.only({}), () => R.bound(1), () => R.bound(1, {}), () => new R(), () => R.lowerBound(NaN)]) log(attempt(f));
    const r = R.bound(1, 'b', true, false);
    log([1, 1.5, new Date(5), 'a', 'b', 'ba', []].map((k) => r.includes(k)).join(), attempt(() => r.includes()), attempt(() => r.includes({})));
    log(r.lower === r.lower, R.only([1]).lower === R.only([1]).lower);
    const a = R.only([1]); log(a.lower === a.lower, a.lower === a.upper);
  },

  async basics(log) {
    const db = await open('basics', 1, (db, tx) => {
      const s = db.createObjectStore('s');
      log(show(s), s.name, show(s.keyPath), s.autoIncrement, show(s.indexNames), s.transaction === tx, tx.db === db, show(tx.objectStoreNames), show(db.objectStoreNames));
      log(tx.objectStore('s') === s);
    });
    const tx = db.transaction('s', 'readwrite');
    log(show(tx), tx.mode, tx.durability, show(tx.error), show(tx.objectStoreNames), tx.db === db);
    const s = tx.objectStore('s');
    log(s === tx.objectStore('s'), s.transaction === tx);
    const r = s.put({ a: 1 }, 'k');
    log(show(r), r.readyState, r.source === s, r.transaction === tx, attempt(() => r.result), attempt(() => r.error));
    r.onsuccess = (e) => log('success', show(e), e.type, e.bubbles, e.cancelable, e.target === r, e.currentTarget === r, e.eventPhase, show(e.composedPath()[0]), show(r.result), show(r.error), r.readyState);
    s.add('other', 'k').onerror = (e) => { log('error', show(e), e.bubbles, e.cancelable, show(e.target.error), attempt(() => e.target.result), show(tx.error)); e.preventDefault(); };
    log(show(await done(s.get('k'))), show(await done(s.get('none'))), show(await done(s.getKey('k'))), show(await done(s.getKey('none'))));
    log(show(await done(s.count())), show(await done(s.delete('k'))), show(await done(s.delete('k'))), show(await done(s.count('k'))), show(await done(s.clear())));
    log(await end(tx), show(tx.error), attempt(() => s.get(1)), attempt(() => tx.objectStore('s')), attempt(() => tx.abort()), attempt(() => tx.commit()));
    db.close();
    log(attempt(() => db.transaction('s')), attempt(() => db.close()));
  },

  async errors(log) {
    const db = await open('errors', 1, (db, tx) => {
      const s = db.createObjectStore('s');
      db.createObjectStore('p', { keyPath: 'id' });
      db.createObjectStore('g', { autoIncrement: true });
      log(attempt(() => db.createObjectStore('s')), attempt(() => db.createObjectStore()), attempt(() => db.deleteObjectStore('x')));
      for (const o of [{ keyPath: '' , autoIncrement: true }, { keyPath: ['a'], autoIncrement: true }, { keyPath: 'a b' }, { keyPath: '1a' }, { keyPath: 'a..b' }, { keyPath: [] }, { keyPath: ['a', '-'] }, { keyPath: 5 }, { keyPath: 'a.' }]) log(show(o), attempt(() => db.createObjectStore('bad', o)));
      s.createIndex('i', 'x');
      log(attempt(() => s.createIndex('i', 'y')), attempt(() => s.createIndex('j')), attempt(() => s.createIndex('j', 'a b')), attempt(() => s.createIndex('j', ['a'], { multiEntry: true })), attempt(() => s.deleteIndex('none')), attempt(() => s.index('none')));
      log(attempt(() => db.transaction('s')));
    });
    log(attempt(() => db.transaction()), attempt(() => db.transaction([])), attempt(() => db.transaction('none')), attempt(() => db.transaction(['s', 'none'])), attempt(() => db.transaction('s', 'x')), attempt(() => db.transaction('s', 'versionchange')), attempt(() => db.transaction('s', 'readonly', { durability: 'x' })), attempt(() => db.transaction('s', 'readonly', { durability: 'strict' }).durability));
    log(attempt(() => db.createObjectStore('x')), attempt(() => db.deleteObjectStore('s')));
    const tx = db.transaction(['s', 'p', 'g', 's'], 'readwrite');
    log(show(tx.objectStoreNames), attempt(() => tx.objectStore('none')), attempt(() => tx.objectStore()));
    const [s, p, g] = ['s', 'p', 'g'].map((n) => tx.objectStore(n));
    log(attempt(() => s.put(1)), attempt(() => s.put(1, {})), attempt(() => s.put()), attempt(() => p.put({ id: 1 }, 1)), attempt(() => p.put({})), attempt(() => p.put({ id: {} })), attempt(() => p.put(1)), attempt(() => g.put(1, null)));
    log(attempt(() => s.put(() => 1, 1)), attempt(() => s.put(Symbol('x'), 1)));
    log(attempt(() => s.get()), attempt(() => s.get({})), attempt(() => s.get(null)), attempt(() => s.delete()), attempt(() => s.delete(null)), attempt(() => s.getKey({})), attempt(() => s.count({})), attempt(() => s.getAll({})), attempt(() => s.getAll(null, -1)), attempt(() => s.openCursor({})), attempt(() => s.openCursor(null, 'x')), attempt(() => s.getAllKeys(null, 'x')), attempt(() => s.getAll(null, 2 ** 32)));
    log(attempt(() => s.createIndex('q', 'q')), attempt(() => s.deleteIndex('i')), attempt(() => { s.name = 'z'; }), attempt(() => { s.index('i').name = 'z'; }));
    log(await end(tx));
    log(attempt(() => s.put(1, 1)), attempt(() => s.index('i')), attempt(() => tx.objectStore('s')), attempt(() => s.createIndex('q', 'q')));
    const ro = db.transaction('s').objectStore('s');
    log(ro.transaction.mode, attempt(() => ro.put(1, 1)), attempt(() => ro.add(1, 1)), attempt(() => ro.delete(1)), attempt(() => ro.clear()));
    await end(ro.transaction);
    db.close();
  },

  async key_paths(log) {
    const db = await open('key_paths', 1, (db) => {
      const make = (n, keyPath, autoIncrement = false) => { const s = db.createObjectStore(n, { keyPath, autoIncrement }); log(n, show(s.keyPath), s.autoIncrement, s.keyPath === s.keyPath); };
      make('empty', ''); make('deep', 'a.b.c'); make('list', ['a', 'b.c']); make('gen', 'x.id', true); make('len', 'v.length'); make('blob', 'f.size'); make('file', ['f.name', 'f.lastModified', 'f.type']); make('undef', undefined); make('nul', null); make('num', { toString: () => 'n' }); make('uni', 'ž.$_1');
      make('date', 'd.x');
    });
    const tx = db.transaction([...db.objectStoreNames], 'readwrite');
    const put = async (n, v) => { try { const k = await done(tx.objectStore(n).put(v)); log(n, show(k), show(await done(tx.objectStore(n).get(k)))); } catch (e) { log(n, show(e)); } };
    await put('empty', 'text'); await put('empty', [1, 2]);
    await put('deep', { a: { b: { c: 5 } } }); await put('deep', { a: { b: 5 } }); await put('deep', { a: null });
    await put('list', { a: 1, b: { c: 'x' } }); await put('list', { a: 1 });
    await put('gen', {}); await put('gen', { x: {} }); await put('gen', { x: { id: 9 } }); await put('gen', {}); await put('gen', { x: 5 }); await put('gen', 5); await put('gen', { x: { id: 'text' } }); await put('gen', { x: { id: undefined } }); await put('gen', [1]);
    await put('len', { v: 'four' }); await put('len', { v: [1, 2] }); await put('len', { v: { length: 7 } });
    await put('blob', { f: new Blob(['abc']) }); await put('file', { f: new File(['abcd'], 'name.txt', { type: 'text/plain', lastModified: 77 }) });
    await put('num', { n: 1 }); await put('uni', { ž: { $_1: 4 } });
    let count = 0;
    await put('deep', { get a() { count++; return { b: { c: count } }; } }); log('getters', count);
    class Own { constructor() { this.own = 1; } get a() { return { b: { c: 1 } }; } }
    await put('deep', new Own());
    log(await end(tx)); db.close();
  },

  async generators(log) {
    const db = await open('generators', 1, (db) => { db.createObjectStore('g', { autoIncrement: true }); db.createObjectStore('p', { keyPath: 'id', autoIncrement: true }); });
    let tx = db.transaction('g', 'readwrite'), s = tx.objectStore('g');
    const put = async (...a) => { try { return show(await done(s.put(...a))); } catch (e) { return show(e); } };
    log(await put('a'), await put('b', 10), await put('c'), await put('d', 'x'), await put('e'), await put('f', 20.7), await put('g'), await put('h', -5), await put('i'), await put('neg', new Date(1000)), await put('j'));
    await done(s.clear()); log(await put('after clear')); await done(s.delete(23)); log(await put('after delete'));
    const p = done(s.put('lost')); tx.abort(); log(show(await p.catch((e) => e)));
    tx = db.transaction('g', 'readwrite'); s = tx.objectStore('g'); log(await put('after abort'));
    log(await put('max', 2 ** 53 - 1), await put('last'), await put('full'), await put('own', 'k'), await put('big', 2 ** 60));
    tx.commit();
    tx = db.transaction('p', 'readwrite'); s = tx.objectStore('p');
    const value = { a: 1 }; log(await put(value), show(value), show(await done(s.getAll())), await put({ id: 5, a: 1 }), await put({}));
    log(attempt(() => s.put(Object.freeze([]))), attempt(() => s.put('text')));
    await end(tx); db.close();
  },

  async values(log) {
    const db = await open('values', 1, (db) => db.createObjectStore('s'));
    const shared = { s: 1 };
    const cycle = { name: 'c' }; cycle.self = cycle;
    const list = [undefined, null, true, -0, NaN, 'ž\uD800x', 123456789012345678901234567890n, new Date(5), /a+/gi, [1, , 3], new Uint8Array([1, 2, 3]).subarray(1), new Float64Array([1.5]).buffer, new DataView(new ArrayBuffer(2)), new Map([[1, { a: 2 }], ['x', new Set([1])]]), new Set(['a']), new Blob(['blob'], { type: 'text/x' }), new File(['f'], 'ž.txt', { type: 'text/plain', lastModified: 3 }), { a: shared, b: shared }, cycle, Object(1), new Error('oops'), new RangeError('range'), new ImageData(1, 1), new DOMException('m', 'AbortError')];
    const tx = db.transaction('s', 'readwrite'), s = tx.objectStore('s');
    list.forEach((v, i) => s.put(v, i));
    const back = await done(s.getAll());
    log(await end(tx));
    for (const [i, v] of back.entries()) {
      const text = i === 18 ? `cycle ${v.self === v}` : i === 17 ? `shared ${v.a === v.b}` : show(v);
      log(i, text);
    }
    log(await back[15].text(), await back[16].text(), 1 in back[9], back[10].buffer.byteLength, back[20] instanceof Error, back[21] instanceof RangeError);
    const v = { n: 1 }; const tx2 = db.transaction('s', 'readwrite'); tx2.objectStore('s').put(v, 'live'); v.n = 2;
    log(show(await done(tx2.objectStore('s').get('live'))));
    await end(tx2); db.close();
  },

  async all(log) {
    const db = await open('all', 1, (db) => { const s = db.createObjectStore('s', { keyPath: 'id' }); s.createIndex('g', 'g'); for (let i = 1; i <= 6; i++) s.put({ id: i, g: 'xyz'[i % 3] }); });
    const s = db.transaction('s').objectStore('s'), i = s.index('g');
    const R = IDBKeyRange;
    for (const [name, a] of [['getAllKeys', []], ['getAllKeys', [null, 2]], ['getAllKeys', [undefined, 0]], ['getAllKeys', [R.lowerBound(3, true)]], ['getAllKeys', [R.bound(2, 5), 2]], ['getAllKeys', [3]], ['getAllKeys', ['x']], ['getAllKeys', [{ query: R.bound(2, 5), count: 2, direction: 'prev' }]], ['getAll', [{ direction: 'prev', count: 1 }]], ['getAll', [2]], ['getAllRecords', []], ['getAllRecords', [{ count: 2, direction: 'prev', query: R.upperBound(4) }]]]) {
      if (!s[name]) continue;
      log(name, show(a), 'store', attempt(() => null) && show(await done(s[name](...a)).catch((e) => e)), 'index', show(await done(i[name](...a)).catch((e) => e)));
    }
    for (const direction of ['nextunique', 'prevunique']) log(direction, show(await done(i.getAllKeys({ direction }))), show(await done(s.getAllKeys({ direction }))));
    log(attempt(() => s.getAll({ direction: 'x' })), attempt(() => s.getAllRecords(1)), attempt(() => s.getAllRecords({ query: {} })), attempt(() => s.getAll({ count: -1 })));
    log(show(await done(i.get('y'))), show(await done(i.getKey('y'))), show(await done(i.count('y'))), show(await done(i.count())), show(await done(i.get('none'))), show(await done(i.getKey('none'))));
    db.close();
  },

  async cursors(log) {
    const db = await open('cursors', 1, (db) => { const s = db.createObjectStore('s', { keyPath: 'id' }); s.createIndex('g', 'g'); for (const [id, g] of [[1, 'a'], [2, 'b'], [3, 'a'], [4, 'c'], [5, 'b'], [6, 'b']]) s.put({ id, g }); const m = db.createObjectStore('m'); for (let i = 0; i < 5; i++) m.put(i, i); });
    const walk = (request, step) => new Promise((resolve) => { const out = []; request.onsuccess = () => { const c = request.result; if (!c) return resolve(out.join(' ')); out.push(`${c.key}/${c.primaryKey}`); (step || ((c) => c.continue()))(c); }; });
    let tx = db.transaction(['s', 'm'], 'readwrite'); let s = tx.objectStore('s'), i = s.index('g');
    for (const d of ['next', 'nextunique', 'prev', 'prevunique']) log(d, await walk(s.openCursor(null, d)), '|', await walk(i.openCursor(null, d)), '|', await walk(i.openKeyCursor(IDBKeyRange.lowerBound('b'), d)), '|', await walk(i.openCursor(IDBKeyRange.upperBound('b', true), d)));
    log(await walk(s.openCursor(), (c) => c.advance(2)), '|', await walk(i.openCursor(), (c) => c.advance(4)), '|', await walk(i.openCursor(null, 'prevunique'), (c) => c.advance(2)));
    log(await walk(s.openCursor(), (c) => c.continue(c.key + 2)), '|', await walk(i.openCursor(), (c) => c.key === 'a' ? c.continue('b') : c.key === 'b' && c.primaryKey === 2 ? c.continuePrimaryKey('b', 6) : c.continue()));
    const r = s.openCursor(); const c = await done(r);
    log(show(c), c.source === s, c.direction, c.request === r, c.key === c.key, c.value === c.value, show(await done(i.openKeyCursor())));
    for (const f of [() => c.continue(1), () => c.continue(0), () => c.continue({}), () => c.advance(0), () => c.advance(-1), () => c.advance(), () => c.continuePrimaryKey(1, 1), () => c.update(), () => c.update({ id: 9 }), () => c.update({ id: 1, g: 'z' }), () => c.delete()]) log(attempt(f));
    c.continue(); log(attempt(() => c.continue()), attempt(() => c.update({ id: 1 })), attempt(() => c.delete()), attempt(() => c.advance(1)));
    log(r.readyState, attempt(() => r.result));
    log(show(await done(r)), show(r.result === c));
    c.delete(); log(show(await done(s.get(2))), show(await done(s.count())));
    c.continue(100); log(show(await done(r)), show(c.key), show(c.primaryKey), show(c.value), attempt(() => c.continue()), attempt(() => c.delete()));
    const k = await done(i.openCursor(null, 'prev')); log(show(k), attempt(() => k.continuePrimaryKey('c', 9)), attempt(() => k.continue('d')), attempt(() => k.continuePrimaryKey('c')));
    const u = await done(i.openCursor(null, 'nextunique')); log(attempt(() => u.continuePrimaryKey('c', 9)));
    const kc = await done(i.openKeyCursor()); log(attempt(() => kc.update({})), attempt(() => kc.delete()), 'value' in kc);
    const sk = await done(s.openKeyCursor()); log(show(sk), attempt(() => sk.continuePrimaryKey(1, 1)));
    // Records that change under the cursor.
    const m = tx.objectStore('m'); log(await walk(m.openCursor(), (c) => { if (c.key === 1) { m.delete(2); m.put('new', 3.5); } c.continue(); }));
    log(await walk(m.openCursor(null, 'prev'), (c) => { if (c.value !== 'up') c.update('up'); c.continue(); }), show(await done(m.getAll())));
    log(await end(tx), attempt(() => k.continue()), attempt(() => k.advance(1)), attempt(() => c.delete()));
    tx = db.transaction('s'); const ro = await done(tx.objectStore('s').openCursor()); log(attempt(() => ro.delete()), attempt(() => ro.update({ id: 1 })));
    db.close();
  },

  async indexes(log) {
    const db = await open('indexes', 1, (db) => {
      const s = db.createObjectStore('s', { keyPath: 'id' });
      s.put({ id: 1, t: ['a', 'b', 'a', {}], u: 'one' }); s.put({ id: 2, t: 'b', u: 'two' }); s.put({ id: 3 });
      const m = s.createIndex('m', 't', { multiEntry: true }), f = s.createIndex('f', 't'), u = s.createIndex('u', 'u', { unique: true }), l = s.createIndex('l', ['id', 'u']);
      for (const x of [m, f, u, l]) log(show(x), x.name, show(x.keyPath), x.multiEntry, x.unique, x.objectStore === s, x === s.index(x.name));
      log(show(s.indexNames));
    });
    let tx = db.transaction('s', 'readwrite'), s = tx.objectStore('s');
    for (const n of s.indexNames) log(n, show((await done(s.index(n).getAllKeys()))), show(await done(s.index(n).count())));
    log(show(await done(s.add({ id: 4, u: 'one' })).catch((e) => e)), show(await done(s.count())));
    log(show(await done(s.put({ id: 1, u: 'one', t: ['c'] }))), show(await done(s.index('m').getAllKeys())), show(await done(s.index('m').getAllKeys('c'))));
    log(show(await done(s.put({ id: 1, u: 'two' })).catch((e) => e)), show(await done(s.get(1))));
    await done(s.delete(1)); log(show(await done(s.index('u').getAllKeys())), show(await done(s.index('m').getAllKeys())));
    await done(s.delete(IDBKeyRange.bound(2, 3))); log(await end(tx));
    db.close();
    const events = [];
    const failed = await open('indexes', 2, (db, tx) => {
      const s = tx.objectStore('s'); s.put({ id: 1, x: 1 }); s.put({ id: 2, x: 1 });
      const i = s.createIndex('x', 'x', { unique: true });
      tx.onerror = (e) => events.push('tx error ' + show(e.target)); tx.onabort = () => events.push('tx abort ' + show(tx.error)); db.onabort = () => events.push('db abort'); db.onerror = () => events.push('db error');
      i.get(1).onerror = (e) => events.push('get ' + show(e.target.error));
    }).catch((e) => e);
    log(show(failed), show(events));
    const again = await open('indexes'); log(again.version, show(again.transaction('s').objectStore('s').indexNames), show(await done(again.transaction('s').objectStore('s').count()))); again.close();
  },

  async events(log) {
    const db = await open('events', 1, (db) => db.createObjectStore('s'));
    const spy = (o, name, ...types) => types.forEach((type) => { o.addEventListener(type, (e) => log(name, type, 'capture', e.eventPhase), true); o.addEventListener(type, (e) => log(name, type, 'bubble', e.eventPhase, show(e.target))); });
    spy(db, 'db', 'success', 'error', 'abort', 'complete');
    let tx = db.transaction('s', 'readwrite'); spy(tx, 'tx', 'success', 'error', 'abort', 'complete');
    tx.objectStore('s').put(1, 1).addEventListener('success', () => log('request success'));
    await end(tx); log('-');
    tx = db.transaction('s', 'readwrite'); spy(tx, 'tx', 'error', 'abort', 'complete');
    let r = tx.objectStore('s').add(1, 1); spy(r, 'request', 'error');
    const r2 = tx.objectStore('s').put(5, 5); spy(r2, 'second', 'error', 'success');
    log(await end(tx), show(tx.error), show(r.error), show(r2.error)); log('-');
    tx = db.transaction('s', 'readwrite'); r = tx.objectStore('s').add(1, 1); r.onerror = (e) => { e.preventDefault(); e.stopPropagation(); log('stopped'); };
    log(await end(tx), show(tx.error)); log('-');
    tx = db.transaction('s', 'readwrite'); r = tx.objectStore('s').put(1, 9); spy(tx, 'tx', 'abort');
    r.onsuccess = () => { tx.abort(); log('aborted', show(tx.error), attempt(() => tx.abort())); };
    log(await end(tx), show(tx.error), show(await done(db.transaction('s').objectStore('s').count()))); log('-');
    db.close(); await later(20);
  },

  async exceptions(log) {
    const db = await open('exceptions', 1, (db) => db.createObjectStore('s'));
    const quiet = (e) => { e.preventDefault(); log('window', e.message); };
    addEventListener('error', quiet);
    let tx = db.transaction('s', 'readwrite'); tx.objectStore('s').put(1, 1).onsuccess = () => { throw new Error('mine'); };
    log(await end(tx), show(tx.error));
    tx = db.transaction('s', 'readwrite'); tx.objectStore('s').put(2, 1).onsuccess = async () => { throw new Error('async'); };
    const quieter = (e) => { e.preventDefault(); log('rejected', e.reason.message); }; addEventListener('unhandledrejection', quieter);
    log(await end(tx), show(tx.error)); await later(5);
    tx = db.transaction('s', 'readwrite'); r2: { const r = tx.objectStore('s').add(3, 1); r.onerror = (e) => { e.preventDefault(); throw new TypeError('in error'); }; }
    log(await end(tx), show(tx.error));
    removeEventListener('error', quiet); removeEventListener('unhandledrejection', quieter);
    log(show(await done(db.transaction('s').objectStore('s').getAll()))); db.close();
  },

  async active(log) {
    const db = await open('active', 1, (db) => { db.createObjectStore('s'); });
    let tx = db.transaction('s', 'readwrite'), s = tx.objectStore('s');
    await null; log('microtask', attempt(() => s.put(1, 1)));
    await later(0); log('timer', attempt(() => s.put(1, 1)));
    tx = db.transaction('s', 'readwrite'); s = tx.objectStore('s');
    let hold = done(s.put(1, 1));
    setTimeout(() => log('between', attempt(() => s.put(2, 2))), 0);
    await hold; log('after a request', attempt(() => s.put(3, 3)));
    for (let i = 0; i < 5; i++) await null; log('later microtask', attempt(() => s.put(4, 4)));
    log(await end(tx)); log('done', attempt(() => s.get(1)));
    // A transaction without a request completes.
    tx = db.transaction('s'); log(await end(tx));
    // commit().
    tx = db.transaction('s', 'readwrite'); s = tx.objectStore('s'); const order = [];
    s.put(5, 5).onsuccess = () => order.push('put', attempt(() => s.put(6, 6))); tx.commit();
    log(attempt(() => s.put(7, 7)), attempt(() => tx.commit()), attempt(() => tx.abort === undefined)); log(await end(tx), show(order));
    // A clone with a getter that aborts, or that uses the transaction.
    tx = db.transaction('s', 'readwrite'); s = tx.objectStore('s'); let inner;
    log(attempt(() => s.put({ get x() { inner = attempt(() => s.get(1)); return 1; } }, 1)), inner);
    log(attempt(() => s.put({ get x() { tx.abort(); return 1; } }, 1))); await end(tx);
    db.close();
  },

  async order(log) {
    const db = await open('order', 1, (db) => { for (const n of 'abc') db.createObjectStore(n); });
    const out = [];
    const start = (name, stores, mode, work = 1) => { const tx = db.transaction(stores, mode); const step = (n) => { tx.objectStore(stores[0]).get(1).onsuccess = () => { out.push(name + n); if (n < work) step(n + 1); }; }; step(1); return end(tx).then(() => out.push(name + '.')); };
    await Promise.all([start('r', 'a', 'readonly', 3), start('s', 'a', 'readonly', 3), start('w', 'a', 'readwrite', 2), start('t', 'a', 'readonly', 2), start('x', ['b'], 'readwrite', 2), start('y', ['c', 'b'], 'readwrite', 1), start('z', ['c'], 'readonly', 1)]);
    log(out.filter((e) => 'rsw'.includes(e[0])).filter((e) => e[0] === 'w' || e.endsWith('.')).join(' '));
    log(out.filter((e) => 'wt'.includes(e[0])).join(' ')); log(out.filter((e) => 'xyz'.includes(e[0])).join(' '));
    db.close();
  },

  async upgrade(log) {
    const db = await open('upgrade', 1, (db, tx) => {
      const a = db.createObjectStore('a'), b = db.createObjectStore('b'); a.put('x', 1); b.createIndex('i', 'i'); a.name = 'renamed';
      log(show(db.objectStoreNames), a.name, attempt(() => { a.name = 'b'; }), attempt(() => tx.objectStore('a')), tx.objectStore('renamed') === a); b.index('i').name = 'j'; log(show(b.indexNames));
      const i = b.index('j'); b.deleteIndex('j'); log(show(b.indexNames), attempt(() => i.get(1)), attempt(() => i.name));
      db.deleteObjectStore('b'); log(show(db.objectStoreNames), attempt(() => b.get(1)), attempt(() => b.name), attempt(() => { b.name = 'q'; }), attempt(() => b.createIndex('z', 'z')), show(b.indexNames), attempt(() => tx.objectStore('b')));
      log(attempt(() => { a.name = 'renamed'; }));
    });
    log(show(db.objectStoreNames), show(await done(db.transaction('renamed').objectStore('renamed').get(1)))); db.close();
    // An upgrade that aborts.
    let names; const gone = await open('upgrade', 2, (db, tx) => { const s = tx.objectStore('renamed'); s.put('y', 2); s.createIndex('k', 'k'); db.createObjectStore('n'); s.name = 'other'; tx.abort(); names = [show(db.objectStoreNames), db.version, s.name, show(s.indexNames)]; tx.addEventListener('abort', () => names.push(show(db.objectStoreNames), db.version)); }).catch((e) => e);
    log(show(gone), show(names)); const back = await open('upgrade'); log(back.version, show(back.objectStoreNames), show(await done(back.transaction('renamed').objectStore('renamed').getAll()))); back.close();
    // A new database whose upgrade aborts is not there.
    log(show(await open('upgrade-new', 5, (db, tx) => tx.abort()).catch((e) => e)), (await indexedDB.databases()).filter((d) => d.name === 'upgrade-new').length);
    // close() in the upgrade.
    log(show(await open('upgrade', 3, (db) => db.close()).catch((e) => e)), show((await indexedDB.databases()).filter((d) => d.name === 'upgrade')));
    // close() in the `complete` event of the upgrade.
    let closed; log(show(await open('upgrade-close', 1, (db, tx) => { closed = db; tx.oncomplete = () => db.close(); }).catch((e) => e)), show((await indexedDB.databases()).filter((d) => d.name === 'upgrade-close')), attempt(() => closed.transaction('x')));
    // The transaction stays active over a promise, and an exception aborts.
    addEventListener('error', (e) => e.preventDefault(), { once: true });
    log(show(await open('upgrade', 4, () => { throw new Error('mine'); }).catch((e) => e)));
    const late = await open('upgrade', 5, async (db, tx) => { await done(tx.objectStore('renamed').get(1)); db.createObjectStore('late'); }); log(show(late.objectStoreNames)); late.close();
    log(attempt(() => late.createObjectStore('x')));
  },

  async versions(log) {
    const one = await open('versions', 1); const events = [];
    one.onversionchange = (e) => { events.push(`one ${e.oldVersion} ${e.newVersion} ${show(e)} ${e.target === one}`); };
    const request = indexedDB.open('versions', 2);
    request.onblocked = (e) => { events.push(`blocked ${e.oldVersion} ${e.newVersion} ${show(e)} ${request.readyState}`); one.close(); };
    request.onupgradeneeded = () => events.push('upgrade');
    const two = await done(request); log(show(events), two.version); events.length = 0;
    two.onversionchange = (e) => { events.push(`two ${e.oldVersion} ${show(e.newVersion)}`); two.close(); };
    const gone = indexedDB.deleteDatabase('versions'); gone.onblocked = () => events.push('blocked');
    await done(gone); log(show(events)); events.length = 0;
    // A transaction that runs keeps a closed connection open.
    const three = await open('versions', 1, (db) => db.createObjectStore('s')); const tx = three.transaction('s', 'readwrite'); let n = 0;
    const more = () => { tx.objectStore('s').put(1, 1).onsuccess = () => { events.push('put'); if (++n < 3) more(); }; }; more(); tx.oncomplete = () => events.push('complete'); three.close();
    const after = indexedDB.deleteDatabase('versions'); after.onblocked = () => events.push('blocked'); after.onsuccess = () => events.push('deleted'); await end(new Proxy(after, { set(t, k, v) { if (k === 'oncomplete') t.addEventListener('success', () => v()); return true; } }));
    log(show(events.filter((e) => e !== 'blocked'))); events.length = 0;
    // Requests of one name wait for each other.
    const list = [indexedDB.open('versions', 1), indexedDB.open('versions', 2), indexedDB.deleteDatabase('versions'), indexedDB.open('versions', 1)];
    await Promise.all(list.map((r, i) => new Promise((resolve) => { r.onsuccess = () => { events.push(`${i} ${show(r.result)}`); if (r.result) { r.result.onversionchange = (e) => e.target.close(); } resolve(); }; })));
    log(show(events)); list[3].result.close();
  },

  async version_event(log) {
    const e = new IDBVersionChangeEvent('x', { oldVersion: 3, newVersion: 4, bubbles: true });
    log(show(e), e.type, e.oldVersion, e.newVersion, e.dataLoss, show(e.dataLossMessage), show(new IDBVersionChangeEvent('y').newVersion), new IDBVersionChangeEvent('y').oldVersion, attempt(() => new IDBVersionChangeEvent()), show(new IDBVersionChangeEvent('y', { newVersion: null }).newVersion));
  },

  async blobs(log) {
    const db = await open('blobs', 1, (db) => db.createObjectStore('s'));
    const blob = new Blob([new Uint8Array(70000).fill(7)], { type: 'image/png' });
    const tx = db.transaction('s', 'readwrite'); tx.objectStore('s').put({ blob, slice: blob.slice(10, 20, 'a/b'), again: blob }, 1); log(await end(tx));
    const v = await done(db.transaction('s').objectStore('s').get(1)); log(show(v), v.blob === v.again);
    const bytes = new Uint8Array(await v.blob.arrayBuffer()); log(bytes.length, bytes[69999], (await v.slice.arrayBuffer()).byteLength); db.close();
  },

  async names(log) {
    const names = ['', 'ž', '\u{1F600}', 'a b', 'A', 'a', '\0']; const db = await open('names', 1, (db) => names.forEach((n) => db.createObjectStore(n)));
    log(show(db.objectStoreNames), db.objectStoreNames.length, show(db.objectStoreNames.item(0)), show(db.objectStoreNames.item(99)), db.objectStoreNames.contains('ž'), db.objectStoreNames.contains('x'), show(db.objectStoreNames[1]), show(db.objectStoreNames[99]));
    db.close(); const other = await open('', 1); log(show(other.name)); other.close(); await done(indexedDB.deleteDatabase(''));
  },

  async storage(log) {
    log(show(navigator.storage), navigator.storage === navigator.storage); const e = await navigator.storage.estimate();
    log(typeof e.quota, typeof e.usage, e.quota > 1e6, await navigator.storage.persisted());
  },
};

/** Runs the case `name`: its lines. */
async function runCase(name) {
  const lines = [];
  const log = (...values) => lines.push(values.map((v) => (typeof v === 'string' ? v : String(v))).join(' '));
  try { await cases[name](log); } catch (e) { log(`FAILED ${show(e)}`, e && e.stack); }
  return lines;
}
