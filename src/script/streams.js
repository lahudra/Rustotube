  // Bounded default (non-BYOB) streams. Pull only on demand or to fill the
  // high-water mark, and wait for a slow destination before reading again.
  function deferred() {
    let resolve, reject;
    const promise = new Promise((r, j) => {
      resolve = r;
      reject = j;
    });
    return { promise, resolve, reject };
  }
  class ReadableStream {
    constructor(source = {}, strategy = {}) {
      if (source.type !== undefined) bad('NotSupportedError');
      this.source = source;
      this.queue = [];
      this.pending = [];
      this.closed = deferred();
      this.closed.promise.catch(() => {});
      const self = this,
        mark = Math.min(128, Math.max(0, strategy.highWaterMark ?? 1));
      this.controller = {
        get desiredSize() {
          return mark - self.queue.length;
        },
        enqueue(chunk) {
          if (self.done) throw TypeError();
          if (self.pending.length) self.pending.shift().resolve({ value: chunk, done: false });
          else {
            if (self.queue.length >= 256) bad('QuotaExceededError');
            self.queue.push(chunk);
          }
          self.pull();
        },
        close() {
          if (self.done) throw TypeError();
          self.done = true;
          self.flush();
        },
        error(e) {
          self.fail(e);
        },
      };
      Promise.resolve(source.start?.(this.controller)).then(
        () => {
          this.started = true;
          this.pull();
        },
        (e) => this.fail(e),
      );
    }
    get locked() {
      return !!this.reader;
    }
    pull() {
      if (
        !this.started ||
        this.done ||
        this.pulling ||
        !this.source.pull ||
        (!this.pending.length && this.controller.desiredSize <= 0)
      )
        return;
      this.pulling = true;
      const before = this.queue.length - this.pending.length;
      Promise.resolve()
        .then(() => this.source.pull(this.controller))
        .then(
          () => {
            this.pulling = false;
            if (before !== this.queue.length - this.pending.length) this.pull();
          },
          (e) => this.fail(e),
        );
    }
    flush() {
      if (this.done && !this.queue.length) {
        for (const p of this.pending.splice(0)) p.resolve({ done: true, value: undefined });
        this.closed.resolve();
      }
    }
    fail(e) {
      if (this.done) return;
      this.queue = [];
      this.done = this.failed = true;
      this.error = e;
      for (const p of this.pending.splice(0)) p.reject(e);
      this.closed.reject(e);
    }
    async read() {
      if (this.failed) throw this.error;
      if (this.queue.length) {
        const value = this.queue.shift();
        this.flush();
        this.pull();
        return { value, done: false };
      }
      if (this.done) return { done: true, value: undefined };
      if (this.pending.length >= 128) bad('QuotaExceededError');
      const p = deferred();
      this.pending.push(p);
      this.pull();
      return p.promise;
    }
    getReader(opts) {
      if (this.locked || opts?.mode) throw TypeError();
      const self = this;
      return (this.reader = {
        closed: self.closed.promise,
        async read() {
          if (self.reader !== this) throw TypeError();
          return self.read();
        },
        async cancel(reason) {
          if (self.reader !== this) throw TypeError();
          return self.stop(reason);
        },
        releaseLock() {
          if (self.reader === this) {
            if (self.pending.length) throw TypeError();
            self.reader = null;
          }
        },
      });
    }
    async stop(reason) {
      this.queue = [];
      this.done = true;
      this.flush();
      return this.source.cancel?.(reason);
    }
    async cancel(reason) {
      if (this.locked) throw TypeError();
      return this.stop(reason);
    }
    async *[Symbol.asyncIterator]() {
      const reader = this.getReader();
      try {
        for (;;) {
          const r = await reader.read();
          if (r.done) return;
          yield r.value;
        }
      } finally {
        if (!this.done) await reader.cancel();
        reader.releaseLock();
      }
    }
    async pipeTo(dest, opts = {}) {
      if (this.locked || dest.locked) throw TypeError();
      const r = this.getReader(),
        w = dest.getWriter();
      try {
        for (;;) {
          const chunk = await r.read();
          if (chunk.done) break;
          await w.write(chunk.value);
        }
        if (!opts.preventClose) await w.close();
      } catch (e) {
        if (!opts.preventAbort) await w.abort(e);
        if (!opts.preventCancel) await r.cancel(e);
        throw e;
      } finally {
        r.releaseLock();
        w.releaseLock();
      }
    }
  }
  class WritableStream {
    constructor(sink = {}, strategy = {}) {
      this.sink = sink;
      this.closed = deferred();
      this.closed.promise.catch(() => {});
      this.mark = strategy.highWaterMark ?? 1;
      this.count = 0;
      this.controller = { error: (e) => this.fail(e) };
      this.chain = Promise.resolve(sink.start?.(this.controller));
      this.chain.catch((e) => this.fail(e));
    }
    get locked() {
      return !!this.writer;
    }
    fail(e) {
      this.failed = true;
      this.closed.reject(e);
    }
    async send(chunk, close) {
      if (this.done || this.failed) throw TypeError();
      if (this.count >= 256) bad('QuotaExceededError');
      this.done = close;
      this.count++;
      const next = (this.chain = this.chain.then(() => {
        if (this.failed) throw TypeError();
        return close ? this.sink.close?.() : this.sink.write?.(chunk, this.controller);
      }));
      try {
        await next;
        if (close) this.closed.resolve();
      } catch (e) {
        this.fail(e);
        throw e;
      } finally {
        this.count--;
      }
    }
    async close() {
      if (this.locked) throw TypeError();
      return this.send(null, true);
    }
    async abort(e) {
      if (this.locked) throw TypeError();
      return this.stop(e);
    }
    async stop(e) {
      this.fail(e);
      return this.sink.abort?.(e);
    }
    getWriter() {
      if (this.locked) throw TypeError();
      const self = this;
      return (this.writer = {
        closed: self.closed.promise,
        get ready() {
          return self.count >= self.mark ? self.chain : Promise.resolve();
        },
        get desiredSize() {
          return self.mark - self.count;
        },
        async write(chunk) {
          if (self.writer !== this) throw TypeError();
          return self.send(chunk, false);
        },
        async close() {
          if (self.writer !== this) throw TypeError();
          return self.send(null, true);
        },
        async abort(e) {
          if (self.writer !== this) throw TypeError();
          return self.stop(e);
        },
        releaseLock() {
          if (self.writer === this) self.writer = null;
        },
      });
    }
  }
  Blob.prototype.stream = function () {
    const a = blobs.get(this);
    let i = 0;
    return new ReadableStream({
      pull(c) {
        if (i === a.length) return c.close();
        const part = a.slice(i, i + 16384);
        i += part.length;
        c.enqueue(part);
      },
    });
  };
  Object.defineProperty(Response.prototype, 'body', {
    get() {
      return (this._stream ??= this._blob.stream());
    },
  });
  Object.assign(globalThis, { ReadableStream, WritableStream });
