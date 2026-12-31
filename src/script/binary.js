  // All bytes and object URLs are scoped to this page, never to a native file.
  class TextEncoder {
    get encoding() {
      return 'utf-8';
    }
    encode(s = '') {
      s = String(s);
      const bytes = new Uint8Array(3 * s.length);
      return bytes.slice(0, this.encodeInto(s, bytes).written);
    }
    encodeInto(value, out) {
      if (!(out instanceof Uint8Array)) throw TypeError();
      let read = 0,
        written = 0;
      for (const ch of String(value)) {
        let c = ch.codePointAt(0);
        if (c >= 0xd800 && c <= 0xdfff) c = 0xfffd;
        const len = c < 128 ? 1 : c < 2048 ? 2 : c < 65536 ? 3 : 4;
        if (written + len > out.length) break;
        if (len === 1) out[written++] = c;
        else {
          out[written++] = [0, 0, 192, 224, 240][len] | (c >> (6 * (len - 1)));
          for (let k = len - 2; k >= 0; k--) out[written++] = 128 | ((c >> (6 * k)) & 63);
        }
        read += ch.length;
      }
      return { read, written };
    }
  }
  function bytesOf(data) {
    if (data instanceof ArrayBuffer) return new Uint8Array(data);
    if (ArrayBuffer.isView(data)) return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
    throw TypeError();
  }
  class TextDecoder {
    constructor(label = 'utf-8', opts = {}) {
      if (!/^utf-?8$/i.test(String(label).trim())) throw RangeError();
      this.encoding = 'utf-8';
      this.fatal = !!opts.fatal;
      this.ignoreBOM = !!opts.ignoreBOM;
      this.reset();
    }
    reset() {
      this.first = true;
      this.left = 0;
      this.lo = 128;
      this.hi = 191;
    }
    decode(input = new ArrayBuffer(0), opts = {}) {
      let out = '';
      const emit = (n) => {
        if (!this.first || this.ignoreBOM || n !== 0xfeff) out += String.fromCodePoint(n);
        this.first = false;
      };
      const fail = () => {
        if (this.fatal) {
          this.reset();
          throw TypeError('Invalid UTF-8');
        }
        emit(65533);
      };
      for (const c of bytesOf(input)) {
        if (this.left) {
          const ok = c >= this.lo && c <= this.hi;
          this.lo = 128;
          this.hi = 191;
          if (ok) {
            this.cp = this.cp * 64 + c - 128;
            if (!--this.left) emit(this.cp);
            continue;
          }
          this.left = 0;
          fail();
        }
        if (c < 128) emit(c);
        else if (c < 194 || c > 244) fail();
        else {
          this.left = c < 224 ? 1 : c < 240 ? 2 : 3;
          this.cp = c & (63 >> this.left);
          if (c === 224) this.lo = 160;
          if (c === 237) this.hi = 159;
          if (c === 240) this.lo = 144;
          if (c === 244) this.hi = 143;
        }
      }
      if (!opts.stream) {
        if (this.left) fail();
        this.reset();
      }
      return out;
    }
  }
  const blobs = new WeakMap(),
    urls = new Map();
  let blobId = 0;
  class Blob {
    constructor(parts = [], opts = {}) {
      const type = String(opts.type ?? '');
      this.type = /^[\x20-\x7e]*$/.test(type) ? type.toLowerCase() : '';
      const arrays = [];
      let n = 0;
      for (const p of parts) {
        const a =
          blobs.get(p) ??
          (ArrayBuffer.isView(p) || p instanceof ArrayBuffer
            ? bytesOf(p)
            : new TextEncoder().encode(String(p)));
        if ((n += a.length) > 2 ** 21) bad('QuotaExceededError');
        arrays.push(a);
      }
      const data = new Uint8Array(n);
      let offset = 0;
      for (const a of arrays) {
        data.set(a, offset);
        offset += a.length;
      }
      blobs.set(this, data);
    }
    get size() {
      return blobs.get(this).length;
    }
    slice(a, b, type = '') {
      return new Blob([blobs.get(this).subarray(a, b)], { type });
    }
    async text() {
      return new TextDecoder().decode(blobs.get(this));
    }
    async bytes() {
      return blobs.get(this).slice();
    }
    async arrayBuffer() {
      return blobs.get(this).slice().buffer;
    }
  }
  class File extends Blob {
    constructor(parts, name, opts = {}) {
      super(parts, opts);
      this.name = String(name);
      this.lastModified = Number(opts.lastModified ?? Date.now());
    }
  }
  class FileList extends Array {
    item(i) {
      return this[i] ?? null;
    }
  }
  Object.defineProperty(HTMLInputElement.prototype, 'files', {
    get() {
      return this.type === 'file' ? (this._files ??= new FileList()) : null;
    },
  });
  function binaryString(data) {
    let s = '';
    for (let i = 0; i < data.length; i += 2048) s += String.fromCharCode(...data.subarray(i, i + 2048));
    return s;
  }
  class FileReader {
    constructor() {
      this.readyState = 0;
      this.error = this.result = null;
    }
    readAsArrayBuffer(b) {
      this.read(b, (a) => a.slice().buffer);
    }
    readAsText(b, label) {
      this.read(b, (a) => new TextDecoder(label).decode(a));
    }
    readAsBinaryString(b) {
      this.read(b, binaryString);
    }
    readAsDataURL(b) {
      this.read(
        b,
        (a) => 'data:' + (b.type || 'application/octet-stream') + ';base64,' + btoa(binaryString(a)),
      );
    }
    read(blob, fn) {
      if (this.readyState === 1) bad('InvalidStateError');
      if (!blobs.has(blob)) throw TypeError();
      this.readyState = 1;
      this.result = this.error = null;
      this.id = setTimeout(() => {
        this.dispatchEvent(new Event('loadstart'));
        if (this.readyState !== 1) return;
        try {
          this.result = fn(blobs.get(blob));
        } catch (e) {
          this.error = e;
        }
        this.readyState = 2;
        this.dispatchEvent(new Event(this.error ? 'error' : 'load'));
        this.dispatchEvent(new Event('loadend'));
      }, 0);
    }
    abort() {
      this.result = null;
      if (this.readyState !== 1) return;
      clearTimeout(this.id);
      this.readyState = 2;
      this.dispatchEvent(new Event('abort'));
      this.dispatchEvent(new Event('loadend'));
    }
  }
  Object.assign(FileReader.prototype, eventMethods, { EMPTY: 0, LOADING: 1, DONE: 2 });
  class URL {
    constructor(value, base) {
      this.parse(String(value), base == null ? null : new URL(base));
    }
    parse(value, base) {
      const m = /^(?:([a-z][\w+.\-]*:))?(?:\/\/([^/?#]*))?([^?#]*)(\?[^#]*)?(#.*)?$/i.exec(
        value.trim().replace(/[\t\n\r]/g, ''),
      );
      const protocol = m?.[1]?.toLowerCase() || base?.protocol;
      if (!protocol) throw TypeError('Invalid URL');
      const relative = !m[1] && m[2] === undefined,
        authority = relative ? base.host : m[2];
      this.protocol = protocol;
      this.hash = m[5] || '';
      this.search = m[4] ?? (relative && !m[3] ? base.search : '');
      this.username = this.password = this.hostname = this.port = '';
      this.opaque = authority === undefined;
      if (!this.opaque) {
        const parts = /^(?:(?:([^:@]*)(?::([^@]*))?)@)?(\[[\da-f:]+\]|[^\s:@\\]+)(?::(\d*))?$/i.exec(
          authority,
        );
        if (!parts || +parts[4] > 65535) throw TypeError('Invalid host');
        this.username = relative ? base.username : parts[1] || '';
        this.password = relative ? base.password : parts[2] || '';
        this.hostname = parts[3].toLowerCase();
        this.port = parts[4] || '';
        if ((protocol === 'http:' && this.port === '80') || (protocol === 'https:' && this.port === '443'))
          this.port = '';
      } else if (/^https?:$/.test(protocol)) throw TypeError();
      let path = m[3];
      if (relative && !path) path = base.pathname;
      else if (relative && !path.startsWith('/'))
        path = base.pathname.slice(0, base.pathname.lastIndexOf('/') + 1) + path;
      if (!this.opaque) {
        const parts = [];
        for (const s of path.split('/').slice(1)) {
          if (s === '..') parts.pop();
          else if (s !== '.') parts.push(s);
        }
        if (/\/\.{1,2}$/.test(path)) parts.push('');
        path = '/' + parts.join('/');
      }
      this.pathname = path.replaceAll(' ', '%20');
    }
    get host() {
      return this.hostname + (this.port ? ':' + this.port : '');
    }
    get origin() {
      return /^(https?|wss?|ftp):$/.test(this.protocol) ? this.protocol + '//' + this.host : 'null';
    }
    get search() {
      return this.params?.dirty ? (this.params.size ? '?' + this.params : '') : this.query;
    }
    set search(s) {
      this.query = s && !s.startsWith('?') ? '?' + s : s;
      this.params = new URLSearchParams(this.query);
      this.params.dirty = false;
    }
    get searchParams() {
      return this.params;
    }
    get href() {
      const creds =
        this.username || this.password
          ? this.username + (this.password ? ':' + this.password : '') + '@'
          : '';
      return (
        this.protocol +
        (this.opaque ? '' : '//' + creds + this.host) +
        this.pathname +
        this.search +
        this.hash
      );
    }
    set href(s) {
      this.parse(String(s), null);
    }
    toString() {
      return this.href;
    }
    toJSON() {
      return this.href;
    }
    static canParse(s, base) {
      try {
        new URL(s, base);
        return true;
      } catch {
        return false;
      }
    }
    static createObjectURL(b) {
      if (!blobs.has(b)) throw TypeError();
      if (urls.size >= 64) bad('QuotaExceededError');
      const id = 'blob:' + origin + '/' + ++blobId;
      urls.set(id, b);
      return id;
    }
    static revokeObjectURL(id) {
      urls.delete(String(id));
    }
  }
  class Response {
    constructor(blob) {
      this._blob = blob;
      this.status = 200;
      this.ok = true;
      this.bodyUsed = false;
    }
    async blob() {
      if (this.bodyUsed) throw TypeError();
      this.bodyUsed = true;
      return this._blob;
    }
    async text() {
      return (await this.blob()).text();
    }
    async arrayBuffer() {
      return (await this.blob()).arrayBuffer();
    }
    async json() {
      return JSON.parse(await this.text());
    }
    clone() {
      if (this.bodyUsed) throw TypeError();
      return new Response(this._blob);
    }
  }
  Object.assign(globalThis, { Blob, File, FileReader, FileList, URL, TextEncoder, TextDecoder, Response });
