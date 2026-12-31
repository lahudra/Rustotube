  // Bounded software raster. Pixel storage is allocated on the first operation.
  const surfaces = new WeakMap();
  let serial = 0;
  const reaper =
    typeof FinalizationRegistry === 'function'
      ? new FinalizationRegistry((id) => raster(id, 0, 0, 'release'))
      : null;
  function surface(el, cmd) {
    let id = surfaces.get(el);
    if (!id) {
      surfaces.set(el, (id = ++serial));
      reaper?.register(el, id);
    }
    const result = raster(id, el.width, el.height, typeof cmd === 'string' ? cmd : JSON.stringify(cmd));
    if (result == null) bad('NotSupportedError');
    return result;
  }
  class Path2D {
    constructor(path = '') {
      this.d = path instanceof Path2D ? path.d : String(path);
    }
    addPath(p) {
      this.d += ' ' + p.d;
    }
    op(letter, ...nums) {
      if (this.d.length >= 32768) bad('QuotaExceededError');
      if (nums.every(Number.isFinite)) this.d += letter + nums.join(' ');
    }
    moveTo(...p) {
      this.op('M', ...p);
    }
    lineTo(...p) {
      this.op(this.d ? 'L' : 'M', ...p);
    }
    closePath() {
      if (this.d) this.op('Z');
    }
    bezierCurveTo(...p) {
      if (!this.d) this.moveTo(p[0], p[1]);
      this.op('C', ...p);
    }
    quadraticCurveTo(...p) {
      if (!this.d) this.moveTo(p[0], p[1]);
      this.op('Q', ...p);
    }
    rect(x, y, w, h) {
      this.moveTo(x, y);
      this.lineTo(x + w, y);
      this.lineTo(x + w, y + h);
      this.lineTo(x, y + h);
      this.closePath();
    }
    arc(x, y, r, a, b, ccw) {
      this.ellipse(x, y, r, r, 0, a, b, ccw);
    }
    ellipse(x, y, rx, ry, angle, a, b, ccw = false) {
      if (rx < 0 || ry < 0) bad('IndexSizeError');
      const tau = 2 * Math.PI,
        dir = ccw ? -1 : 1,
        span = (b - a) * dir;
      const delta = dir * (span >= tau ? tau : ((span % tau) + tau) % tau),
        steps = Math.ceil(Math.abs(delta) * 16);
      const c = Math.cos(angle),
        s = Math.sin(angle);
      for (let i = 0; i <= steps; i++) {
        const t = a + (delta * i) / (steps || 1),
          u = rx * Math.cos(t),
          v = ry * Math.sin(t);
        this.lineTo(x + c * u - s * v, y + s * u + c * v);
      }
    }
  }
  class ImageData {
    constructor(data, w, h) {
      if (typeof data === 'number') {
        h = w;
        w = data;
        data = null;
      }
      if (data) h ??= data.length / 4 / w;
      if (!Number.isInteger(w) || !Number.isInteger(h) || w <= 0 || h <= 0 || w * h > 65536)
        bad('IndexSizeError');
      if (data && (!(data instanceof Uint8ClampedArray) || data.length !== 4 * w * h)) throw TypeError();
      this.data = data ?? new Uint8ClampedArray(w * h * 4);
      this.width = w;
      this.height = h;
      this.colorSpace = 'srgb';
    }
  }
  const identity = [1, 0, 0, 1, 0, 0];
  class CanvasRenderingContext2D {
    constructor(canvas) {
      this.canvas = canvas;
      this.reset();
    }
    reset() {
      if (surfaces.has(this.canvas)) surface(this.canvas, 'release');
      this.beginPath();
      this.stack = [];
      this.state = {
        fillStyle: '#000',
        strokeStyle: '#000',
        lineWidth: 1,
        globalAlpha: 1,
        globalCompositeOperation: 'source-over',
        dash: [],
        lineDashOffset: 0,
        matrix: identity,
      };
    }
    save() {
      if (this.stack.length < 64) this.stack.push({ ...this.state });
    }
    restore() {
      if (this.stack.length) this.state = this.stack.pop();
    }
    beginPath() {
      this.path = new Path2D();
    }
    paint(op, path) {
      if (!path.d || !this.canvas.width || !this.canvas.height) return;
      const style = op === 'stroke' ? this.strokeStyle : this.fillStyle;
      surface(this.canvas, [
        op,
        path.d,
        style,
        this.globalAlpha,
        op === 'clear' ? 'clear' : this.globalCompositeOperation,
        this.state.matrix,
        this.lineWidth,
        this.state.dash,
        this.lineDashOffset,
      ]);
      changed = true;
    }
    fill(p, rule) {
      this.paint(
        (typeof p === 'string' ? p : rule) === 'evenodd' ? 'evenodd' : 'fill',
        p instanceof Path2D ? p : this.path,
      );
    }
    stroke(p = this.path) {
      this.paint('stroke', p);
    }
    setLineDash(list) {
      const a = Array.from(list, Number);
      if (a.length <= 32 && a.every((n) => Number.isFinite(n) && n >= 0))
        this.state.dash = a.length % 2 ? a.concat(a) : a;
    }
    getLineDash() {
      return this.state.dash.slice();
    }
    drawFocusIfNeeded(p, el) {
      if ((el ?? p) === doc.activeElement) {
        this.save();
        this.strokeStyle = '#186ffa';
        this.setLineDash([2, 2]);
        this.stroke(el ? p : this.path);
        this.restore();
      }
    }
    setTransform(a = 1, b = 0, c = 0, d = 1, e = 0, f = 0) {
      this.state.matrix = [a, b, c, d, e, f];
    }
    resetTransform() {
      this.state.matrix = identity;
    }
    transform(a, b, c, d, e, f) {
      const [i, j, k, l, x, y] = this.state.matrix;
      this.setTransform(
        i * a + k * b,
        j * a + l * b,
        i * c + k * d,
        j * c + l * d,
        x + i * e + k * f,
        y + j * e + l * f,
      );
    }
    scale(x, y) {
      this.transform(x, 0, 0, y, 0, 0);
    }
    translate(x, y) {
      this.transform(1, 0, 0, 1, x, y);
    }
    rotate(t) {
      const c = Math.cos(t),
        s = Math.sin(t);
      this.transform(c, s, -s, c, 0, 0);
    }
    createImageData(w, h) {
      return w instanceof ImageData ? new ImageData(w.width, w.height) : new ImageData(w, h);
    }
    getImageData(x, y, w, h) {
      const img = new ImageData(w, h),
        s = atob(surface(this.canvas, ['get', Math.trunc(x), Math.trunc(y), w, h]));
      for (let i = 0; i < s.length; i++) img.data[i] = s.charCodeAt(i);
      return img;
    }
    putImageData(img, x, y) {
      surface(this.canvas, [
        'put',
        Math.trunc(x),
        Math.trunc(y),
        img.width,
        img.height,
        btoa(binaryString(img.data)),
      ]);
      changed = true;
    }
  }
  for (const k of [
    'fillStyle',
    'strokeStyle',
    'globalAlpha',
    'globalCompositeOperation',
    'lineWidth',
    'lineDashOffset',
  ])
    Object.defineProperty(CanvasRenderingContext2D.prototype, k, {
      get() {
        return this.state[k];
      },
      set(v) {
        this.state[k] = v;
      },
    });
  for (const name of [
    'rect',
    'arc',
    'ellipse',
    'moveTo',
    'lineTo',
    'closePath',
    'bezierCurveTo',
    'quadraticCurveTo',
  ])
    CanvasRenderingContext2D.prototype[name] = function (...args) {
      this.path[name](...args);
    };
  for (const op of ['fill', 'stroke', 'clear'])
    CanvasRenderingContext2D.prototype[op + 'Rect'] = function (...args) {
      const p = new Path2D();
      p.rect(...args);
      this.paint(op, p);
    };
  class OffscreenCanvas {
    constructor(w, h) {
      this.width = w;
      this.height = h;
    }
    async convertToBlob() {
      return pngBlob(this);
    }
  }
  function pngBlob(el) {
    return new Blob([Uint8Array.from(atob(surface(el, 'png')), (s) => s.charCodeAt(0))], {
      type: 'image/png',
    });
  }
  for (const proto of [OffscreenCanvas.prototype, HTMLCanvasElement.prototype]) {
    proto.getContext = function (type) {
      return type === '2d' ? (this._context ??= new CanvasRenderingContext2D(this)) : null;
    };
    for (const [key, base] of [
      ['width', 300],
      ['height', 150],
    ])
      Object.defineProperty(proto, key, {
        get() {
          const v = this instanceof OffscreenCanvas ? this['_' + key] : this.attrs[key];
          return /^\d+$/.test(v) ? Number(v) : base;
        },
        set(v) {
          if (this instanceof OffscreenCanvas) this['_' + key] = v >>> 0;
          else this.setAttribute(key, v >>> 0);
          this._context?.reset();
        },
      });
  }
  HTMLCanvasElement.prototype.toDataURL = function () {
    try {
      return 'data:image/png;base64,' + surface(this, 'png');
    } catch {
      return 'data:,';
    }
  };
  HTMLCanvasElement.prototype.toBlob = function (fn) {
    let blob = null;
    try {
      blob = pngBlob(this);
    } catch {}
    setTimeout(() => fn(blob), 0);
  };
  Object.assign(globalThis, { Path2D, ImageData, CanvasRenderingContext2D, OffscreenCanvas });
