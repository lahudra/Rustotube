  // Observe explicit CSS boxes on DOM changes only. The worker deliberately
  // has no pointer to the native window or its layout tree.
  const boxObservers = new Set();
  let boxTask = 0;
  function boxesChanged() {
    if (!boxObservers.size || boxTask) return;
    boxTask = setTimeout(() => {
      boxTask = 0;
      for (const obs of boxObservers) {
        const entries = obs.sample();
        if (entries.length)
          try {
            obs.callback(entries, obs);
          } catch {}
      }
    }, 0);
  }
  class ResizeObserver {
    constructor(fn) {
      if (typeof fn !== 'function') throw TypeError();
      this.callback = fn;
      this.targets = new Map();
    }
    observe(el) {
      if (!(el instanceof Element)) throw TypeError();
      if (boxObservers.size >= 32 || this.targets.size >= 128) bad('QuotaExceededError');
      this.targets.set(el, null);
      boxObservers.add(this);
      boxesChanged();
    }
    unobserve(el) {
      this.targets.delete(el);
      if (!this.targets.size) this.disconnect();
    }
    disconnect() {
      boxObservers.delete(this);
      this.targets.clear();
    }
    sample() {
      const entries = [];
      for (const [target, last] of this.targets) {
        const r = target.getBoundingClientRect(),
          key = r.width + ':' + r.height;
        if (last !== key) {
          const size = [{ inlineSize: r.width, blockSize: r.height }];
          entries.push({ target, contentRect: r, contentBoxSize: size, borderBoxSize: size });
          this.targets.set(target, key);
        }
      }
      return entries;
    }
  }
  class IntersectionObserver extends ResizeObserver {
    constructor(fn, opts = {}) {
      super(fn);
      this.root = opts.root ?? null;
      this.thresholds = [].concat(opts.threshold ?? 0).sort((a, b) => a - b);
      if (this.thresholds.some((v) => !(v >= 0 && v <= 1))) throw RangeError();
    }
    takeRecords() {
      return this.sample();
    }
    sample() {
      const rootBounds = this.root?.getBoundingClientRect() ?? {
        left: 0,
        top: 0,
        right: innerWidth,
        bottom: innerHeight,
        width: innerWidth,
        height: innerHeight,
      };
      const entries = [];
      for (const [target, last] of this.targets) {
        const r = target.getBoundingClientRect(),
          left = Math.max(rootBounds.left, r.left),
          top = Math.max(rootBounds.top, r.top);
        const width = Math.max(0, Math.min(rootBounds.right, r.right) - left),
          height = Math.max(0, Math.min(rootBounds.bottom, r.bottom) - top);
        const isIntersecting =
          target.isConnected && (!this.root || this.root.contains(target)) && width * height > 0;
        const ratio = isIntersecting ? (width * height) / (r.width * r.height) : 0,
          key = (isIntersecting ? 'in' : 'out') + this.thresholds.filter((t) => t <= ratio).length;
        if (key !== last) {
          entries.push({
            target,
            time: now(),
            rootBounds,
            boundingClientRect: r,
            isIntersecting,
            intersectionRatio: ratio,
            intersectionRect: {
              x: left,
              y: top,
              left,
              top,
              width,
              height,
              right: left + width,
              bottom: top + height,
            },
          });
          this.targets.set(target, key);
        }
      }
      return entries;
    }
  }
  const timingEntries = [],
    listeners = new Set();
  function entryList(items) {
    return {
      getEntries: () => items.slice(),
      getEntriesByName: (n, t) => items.filter((e) => e.name === n && (!t || e.entryType === t)),
      getEntriesByType: (t) => items.filter((e) => e.entryType === t),
    };
  }
  class PerformanceObserver {
    constructor(fn) {
      this.callback = fn;
      this.queue = [];
    }
    observe(opts) {
      if (listeners.size >= 32) bad('QuotaExceededError');
      this.types = opts.entryTypes ?? [opts.type];
      listeners.add(this);
      if (opts.buffered) for (const e of timingEntries) this.push(e);
    }
    push(entry) {
      if (!this.types.includes(entry.entryType) || this.queue.length >= 128) return;
      if (!this.queue.length)
        queueMicrotask(() => {
          if (this.queue.length) this.callback(entryList(this.takeRecords()), this);
        });
      this.queue.push(entry);
    }
    takeRecords() {
      return this.queue.splice(0);
    }
    disconnect() {
      listeners.delete(this);
      this.queue = [];
    }
  }
  PerformanceObserver.supportedEntryTypes = ['mark', 'measure'];
  function timing(name, entryType, startTime, duration, detail) {
    const entry = Object.freeze({ name: String(name), entryType, startTime, duration, detail });
    if (timingEntries.length >= 128) timingEntries.shift();
    timingEntries.push(entry);
    for (const o of listeners) o.push(entry);
    return entry;
  }
  function markTime(v) {
    if (typeof v === 'number') return v;
    const entry = timingEntries.findLast((e) => e.entryType === 'mark' && e.name === v);
    if (!entry) bad('SyntaxError');
    return entry.startTime;
  }
  function dropMarks(type, name) {
    for (let i = timingEntries.length - 1; i >= 0; i--)
      if (timingEntries[i].entryType === type && (name === undefined || name === timingEntries[i].name))
        timingEntries.splice(i, 1);
  }
  Object.assign(performance, entryList(timingEntries), {
    mark: (name, o = {}) => timing(name, 'mark', o.startTime ?? now(), 0, o.detail),
    clearMarks: (n) => dropMarks('mark', n),
    clearMeasures: (n) => dropMarks('measure', n),
    measure(name, a = 0, b = now()) {
      const opts = typeof a === 'object' ? a : null;
      const start = markTime(opts ? (opts.start ?? 0) : a);
      return timing(name, 'measure', start, opts?.duration ?? markTime(opts?.end ?? b) - start, opts?.detail);
    },
  });
  // Linear interpolation of matching numeric units. Other values change
  // discretely. No setInterval: paused/finished animations schedule no work.
  const activeAnimations = new Set();
  function interpolate(a, b, t) {
    const re = /^(-?[\d.]+)([a-z%]*)$/i,
      x = re.exec(a),
      y = re.exec(b);
    if (!x || !y || x[2] !== y[2]) return t < 0.5 ? a : b;
    return +x[1] + (y[1] - x[1]) * t + x[2];
  }
  class Animation {
    constructor(el, frames, opts) {
      this.el = el;
      this.duration = Math.max(0, Number(opts.duration) || 0);
      this.delay = Number(opts.delay) || 0;
      this.fill = opts.fill ?? 'none';
      this.direction = opts.direction;
      this.iterations = Math.max(0, Number(opts.iterations ?? 1));
      this.playState = 'idle';
      this.currentTime = 0;
      this.values = new Map();
      const ignore = ['offset', 'easing', 'composite'];
      if (Array.isArray(frames)) {
        for (const frame of frames)
          for (const [k, v] of Object.entries(frame))
            if (!ignore.includes(k)) {
              if (!this.values.has(k)) this.values.set(k, []);
              this.values.get(k).push(v);
            }
      } else
        for (const [k, v] of Object.entries(frames))
          if (!ignore.includes(k)) this.values.set(k, [].concat(v));
      this.saved = new Map();
      for (const [k, v] of this.values) {
        this.saved.set(k, el.style[k]);
        if (v.length === 1) v.unshift(getComputedStyle(el)[k] || el.style[k]);
      }
      this.ready = Promise.resolve(this);
      this.completion = deferred();
      this.finished = this.completion.promise;
      this.finished.catch(() => {});
    }
    apply(t) {
      for (const [k, v] of this.values) {
        if (!v.length) continue;
        const pos = t * (v.length - 1),
          i = Math.floor(pos);
        this.el.style[k] = interpolate(v[i], v[i + 1] ?? v[i], pos - i);
      }
    }
    restore() {
      for (const [k, v] of this.saved)
        if (v) this.el.style[k] = v;
        else this.el.style.removeProperty(kebab(k));
    }
    play() {
      if (this.playState === 'running') return;
      if (activeAnimations.size >= 32) bad('QuotaExceededError');
      activeAnimations.add(this);
      this.playState = 'running';
      this.startTime = now() - this.currentTime;
      this.tick();
    }
    tick() {
      if (this.playState !== 'running') return;
      this.currentTime = now() - this.startTime;
      const t = this.currentTime - this.delay;
      if (!this.duration || t >= this.duration * this.iterations) {
        this.finish();
        return;
      }
      if (t >= 0) {
        let ratio = (t % this.duration) / this.duration;
        if (
          this.direction === 'reverse' ||
          (this.direction === 'alternate' && Math.floor(t / this.duration) % 2)
        )
          ratio = 1 - ratio;
        this.apply(ratio);
      }
      this.timer = requestAnimationFrame(() => this.tick());
    }
    pause() {
      this.playState = 'paused';
      cancelAnimationFrame(this.timer);
    }
    cancel() {
      this.pause();
      activeAnimations.delete(this);
      this.restore();
      this.playState = 'idle';
      this.currentTime = 0;
      this.completion.reject(new DOMException('Cancelled', 'AbortError'));
      this.dispatchEvent(new Event('cancel'));
    }
    finish() {
      this.pause();
      activeAnimations.delete(this);
      this.currentTime = this.delay + this.duration * this.iterations;
      if (this.fill === 'forwards' || this.fill === 'both')
        this.apply(
          this.direction === 'reverse' || (this.direction === 'alternate' && this.iterations % 2 === 0)
            ? 0
            : 1,
        );
      else this.restore();
      this.playState = 'finished';
      this.completion.resolve(this);
      this.dispatchEvent(new Event('finish'));
    }
  }
  Object.assign(Animation.prototype, eventMethods);
  Element.prototype.animate = function (frames, opts = {}) {
    const a = new Animation(this, frames, typeof opts === 'number' ? { duration: opts } : opts);
    a.play();
    return a;
  };
  Element.prototype.getAnimations = function () {
    return [...activeAnimations].filter(
      (a) => a.el === this || (this.nodeType === 9 && a.el.ownerDocument === this),
    );
  };
  Object.assign(globalThis, { ResizeObserver, IntersectionObserver, PerformanceObserver, Animation });
