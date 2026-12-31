  const dayMS = 86400000,
    timeTypes = new Set(['time', 'date', 'week', 'month', 'datetime-local']);
  const numericTypes = new Set([...timeTypes, 'range', 'number']);
  function monday(y) {
    const d = new Date(`${String(y).padStart(4, '0')}-01-04T00:00Z`);
    return +d - ((d.getUTCDay() + 6) % 7) * dayMS;
  }
  function numberOf(type, v) {
    if (!v) return NaN;
    if (type === 'number' || type === 'range')
      return /^-?(?:\d+\.?\d*|\.\d+)(?:[Ee][+-]?\d+)?$/.test(v) && Number.isFinite(+v) ? +v : NaN;
    if (type === 'time')
      return /^(?:[01]\d|2[0-3]):[0-5]\d(?::[0-5]\d(?:\.\d{1,3})?)?$/.test(v)
        ? Date.parse('1970-01-01T' + v + 'Z')
        : NaN;
    if (type === 'datetime-local') {
      const parts = v.split(/[T ]/);
      return parts.length === 2 ? numberOf('date', parts[0]) + numberOf('time', parts[1]) : NaN;
    }
    const y = +v.slice(0, 4);
    if (!y || !/^\d{4}-/.test(v)) return NaN;
    if (type === 'month')
      return /^\d{4}-(0[1-9]|1[012])$/.test(v) ? (y - 1970) * 12 + Number(v.slice(5)) - 1 : NaN;
    if (type === 'week' && /^\d{4}-W\d\d$/.test(v)) {
      const w = +v.slice(6),
        n = monday(y) + (w - 1) * 7 * dayMS;
      return w > 0 && n < monday(y + 1) ? n : NaN;
    }
    if (type !== 'date' || !/^\d{4}-\d\d-\d\d$/.test(v)) return NaN;
    const n = Date.parse(v + 'T00:00Z');
    return Number.isFinite(n) && new Date(n).toISOString().startsWith(v) ? n : NaN;
  }
  function formatted(type, n) {
    if (!Number.isFinite(n)) return '';
    if (type === 'number' || type === 'range') return String(n);
    if (type === 'month') {
      const d = new Date(0);
      d.setUTCMonth(n);
      return Number.isFinite(+d) ? d.toISOString().slice(0, 7) : '';
    }
    const d = new Date(n);
    if (!Number.isFinite(+d)) return '';
    if (type === 'week') {
      const y = new Date(n + (3 - ((d.getUTCDay() + 6) % 7)) * dayMS).getUTCFullYear();
      return (
        String(y).padStart(4, '0') +
        '-W' +
        String(1 + Math.floor((n - monday(y)) / (7 * dayMS))).padStart(2, '0')
      );
    }
    const iso = d.toISOString(),
      time = iso
        .slice(11, -1)
        .replace(/0+$/, '')
        .replace(/\.$/, '')
        .replace(/^(\d\d:\d\d):00$/, '$1');
    return type === 'time' ? time : type === 'date' ? iso.slice(0, 10) : iso.slice(0, 11) + time;
  }
  function stepOf(el) {
    const type = el.type,
      seconds = type === 'time' || type === 'datetime-local';
    return (
      (+el.step > 0 ? +el.step : seconds ? 60 : 1) *
      (type === 'date' ? dayMS : type === 'week' ? 7 * dayMS : seconds ? 1000 : 1)
    );
  }
  function baseOf(el) {
    const min = numberOf(el.type, el.min);
    if (Number.isFinite(min)) return min;
    const base = numberOf(el.type, el.attrs.value);
    return Number.isFinite(base) ? base : el.type === 'week' ? -3 * dayMS : 0;
  }
  function cleaned(el, v) {
    const t = el.type;
    if (t === 'color') return /^#[\da-f]{6}$/i.test(v) ? v.toLowerCase() : '#000000';
    if (!numericTypes.has(t)) return v;
    const n = numberOf(t, v);
    if (t === 'range') {
      const lo = numberOf(t, el.min) || 0,
        hi = el.max !== '' && Number.isFinite(numberOf(t, el.max)) ? +el.max : 100;
      const step = stepOf(el),
        base = baseOf(el),
        val = Number.isFinite(n) ? n : (lo + hi) / 2;
      const clipped = Math.min(hi, Math.max(lo, val)),
        nearest = base + Math.round((clipped - base) / step) * step;
      return String(Math.max(lo, el.step === 'any' ? clipped : nearest > hi ? nearest - step : nearest));
    }
    return Number.isFinite(n) ? (t === 'datetime-local' ? formatted(t, n) : v) : '';
  }
  Object.defineProperties(HTMLInputElement.prototype, {
    valueAsNumber: {
      get() {
        return numberOf(this.type, this.value);
      },
      set(n) {
        if (!numericTypes.has(this.type)) bad('InvalidStateError');
        this.value = formatted(this.type, +n);
      },
    },
    valueAsDate: {
      get() {
        if (!timeTypes.has(this.type) || this.type === 'datetime-local' || !this.value) return null;
        return new Date(this.type === 'month' ? this.value + '-01T00:00Z' : this.valueAsNumber);
      },
      set(d) {
        if (!timeTypes.has(this.type) || this.type === 'datetime-local') bad('InvalidStateError');
        if (d != null && !(d instanceof Date)) throw TypeError();
        this.value =
          d && Number.isFinite(+d)
            ? this.type === 'month'
              ? d.toISOString().slice(0, 7)
              : formatted(this.type, +d)
            : '';
      },
    },
  });
  HTMLInputElement.prototype.indeterminate = false;
  HTMLInputElement.prototype.stepUp = function (n = 1) {
    if (this.step === 'any' || !numericTypes.has(this.type)) bad('InvalidStateError');
    const step = stepOf(this),
      low = numberOf(this.type, this.min),
      high = numberOf(this.type, this.max);
    let v = (this.valueAsNumber || 0) + step * Math.trunc(n);
    if (v < low) v = low;
    if (v > high) v = high;
    this.valueAsNumber = +v.toPrecision(15);
  };
  for (const proto of [HTMLInputElement.prototype, HTMLTextAreaElement.prototype]) {
    Object.assign(proto, {
      select() {
        this.setSelectionRange(0, this.value.length);
      },
      setSelectionRange(a, b, dir) {
        const len = this.value.length;
        this._end = Math.min(len, Math.max(0, b));
        this._start = Math.min(this._end, Math.max(0, a));
        this._direction = ['forward', 'backward'].includes(dir) ? dir : 'none';
        this.dispatchEvent(new Event('select', { bubbles: true }));
      },
      setRangeText(s, a = this.selectionStart, b = this.selectionEnd, mode = 'preserve') {
        if (a > b) bad('IndexSizeError');
        s = String(s);
        const i = this.selectionStart,
          j = this.selectionEnd,
          delta = s.length - (b - a);
        this.value = this.value.slice(0, a) + s + this.value.slice(b);
        this.setSelectionRange(
          mode === 'start'
            ? a
            : mode === 'end'
              ? a + s.length
              : mode === 'select'
                ? a
                : i > b
                  ? i + delta
                  : Math.min(i, a),
          mode === 'start'
            ? a
            : mode === 'end' || mode === 'select'
              ? a + s.length
              : j > b
                ? j + delta
                : j > a
                  ? a + s.length
                  : j,
        );
      },
    });
    Object.defineProperties(proto, {
      selectionStart: {
        get() {
          return Math.min(this._start ?? 0, this.value.length);
        },
        set(v) {
          this.setSelectionRange(v, Math.max(v, this.selectionEnd), this.selectionDirection);
        },
      },
      selectionEnd: {
        get() {
          return Math.min(this._end ?? 0, this.value.length);
        },
        set(v) {
          this.setSelectionRange(this.selectionStart, v, this.selectionDirection);
        },
      },
      selectionDirection: {
        get() {
          return this._direction || 'none';
        },
        set(d) {
          this.setSelectionRange(this.selectionStart, this.selectionEnd, d);
        },
      },
    });
  }
