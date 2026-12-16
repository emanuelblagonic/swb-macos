// Init script for `swbtools replay --init-script` (M22 step 1): which of the
// APIs of M22 (workers, `crypto.subtle`, streams) a page reads and calls, and
// with which arguments. Every frame writes one console line per different
// (API, arguments, calling script): `[api] {"a": API, "v": arguments, "by":
// script, "f": frame URL}` (read them with `--console-out`); `__apis()` gives
// the counts of its own frame (`--record "__apis()"`). The globals are read through
// accessors, so a feature test (`typeof ReadableStream`) counts as `read`.
(() => {
  const counts = new Map();
  const seen = new Set();
  const { Error: PageError, JSON: json, Object: object, Reflect: reflect } = window;
  const debug = console.debug.bind(console);
  // True while this file works: its own reads do not count (also during the set-up).
  let busy = true;

  // The URL of the script that called: the first stack line that is not this file.
  function caller() {
    const lines = String(new PageError().stack).split("\n").slice(1);
    for (const line of lines) {
      const match = /((?:https?|blob|data):[^\s)]+?):(\d+):(\d+)\)?$/.exec(line);
      if (match) return `${match[1].slice(0, 160)}:${match[2]}:${match[3]}`;
    }
    return "?";
  }

  // A short text of an argument: kinds and sizes, no content.
  function show(value, depth = 0) {
    if (value === null || value === undefined) return String(value);
    if (typeof value === "string") return depth ? value.slice(0, 60) : value.slice(0, 160);
    if (typeof value === "number" || typeof value === "boolean") return value;
    if (typeof value === "function") return "function";
    if (ArrayBuffer.isView(value)) return `${value.constructor.name}(${value.byteLength})`;
    if (value instanceof ArrayBuffer) return `ArrayBuffer(${value.byteLength})`;
    if (Array.isArray(value)) return depth > 2 ? "[...]" : value.slice(0, 8).map((v) => show(v, depth + 1));
    const name = object.prototype.toString.call(value).slice(8, -1);
    if (name === "CryptoKey") return `CryptoKey(${value.algorithm.name} ${value.algorithm.length || ""})`;
    if (name !== "Object" || depth > 2) return name;
    const out = {};
    for (const key of object.keys(value).slice(0, 12)) out[key] = show(value[key], depth + 1);
    return out;
  }

  function note(api, args) {
    if (busy) return;
    busy = true;
    try {
      counts.set(api, (counts.get(api) || 0) + 1);
      const by = caller();
      let shown = "";
      try {
        shown = args === undefined ? "" : Array.from(args, (a) => show(a));
      } catch (error) {
        shown = "unreadable";
      }
      // Sizes vary from call to call: they do not make a new line.
      const key = `${api}|${json.stringify(shown).replace(/\(\d+\)/g, "()")}|${by}`;
      if (!seen.has(key) && seen.size < 2000) {
        seen.add(key);
        debug(`[api] ${json.stringify({ a: api, v: shown, by, f: location.href.slice(0, 100) })}`);
      }
    } finally {
      busy = false;
    }
  }

  function wrapMembers(name, target, only) {
    for (const key of reflect.ownKeys(target)) {
      if (key === "constructor" || (only && !only.includes(key))) continue;
      const desc = object.getOwnPropertyDescriptor(target, key);
      if (!desc || !desc.configurable) continue;
      const label = `${name}.${String(key)}`;
      if (typeof desc.value === "function") {
        const original = desc.value;
        desc.value = new Proxy(original, {
          apply(fn, self, args) {
            note(label, args);
            return reflect.apply(fn, self, args);
          },
        });
      } else if (desc.get) {
        const original = desc.get;
        desc.get = new Proxy(original, {
          apply(fn, self, args) {
            note(`${label} get`);
            return reflect.apply(fn, self, args);
          },
        });
      } else continue;
      object.defineProperty(target, key, desc);
    }
  }

  // The global `name`: reads and `new` count; members of the prototype too.
  function wrapGlobal(name) {
    const original = window[name];
    if (typeof original !== "function") return;
    const wrapped = new Proxy(original, {
      construct(fn, args, target) {
        note(`new ${name}`, args);
        return reflect.construct(fn, args, target === wrapped ? fn : target);
      },
    });
    if (original.prototype) {
      wrapMembers(name, original.prototype);
      object.defineProperty(original.prototype, "constructor", {
        value: wrapped, writable: true, configurable: true, enumerable: false,
      });
    }
    let current = wrapped;
    object.defineProperty(window, name, {
      configurable: true,
      enumerable: false,
      get() {
        note(`read ${name}`);
        return current;
      },
      set(value) {
        note(`write ${name}`);
        current = value;
      },
    });
  }

  for (const name of [
    "Worker", "SharedWorker", "ReadableStream", "ReadableStreamDefaultReader",
    "ReadableStreamBYOBReader", "ReadableStreamDefaultController", "ReadableByteStreamController",
    "ReadableStreamBYOBRequest", "WritableStream", "WritableStreamDefaultWriter",
    "WritableStreamDefaultController", "TransformStream", "TransformStreamDefaultController",
    "ByteLengthQueuingStrategy", "CountQueuingStrategy", "TextDecoderStream", "TextEncoderStream",
    "CompressionStream", "DecompressionStream", "OffscreenCanvas", "SubtleCrypto", "CryptoKey",
  ]) wrapGlobal(name);
  if (window.ReadableStream && ReadableStream.from) wrapMembers("ReadableStream", ReadableStream, ["from"]);
  wrapMembers("Response", Response.prototype, ["body"]);
  wrapMembers("Request", Request.prototype, ["body"]);
  wrapMembers("Blob", Blob.prototype, ["stream"]);
  wrapMembers("Crypto", Crypto.prototype, ["subtle"]);
  wrapMembers("window", window, ["isSecureContext"]);
  if (window.ServiceWorkerContainer) {
    wrapMembers("ServiceWorkerContainer", ServiceWorkerContainer.prototype, ["register"]);
  }
  // A body that is a stream, and a source text of a worker made from a Blob.
  const wrapCall = (name, isStream) => {
    const original = window[name];
    window[name] = new Proxy(original, {
      apply(fn, self, args) {
        if (isStream(args)) note(`${name} with a stream`, args);
        return reflect.apply(fn, self, args);
      },
      construct(fn, args, target) {
        if (isStream(args)) note(`new ${name} with a stream`, args);
        return reflect.construct(fn, args, target);
      },
    });
  };
  const kind = (value) => object.prototype.toString.call(value);
  wrapCall("Response", (args) => kind(args[0]) === "[object ReadableStream]");
  wrapCall("Request", (args) => kind(args[1] && args[1].body) === "[object ReadableStream]");
  wrapCall("fetch", (args) => kind(args[1] && args[1].body) === "[object ReadableStream]");
  object.defineProperty(window, "__apis", {
    value: () => json.stringify(object.fromEntries(counts)),
    enumerable: false,
  });
  busy = false;
})();
