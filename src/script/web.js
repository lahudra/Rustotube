  // No disk or cross-document state. A separate, bounded map per realm.
  function sessionStore() {
    const items = new Map();
    const store = {
      get length() {
        return items.size;
      },
      key(i) {
        return [...items.keys()][i] ?? null;
      },
      getItem(k) {
        return items.get(String(k)) ?? null;
      },
      removeItem(k) {
        items.delete(String(k));
      },
      clear() {
        items.clear();
      },
      setItem(k, v) {
        k = String(k);
        v = String(v);
        let total = k.length + v.length;
        for (const [name, val] of items) if (name !== k) total += name.length + val.length;
        if (total > 65536 || (items.size >= 512 && !items.has(k))) bad('QuotaExceededError');
        items.set(k, v);
      },
    };
    return new Proxy(store, {
      get: (o, k) => (k in o ? o[k] : items.get(k)),
      set(o, k, v) {
        o.setItem(k, v);
        return true;
      },
      deleteProperty(o, k) {
        o.removeItem(k);
        return true;
      },
    });
  }
  const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  function btoa(s) {
    s = String(s);
    if (/[^\x00-\xff]/.test(s)) bad('InvalidCharacterError');
    let out = '';
    for (let i = 0; i < s.length; i += 3) {
      const x = (s.charCodeAt(i) << 16) | (s.charCodeAt(i + 1) << 8) | s.charCodeAt(i + 2);
      out +=
        alphabet[x >> 18] +
        alphabet[(x >> 12) & 63] +
        (i + 1 < s.length ? alphabet[(x >> 6) & 63] : '=') +
        (i + 2 < s.length ? alphabet[x & 63] : '=');
    }
    return out;
  }
  function atob(s) {
    s = String(s).replace(/[ \t\r\n\f]/g, '');
    if (!(s.length % 4)) s = s.replace(/==?$/, '');
    if (s.length % 4 === 1 || /[^A-Za-z0-9+/]/.test(s)) bad('InvalidCharacterError');
    let bits = 0,
      num = 0,
      out = '';
    for (const c of s) {
      num = (num << 6) | alphabet.indexOf(c);
      bits += 6;
      if (bits >= 8) {
        bits -= 8;
        out += String.fromCharCode((num >> bits) & 255);
      }
    }
    return out;
  }
  class URLSearchParams {
    constructor(init = '') {
      this.pairs = [];
      if (typeof init === 'string') {
        const decode = (s) => {
          s = s.replace(/\+/g, ' ');
          try {
            return decodeURIComponent(s);
          } catch {
            return s;
          }
        };
        for (const item of init.replace(/^\?/, '').split('&'))
          if (item) {
            const [k, ...rest] = item.split('=');
            this.append(decode(k), decode(rest.join('=')));
          }
      } else for (const [k, v] of init[Symbol.iterator] ? init : Object.entries(init)) this.append(k, v);
    }
    append(k, v) {
      this.dirty = true;
      this.pairs.push([String(k), String(v)]);
    }
    get size() {
      return this.pairs.length;
    }
    get(k) {
      return this.pairs.find(([name]) => name === String(k))?.[1] ?? null;
    }
    getAll(k) {
      return this.pairs.filter(([name]) => name === String(k)).map((p) => p[1]);
    }
    has(k) {
      return this.get(k) !== null;
    }
    set(k, v) {
      const i = this.pairs.findIndex((p) => p[0] === String(k));
      this.delete(k);
      this.pairs.splice(i < 0 ? this.pairs.length : i, 0, [String(k), String(v)]);
    }
    delete(k) {
      this.dirty = true;
      this.pairs = this.pairs.filter((p) => p[0] !== String(k));
    }
    sort() {
      this.dirty = true;
      this.pairs.sort((a, b) => (a[0] === b[0] ? 0 : a[0] < b[0] ? -1 : 1));
    }
    forEach(fn, obj) {
      for (const [k, v] of this) fn.call(obj, v, k, this);
    }
    *entries() {
      for (const p of this.pairs) yield p.slice();
    }
    *keys() {
      for (const p of this.pairs) yield p[0];
    }
    *values() {
      for (const p of this.pairs) yield p[1];
    }
    [Symbol.iterator]() {
      return this.entries();
    }
    toString() {
      const enc = (x) =>
        encodeURIComponent(x)
          .replace(/%20/g, '+')
          .replace(/[!~'()]/g, (c) => '%' + c.charCodeAt(0).toString(16).toUpperCase());
      return this.pairs.map(([k, v]) => enc(k) + '=' + enc(v)).join('&');
    }
  }
  const observers = new Set();
  class MutationObserver {
    constructor(fn) {
      this.fn = fn;
      this.targets = new Map();
      this.queue = [];
    }
    disconnect() {
      observers.delete(this);
      this.targets.clear();
      this.queue = [];
    }
    takeRecords() {
      return this.queue.splice(0);
    }
    observe(target, opts) {
      if (observers.size >= 32 || this.targets.size >= 64) throw RangeError();
      this.targets.set(target, opts);
      observers.add(this);
    }
  }
  function mutation(target, type, addedNodes = [], removedNodes = [], attributeName = null, oldValue = null) {
    if (boxObservers.size) boxesChanged();
    for (const obs of observers) {
      for (let el = target; el; el = el.parentNode) {
        const opts = obs.targets.get(el);
        if (
          !opts?.[type] ||
          (el !== target && !opts.subtree) ||
          (attributeName && opts.attributeFilter && !opts.attributeFilter.includes(attributeName))
        )
          continue;
        if (!obs.queue.length)
          Promise.resolve().then(() => {
            if (obs.queue.length) obs.fn(obs.takeRecords(), obs);
          });
        if (obs.queue.length < 256)
          obs.queue.push({
            target,
            type,
            addedNodes,
            removedNodes,
            attributeName,
            oldValue: opts.attributeOldValue || opts.characterDataOldValue ? oldValue : null,
          });
        break;
      }
    }
  }
  class MessageEvent extends Event {
    constructor(type, options = {}) {
      super(type, options);
      this.data = options.data;
      this.origin = options.origin || '';
      this.source = options.source || null;
    }
  }
  const copy = (value) => cloneValue(value);
  class MessagePort {
    constructor() {
      this.queue = [];
    }
    set onmessage(fn) {
      this.handler = fn;
      this.start();
    }
    get onmessage() {
      return this.handler;
    }
    close() {
      this.closed = true;
      this.queue.length = 0;
    }
    start() {
      this.started = true;
      this.flush();
    }
    flush() {
      if (!this.started || this.closed || !this.queue.length || this.scheduled) return;
      this.scheduled = true;
      setTimeout(() => {
        this.scheduled = false;
        for (const data of this.queue.splice(0))
          if (!this.closed) this.dispatchEvent(new MessageEvent('message', { data }));
      }, 0);
    }
    postMessage(data) {
      if (this.closed || this.peer.closed) return;
      if (this.peer.queue.length >= 64) throw RangeError();
      this.peer.queue.push(copy(data));
      this.peer.flush();
    }
  }
  Object.assign(MessagePort.prototype, eventMethods);
  class MessageChannel {
    constructor() {
      this.port1 = new MessagePort();
      this.port2 = new MessagePort();
      this.port1.peer = this.port2;
      this.port2.peer = this.port1;
    }
  }
  function postMessage(value, to = '/') {
    if (to !== '*' && to !== '/' && to !== origin) return;
    const data = copy(value);
    setTimeout(
      () => dispatch.call(globalThis, new MessageEvent('message', { data, source: globalThis, origin })),
      0,
    );
  }
  Object.assign(globalThis, {
    atob,
    btoa,
    URLSearchParams,
    MutationObserver,
    MessageChannel,
    MessageEvent,
    postMessage,
    sessionStorage: sessionStore(),
    performance: { now: () => now() },
  });
