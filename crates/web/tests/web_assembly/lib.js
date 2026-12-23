// What the scripts of the test share: a writer of modules, and the record of
// an expression with its value or error.
const out = [];
const show = v => {
  try {
    if (typeof v == 'string') return JSON.stringify(v);
    if (typeof v == 'bigint') return v + 'n';
    if (v instanceof Error) return v.name + ': ' + v.message;
    if (Array.isArray(v)) return '[' + v.map(show) + ']';
    if (typeof v == 'function') return 'function ' + v.name + '/' + v.length;
    return typeof v == 'object' && v ? Object.prototype.toString.call(v) + ' ' + JSON.stringify(v) : String(v);
  } catch (e) {
    return 'unshowable ' + e;
  }
};
const failure = e => '! ' + (e && e.constructor ? e.constructor.name : '') + ' ' + (e && e.message !== undefined ? e.message : show(e));
// The value of an expression in the global scope.
const T = src => {
  let r;
  try { r = show((0, eval)(src)); } catch (e) { r = failure(e); }
  out.push(src + '  =>  ' + r);
};
// The value of a promise.
const A = async src => {
  let r;
  try { r = show(await eval(src)); } catch (e) { r = failure(e); }
  out.push('await ' + src + '  =>  ' + r);
};
// Unsigned LEB128, vectors, sections and names of the binary format.
const u = n => { const o = []; do { let b = n & 127; n >>>= 7; if (n) b |= 128; o.push(b); } while (n); return o; };
const vec = a => [...u(a.length), ...a.flat(9)];
const sec = (id, b) => [id, ...u(b.length), ...b];
const str = t => [...u(t.length), ...[...t].map(c => c.charCodeAt(0))];
const I = 0x7f, L = 0x7e, F = 0x7d, D = 0x7c, FR = 0x70, XR = 0x6f;
// The bytes of a module. types: [[params, results]], imports: [[module,
// name, description]], funcs: [[type, locals, body]], exports: [[name, kind,
// index]]; the other sections as lists of bytes.
const M = d => {
  const b = [0, 0x61, 0x73, 0x6d, 1, 0, 0, 0];
  const s = (id, l) => { if (l && l.length) b.push(...sec(id, vec(l))); };
  s(1, (d.types || []).map(([p, r]) => [0x60, ...vec(p), ...vec(r)]));
  s(2, (d.imports || []).map(([m, n, x]) => [...str(m), ...str(n), ...x]));
  s(3, (d.funcs || []).map(f => u(f[0])));
  s(4, d.tables);
  s(5, d.mems);
  s(13, d.tags);
  s(6, d.globals);
  s(7, (d.exports || []).map(([n, k, i]) => [...str(n), k, ...u(i)]));
  if (d.start !== undefined) b.push(...sec(8, u(d.start)));
  s(9, d.elems);
  if (d.datas) b.push(...sec(12, u(d.datas.length)));
  s(10, (d.funcs || []).map(f => { const c = [...vec(f[1]), ...f[2], 0x0b]; return [...u(c.length), ...c]; }));
  s(11, d.datas);
  return new Uint8Array(b);
};
const inst = (d, i) => new WebAssembly.Instance(new WebAssembly.Module(M(d)), i);
