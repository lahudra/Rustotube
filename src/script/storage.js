  // Private, memory-only object stores. Each realm owns its catalog and quota.
  // Never serialize these maps back into the browser or another origin.
  function cloneValue(value, seen = new Map()) {
    if (typeof value === 'function' || typeof value === 'symbol' || value instanceof Element)
      bad('DataCloneError');
    if (value === null || typeof value !== 'object') return value;
    if (seen.has(value)) return seen.get(value);
    if (seen.size > 2048) bad('QuotaExceededError');
    if (blobs.has(value)) return value.slice(0, value.size, value.type);
    if (value instanceof Date) return new Date(+value);
    if (value instanceof ArrayBuffer) return value.slice(0);
    if (ArrayBuffer.isView(value))
      return value instanceof DataView
        ? new DataView(bytesOf(value).slice().buffer)
        : new value.constructor(value);
    const out = Array.isArray(value)
      ? []
      : value instanceof Map
        ? new Map()
        : value instanceof Set
          ? new Set()
          : {};
    seen.set(value, out);
    if (out instanceof Map) for (const [k, v] of value) out.set(cloneValue(k, seen), cloneValue(v, seen));
    else if (out instanceof Set) for (const v of value) out.add(cloneValue(v, seen));
    else
      for (const k of Object.keys(value))
        Object.defineProperty(out, k, {
          value: cloneValue(value[k], seen),
          enumerable: true,
          writable: true,
          configurable: true,
        });
    return out;
  }
  const catalog = new Map();
  const names = (m) =>
    Object.assign([...m.keys()].sort(), {
      contains: (s) => m.has(String(s)),
      item(i) {
        return this[i] ?? null;
      },
    });
  function keyOf(k) {
    if ((typeof k === 'number' && Number.isFinite(k)) || (typeof k === 'string' && k.length < 4096)) return k;
    bad('DataError');
  }
  function cmp(a, b) {
    keyOf(a);
    keyOf(b);
    return typeof a !== typeof b ? (typeof a === 'number' ? -1 : 1) : a === b ? 0 : a < b ? -1 : 1;
  }
  class IDBRequest {
    constructor(source = null, transaction = null) {
      Object.assign(this, { source, transaction, readyState: 'pending', error: null });
    }
    finish(fn) {
      this.readyState = 'done';
      try {
        this.result = fn();
      } catch (e) {
        this.error = e;
      }
      return (
        this.dispatchEvent(new Event(this.error ? 'error' : 'success', { cancelable: !!this.error })) &&
        this.error
      );
    }
  }
  Object.assign(IDBRequest.prototype, eventMethods);
  class IDBObjectStore {
    constructor(transaction, name, s) {
      Object.assign(this, { transaction, name, keyPath: s.keyPath, autoIncrement: s.autoIncrement });
    }
    run(write, op) {
      const t = this.transaction;
      if (t.done) bad('TransactionInactiveError');
      if (write && t.mode === 'readonly') bad('ReadOnlyError');
      if (t.queue.length >= 512) bad('QuotaExceededError');
      const req = new IDBRequest(this, t);
      t.queue.push([req, () => op(t.copies.get(this.name))]);
      return req;
    }
    store(value, key, unique) {
      const data = cloneValue(value);
      if (this.keyPath !== null) {
        if (key !== undefined) bad('DataError');
        key = data[this.keyPath];
      }
      if (key !== undefined || !this.autoIncrement) keyOf(key);
      return this.run(true, (s) => {
        if (key === undefined) {
          key = s.next++;
          if (this.keyPath !== null) data[this.keyPath] = key;
        }
        if (unique && s.items.has(key)) bad('ConstraintError');
        if (s.items.size >= 512 && !s.items.has(key)) bad('QuotaExceededError');
        if (typeof key === 'number' && key >= s.next) s.next = Math.floor(key) + 1;
        s.items.set(key, data);
        return key;
      });
    }
    add(v, k) {
      return this.store(v, k, true);
    }
    put(v, k) {
      return this.store(v, k, false);
    }
    get(k) {
      keyOf(k);
      return this.run(false, (s) => cloneValue(s.items.get(k)));
    }
    getAllKeys(k, limit = 512) {
      return this.run(false, (s) =>
        [...s.items.keys()]
          .filter((x) => k == null || x === k)
          .sort(cmp)
          .slice(0, limit),
      );
    }
    getAll(k, limit = 512) {
      return this.run(false, (s) =>
        [...s.items.keys()]
          .filter((x) => k == null || x === k)
          .sort(cmp)
          .slice(0, limit)
          .map((x) => cloneValue(s.items.get(x))),
      );
    }
    count(k) {
      return this.run(false, (s) => (k == null ? s.items.size : Number(s.items.has(k))));
    }
    delete(k) {
      keyOf(k);
      return this.run(true, (s) => {
        s.items.delete(k);
      });
    }
    clear() {
      return this.run(true, (s) => s.items.clear());
    }
  }
  class IDBTransaction {
    constructor(db, stores, mode) {
      this.db = db;
      this.mode = mode;
      this.stores = stores;
      this.queue = [];
      this.error = null;
    }
    objectStore(k) {
      if (this.done) bad('InvalidStateError');
      k = String(k);
      if (!this.stores.includes(k)) bad('NotFoundError');
      return new IDBObjectStore(this, k, this.db.data.stores.get(k));
    }
    abort() {
      if (this.done) bad('InvalidStateError');
      this.error = new DOMException('Abort', 'AbortError');
      this.done = true;
    }
    run() {
      const stores = this.db.data.stores;
      this.copies = new Map(
        this.stores.map((k) => {
          const s = stores.get(k);
          return [k, { ...s, items: new Map(s?.items) }];
        }),
      );
      for (const [request, op] of this.queue) {
        if (this.error) {
          request.finish(() => bad('AbortError'));
          continue;
        }
        const error = request.finish(op);
        if (error) this.error = error;
      }
      if (!this.error && this.mode !== 'readonly') for (const [k, s] of this.copies) stores.set(k, s);
      this.queue.length = 0;
      this.copies = null;
      this.done = true;
      this.dispatchEvent(new Event(this.error ? 'abort' : 'complete'));
    }
  }
  Object.assign(IDBTransaction.prototype, eventMethods);
  class IDBDatabase {
    constructor(name, data) {
      this.name = name;
      this.data = data;
      this.version = data.version;
    }
    get objectStoreNames() {
      return names(this.data.stores);
    }
    createObjectStore(k, opts = {}) {
      if (!this.upgrade) bad('InvalidStateError');
      k = String(k);
      if (this.data.stores.has(k)) bad('ConstraintError');
      if (this.data.stores.size >= 16) bad('QuotaExceededError');
      this.data.stores.set(k, {
        next: 1,
        keyPath: opts.keyPath ?? null,
        autoIncrement: !!opts.autoIncrement,
        items: new Map(),
      });
      this.upgrade.stores.push(k);
      return this.upgrade.objectStore(k);
    }
    deleteObjectStore(k) {
      if (!this.upgrade) bad('InvalidStateError');
      if (!this.data.stores.delete(k)) bad('NotFoundError');
      this.upgrade.stores = this.upgrade.stores.filter((n) => n !== k);
    }
    transaction(list, mode = 'readonly') {
      if (this.closed || this.upgrade) bad('InvalidStateError');
      if (!['readonly', 'readwrite'].includes(mode)) throw TypeError();
      const stores = typeof list === 'string' ? [list] : Array.from(list);
      if (!stores.length) bad('InvalidAccessError');
      if (stores.some((k) => !this.data.stores.has(k))) bad('NotFoundError');
      const tx = new IDBTransaction(this, stores, mode);
      if (!setTimeout(() => tx.run(), 0)) bad('QuotaExceededError');
      return tx;
    }
    close() {
      this.closed = true;
    }
  }
  Object.assign(IDBDatabase.prototype, eventMethods);
  const indexedDB = {
    cmp,
    async databases() {
      return [...catalog].map(([name, d]) => ({ name, version: d.version }));
    },
    deleteDatabase(name) {
      const req = new IDBRequest();
      setTimeout(
        () =>
          req.finish(() => {
            catalog.delete(String(name));
          }),
        0,
      );
      return req;
    },
    open(name, version) {
      name = String(name);
      if (version !== undefined && (!Number.isSafeInteger(version) || version < 1)) throw TypeError();
      const req = new IDBRequest();
      setTimeout(
        () =>
          req.finish(() => {
            const data = catalog.get(name),
              oldVersion = data?.version ?? 0;
            version ??= oldVersion || 1;
            if (version < oldVersion) bad('VersionError');
            if (!data && catalog.size >= 8) bad('QuotaExceededError');
            if (version === oldVersion) return new IDBDatabase(name, data);
            const staging = { version, stores: new Map(data?.stores) },
              db = new IDBDatabase(name, staging);
            req.result = db;
            req.transaction = db.upgrade = new IDBTransaction(
              db,
              [...staging.stores.keys()],
              'versionchange',
            );
            req.dispatchEvent(Object.assign(new Event('upgradeneeded'), { oldVersion, newVersion: version }));
            const tx = db.upgrade;
            req.transaction = db.upgrade = null;
            tx.run();
            if (tx.error) throw tx.error;
            catalog.set(name, staging);
            return db;
          }),
        0,
      );
      return req;
    },
  };
  Object.assign(globalThis, {
    indexedDB,
    IDBRequest,
    IDBDatabase,
    IDBObjectStore,
    IDBTransaction,
    localStorage: sessionStore(),
    structuredClone: (v) => cloneValue(v),
  });
