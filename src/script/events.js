  class DOMException extends Error {
    constructor(message = '', name = 'Error') {
      super(message);
      this.name = name;
      this.code =
        {
          InvalidNodeTypeError: 24,
          IndexSizeError: 1,
          QuotaExceededError: 22,
          HierarchyRequestError: 3,
          InvalidCharacterError: 5,
          NotFoundError: 8,
          NotSupportedError: 9,
          InvalidStateError: 11,
          SyntaxError: 12,
          NamespaceError: 14,
        }[name] || 0;
    }
  }
  for (const obj of [DOMException, DOMException.prototype])
    Object.assign(obj, {
      INVALID_NODE_TYPE_ERR: 24,
      INDEX_SIZE_ERR: 1,
      HIERARCHY_REQUEST_ERR: 3,
      WRONG_DOCUMENT_ERR: 4,
      INVALID_CHARACTER_ERR: 5,
      NOT_FOUND_ERR: 8,
      NOT_SUPPORTED_ERR: 9,
      INVALID_STATE_ERR: 11,
      SYNTAX_ERR: 12,
      NAMESPACE_ERR: 14,
      INVALID_ACCESS_ERR: 15,
    });
  const bad = (name) => {
    throw new DOMException(name, name);
  };
  const nodeTypes = {
    ELEMENT_NODE: 1,
    ATTRIBUTE_NODE: 2,
    TEXT_NODE: 3,
    CDATA_SECTION_NODE: 4,
    COMMENT_NODE: 8,
    DOCUMENT_NODE: 9,
    DOCUMENT_TYPE_NODE: 10,
    DOCUMENT_FRAGMENT_NODE: 11,
  };
  function validate(name) {
    if (!/^[:_\p{L}][\p{L}\p{M}\p{N}_.:\-]*$/u.test(name)) bad('InvalidCharacterError');
    return String(name);
  }
  function qualified(ns, name) {
    const parts = validate(name).split(':'),
      prefix = parts.length > 1 ? parts[0] : null;
    if (
      parts.length > 2 ||
      parts.some((s) => !s) ||
      (prefix && !ns) ||
      (prefix === 'xml' && ns !== 'http://www.w3.org/XML/1998/namespace') ||
      (name === 'xmlns' || prefix === 'xmlns') !== (ns === 'http://www.w3.org/2000/xmlns/')
    )
      bad('NamespaceError');
    return { prefix, localName: parts.at(-1), namespaceURI: ns || null, tagName: name };
  }
  const implementation = {};
  class Event {
    constructor(type, opts = {}) {
      this.initEvent(type, opts.bubbles, opts.cancelable);
      this.isTrusted = false;
      this.timeStamp = Date.now();
    }
    initEvent(type, bubbles, cancelable) {
      this.type = String(type);
      this.bubbles = !!bubbles;
      this.cancelable = !!cancelable;
      this.defaultPrevented = false;
      this.eventPhase = 0;
      this.cancelBubble = this.immediate = false;
    }
    preventDefault() {
      if (this.cancelable && !this.passive) this.defaultPrevented = true;
    }
    stopPropagation() {
      this.cancelBubble = true;
    }
    stopImmediatePropagation() {
      this.stopPropagation();
      this.immediate = true;
    }
  }
  class CustomEvent extends Event {
    constructor(name, opts = {}) {
      super(name, opts);
      this.detail = opts.detail ?? null;
    }
  }
  const handlers = new WeakMap();
  const capture = (o) => (typeof o === 'boolean' ? o : !!o?.capture);
  function on(type, fn, opts) {
    const obj = this ?? globalThis,
      list = handlers.get(obj) || [],
      cap = capture(opts);
    if (!fn || list.length >= 96 || list.some((h) => h.type === type && h.fn === fn && h.cap === cap)) return;
    list.push({ type, fn, cap, once: opts?.once, passive: opts?.passive });
    handlers.set(obj, list);
  }
  function off(type, fn, opts) {
    const list = handlers.get(this ?? globalThis);
    if (!list) return;
    const i = list.findIndex((h) => h.type === type && h.fn === fn && h.cap === capture(opts));
    if (i >= 0) list.splice(i, 1);
  }
  function dispatch(e) {
    if (e.eventPhase || !e.type) bad('InvalidStateError');
    const path = [];
    for (let p = this ?? globalThis; p; p = p === root ? doc : p === doc ? globalThis : p.parentNode)
      path.push(p);
    e.target = path[0];
    const run = (obj, phase, cap) => {
      e.currentTarget = obj;
      e.eventPhase = phase;
      const list = handlers.get(obj) || [];
      for (const h of list.slice()) {
        if (e.immediate || !list.includes(h) || e.type !== h.type || h.cap !== cap) continue;
        if (h.once) off.call(obj, h.type, h.fn, h.cap);
        e.passive = h.passive;
        try {
          typeof h.fn === 'function' ? h.fn.call(obj, e) : h.fn.handleEvent(e);
        } catch {}
        e.passive = false;
      }
      if (!cap && !e.immediate)
        try {
          if (obj['on' + e.type]?.call(obj, e) === false) e.preventDefault();
        } catch {}
    };
    for (let i = path.length - 1; i > 0 && !e.cancelBubble; --i) run(path[i], 1, true);
    if (!e.cancelBubble) {
      run(path[0], 2, true);
      if (!e.immediate) run(path[0], 2, false);
    }
    if (e.bubbles) for (let i = 1; i < path.length && !e.cancelBubble; ++i) run(path[i], 3, false);
    e.currentTarget = null;
    e.eventPhase = 0;
    e.immediate = e.cancelBubble = false;
    return !e.defaultPrevented;
  }
  const eventMethods = { addEventListener: on, removeEventListener: off, dispatchEvent: dispatch };
  class UIEvent extends Event {
    constructor(type, opts = {}) {
      super(type, opts);
      this.view = opts.view ?? null;
      this.detail = opts.detail ?? 0;
    }
    initUIEvent(t, b, c, view, detail) {
      this.initEvent(t, b, c);
      this.view = view;
      this.detail = Number(detail) || 0;
    }
  }
