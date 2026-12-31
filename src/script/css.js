  const blockTags = new Set(
    'address article aside blockquote body details dialog div dl fieldset figcaption figure footer form h1 h2 h3 h4 h5 h6 header hgroup hr html main menu nav ol p pre section summary ul'.split(
      ' ',
    ),
  );
  const compiled = new Map();
  const unquoteCSS = (s) =>
    s.replace(/\\([\da-f]{1,6}\s?|.)/gi, (_, c) =>
      /^[\da-f]/i.test(c) ? String.fromCodePoint(Math.min(0x10ffff, parseInt(c, 16))) : c,
    );
  function nth(expr, i) {
    expr = expr.toLowerCase().replace(/\s/g, '');
    if (expr === 'odd' || expr === 'even') return i % 2 === (expr === 'odd' ? 1 : 0);
    const m = /^([+-]?)(\d*)n([+-]\d+)?$/.exec(expr);
    if (!m) return i === Number(expr);
    const a = (m[1] === '-' ? -1 : 1) * Number(m[2] || 1),
      b = +(m[3] || 0);
    return !a ? i === b : Number.isInteger((i - b) / a) && (i - b) / a >= 0;
  }
  function pseudo(el, name, arg) {
    if (name === 'root') return el.parentNode?.nodeType === 9;
    if (name === 'empty')
      return !el.childNodes.some((n) => n.nodeType === 1 || (n.nodeType === 3 && n.data.length));
    if (name === 'not' || name === 'is' || name === 'where')
      return arg.split(',').some((s) => matches(el, s.trim())) !== (name === 'not');
    if (name === 'lang') {
      const lang = el.closest('[lang]')?.attrs.lang?.toLowerCase();
      return lang === arg.toLowerCase() || lang?.startsWith(arg.toLowerCase() + '-');
    }
    if (/^(first|last|only|nth|nth-last)-(child|of-type)$/.test(name)) {
      let group = el.parentNode?.children || [el];
      if (name.endsWith('type'))
        group = group.filter((n) => n.localName === el.localName && n.namespaceURI === el.namespaceURI);
      if (name.startsWith('only')) return group.length === 1;
      const i = group.indexOf(el),
        pos = name.includes('last') ? group.length - i : i + 1;
      return name.startsWith('nth') ? nth(arg, pos) : pos === 1;
    }
    if (name === 'focus') return el.ownerDocument.activeElement === el;
    if (name === 'link') return ['a', 'area'].includes(el.localName) && el.hasAttribute('href');
    if (name === 'checked')
      return el.localName === 'option'
        ? el.selected
        : el.localName === 'input' && ['checkbox', 'radio'].includes(el.type) && el.checked;
    const field = ['input', 'textarea', 'select', 'button', 'fieldset', 'option', 'optgroup'].includes(
      el.localName,
    );
    if (name === 'enabled' || name === 'disabled') return field && el.disabled === (name === 'disabled');
    if (name === 'read-only' || name === 'read-write')
      return (
        ((['textarea', 'input'].includes(el.localName) && !el.readOnly && !el.disabled) ||
          !!el.isContentEditable) ===
        (name === 'read-write')
      );
    if (!field) return false;
    if (name === 'required' || name === 'optional') return el.required === (name === 'required');
    if (name === 'valid' || name === 'invalid')
      return el.willValidate && el.validity.valid === (name === 'valid');
    if (name === 'in-range' || name === 'out-of-range')
      return (
        el.valueAsNumber === el.valueAsNumber &&
        (el.validity.rangeOverflow || el.validity.rangeUnderflow) === (name === 'out-of-range')
      );
    return false;
  }
  function attrCheck(e, k, op, v) {
    let s = e.getAttribute(k);
    if (s === null) return false;
    if (!op) return true;
    switch (op) {
      case '=':
        return s === v;
      case '|=':
        return s === v || s.startsWith(v + '-');
      case '~=':
        return !!v && s.split(/[ \f\r\n\t]+/).includes(v);
      case '^=':
        return !!v && s.startsWith(v);
      case '$=':
        return !!v && s.endsWith(v);
      case '*=':
        return !!v && s.includes(v);
    }
    return false;
  }
  // Compile once per selector rather than reparsing it for each node.
  function selector(s) {
    if (compiled.has(s)) return compiled.get(s);
    const groups = [],
      combinators = [];
    let weight = 0,
      rest = s.trim();
    const invalid = { weight: 0, test: () => false };
    if (!rest || rest.length > 2048) return invalid;
    while (rest) {
      const tests = [],
        tag = /^(\*|[\w-]+)/.exec(rest)?.[0];
      if (tag) {
        rest = rest.slice(tag.length);
        if (tag !== '*') {
          weight++;
          tests.push((n) => n.localName === tag.toLowerCase());
        }
      }
      while (rest) {
        let m;
        if ((m = /^([#.])((?:[\w\u0080-\uffff-]|\\(?:[\da-f]{1,6}\s?|.))+)/i.exec(rest))) {
          const key = unquoteCSS(m[2]);
          weight += m[1] === '#' ? 10000 : 100;
          tests.push(
            m[1] === '#' ? (n) => n.id === key : (n) => n.className.split(/[ \t\r\n\f]+/).includes(key),
          );
        } else if (
          (m = /^\[\s*([\w:-]+)\s*(?:([*^$|~]?=)\s*(?:'([^']*)'|"([^"]*)"|([^\]\s]+)))?\s*\]/.exec(rest))
        ) {
          const [, k, op, a, b, c] = m;
          weight += 100;
          tests.push((n) => attrCheck(n, k, op, a ?? b ?? c));
        } else if ((m = /^:([\w-]+)(?:\(([^()]*)\))?/.exec(rest))) {
          const [, name, arg = ''] = m;
          if (name !== 'where') weight += 100;
          tests.push((n) => pseudo(n, name, arg));
        } else break;
        rest = rest.slice(m[0].length);
      }
      if ((!tag && !tests.length) || groups.length >= 24) return invalid;
      groups.push(tests);
      if (rest) {
        const sep = /^(?:\s*([+>~])\s*|\s+)/.exec(rest);
        if (!sep) return invalid;
        combinators.push(sep[1] || ' ');
        rest = rest.slice(sep[0].length);
        if (!rest) return invalid;
      }
    }
    function test(n, i = groups.length - 1) {
      if (!n || n.nodeType !== 1 || !groups[i].every((f) => f(n))) return false;
      if (!i) return true;
      const comb = combinators[i - 1];
      if (comb === '>') return test(n.parentElement, i - 1);
      if (comb === ' ') {
        for (let p = n.parentElement; p; p = p.parentElement) if (test(p, i - 1)) return true;
      } else
        for (let p = n.previousSibling; p; p = p.previousSibling)
          if (p.nodeType === 1) {
            if (test(p, i - 1)) return true;
            if (comb === '+') break;
          }
      return false;
    }
    if (compiled.size >= 256) compiled.clear();
    const result = { weight, test };
    compiled.set(s, result);
    return result;
  }
  const matches = (el, s) => selector(s).test(el);
  function metricsOf(d) {
    const frame = d.defaultView?.frameElement;
    if (!frame) return { width: innerWidth, height: innerHeight, color: 8, monochrome: 0, resolution: 96 };
    const s = getComputedStyle(frame);
    return {
      width: parseFloat(s.width || frame.attrs.width) || 0,
      height: parseFloat(s.height || frame.attrs.height) || 0,
      color: 8,
      monochrome: 0,
      resolution: 96,
    };
  }
  function mediaMatches(query, metrics = metricsOf(doc)) {
    return query
      .toLowerCase()
      .split(',')
      .some((q) => {
        const neg = /^\s*not\s/.test(q),
          list = q
            .trim()
            .replace(/^(?:only|not)\s+/, '')
            .split(/\s+and\s+/);
        const ok = list.every((v) => {
          if (v === 'screen' || v === 'all') return true;
          const m = /^\(\s*(?:(min|max)-)?([\w-]+)\s*(?::\s*([\d.]+)(px|r?em|dpi)?)?\s*\)$/.exec(v);
          if (!m || !Object.hasOwn(metrics, m[2])) return false;
          const value = metrics[m[2]],
            limit = Number(m[3]) * (m[4]?.endsWith('em') ? 16 : 1);
          return m[3] == null
            ? !!value
            : m[1] === 'min'
              ? value >= limit
              : m[1] === 'max'
                ? value <= limit
                : value === limit;
        });
        return ok !== neg;
      });
  }
  globalThis.matchMedia = (q) => ({ media: String(q), matches: mediaMatches(String(q)) });
  function parseRules(css) {
    const out = [];
    for (const m of css
      .replace(/\/\*[^]*?\*\//g, '')
      .matchAll(/@media\s+([^{}]+)\{((?:[^{}]|\{[^{}]*\})*)\}|([^{}]+)\{([^{}]*)\}/gi)) {
      if (out.length >= 1024) break;
      if (m[1]) out.push({ cssText: m[0], media: m[1], cssRules: parseRules(m[2]) });
      else out.push({ cssText: m[0], selectorText: m[3].trim(), declarations: m[4] });
    }
    return out;
  }
  class CSSStyleSheet {
    constructor(node) {
      this.ownerNode = node;
      this.href = null;
      this.rules = [];
    }
    get cssRules() {
      const text = this.ownerNode.textContent;
      if (this.source !== text) {
        this.source = text;
        this.rules.splice(0, this.rules.length, ...parseRules(text));
      }
      return this.rules;
    }
    insertRule(s, i = 0) {
      const parsed = parseRules(String(s));
      if (parsed.length !== 1) bad('SyntaxError');
      if (i > this.cssRules.length) bad('IndexSizeError');
      this.cssRules.splice(i, 0, parsed[0]);
      return i;
    }
    deleteRule(i) {
      if (i >= this.cssRules.length) bad('IndexSizeError');
      this.cssRules.splice(i, 1);
    }
  }
  Object.defineProperty(Element.prototype, 'sheet', {
    get() {
      if (this.localName === 'style') return (this._sheet ??= new CSSStyleSheet(this));
    },
  });
  const cursorsCSS = new Set(
    'auto default none context-menu help pointer progress wait cell crosshair text vertical-text alias copy move no-drop not-allowed e-resize n-resize ne-resize nw-resize s-resize se-resize sw-resize w-resize ew-resize ns-resize nesw-resize nwse-resize col-resize row-resize all-scroll grab grabbing zoom-in zoom-out'.split(
      ' ',
    ),
  );
  function getComputedStyle(el) {
    const t = el.localName,
      d = el.ownerDocument,
      values = Object.assign(Object.create(null), {
        display:
          el.hidden || ['style', 'script', 'head', 'rp', 'template'].includes(t)
            ? 'none'
            : blockTags.has(t)
              ? 'block'
              : 'inline',
        'white-space': t === 'pre' ? 'pre' : 'normal',
        'text-transform': 'none',
        cursor: 'auto',
        'z-index': 'auto',
        position: 'static',
        float: 'none',
        'background-color': t === 'mark' ? 'rgb(255, 255, 0)' : 'transparent',
      }),
      priority = Object.create(null);
    function apply(css, weight) {
      for (const entry of css.split(';')) {
        const i = entry.indexOf(':');
        if (i < 1) continue;
        const key = entry.slice(0, i).trim().toLowerCase(),
          raw = entry.slice(i + 1).trim(),
          v = raw.replace(/\s*!important$/i, ''),
          p = weight + (v !== raw ? 1e8 : 0);
        if (
          !v ||
          priority[key] > p ||
          (key === 'white-space' && !/^(normal|pre|nowrap|pre-wrap|pre-line|break-spaces)$/.test(v)) ||
          (key === 'cursor' && !cursorsCSS.has(v))
        )
          continue;
        priority[key] = p;
        values[key] = v;
      }
    }
    let metrics;
    function visit(rules) {
      for (const rule of rules) {
        if (rule.media) {
          if (mediaMatches(rule.media, (metrics ??= metricsOf(d)))) visit(rule.cssRules);
          continue;
        }
        for (const s of rule.selectorText.split(',')) {
          const check = selector(s);
          if (check.test(el)) apply(rule.declarations, check.weight);
        }
      }
    }
    if (el.isConnected) for (const sheet of d.styleSheets) visit(sheet.cssRules);
    if (el.attrs.style) apply(el.attrs.style, 1e7);
    return new Proxy(
      { getPropertyValue: (key) => values[key] || '' },
      { get: (o, k) => o[k] ?? values[kebab(k)] ?? '' },
    );
  }
  for (const k of ['width', 'height'])
    Object.defineProperty(Element.prototype, k, {
      get() {
        const s = getComputedStyle(this)[k];
        return Math.max(0, parseFloat(s || this.attrs[k]) || 0);
      },
      set(v) {
        this.setAttribute(k, v);
      },
    });
