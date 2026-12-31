  // Same-realm components. The light tree remains separately queryable. Only
  // the layout snapshot expands slots and substitutes the shadow tree.
  const definitions = new Map(),
    ctorTags = new WeakMap(),
    pendingTags = new Map();
  const upgraded = new WeakSet(),
    shadows = new WeakMap();
  let building = null,
    rendering = false;
  class ShadowRoot extends Element {
    constructor(host, mode) {
      super('#document-fragment');
      this.host = host;
      this.mode = mode;
      this._doc = host.ownerDocument;
    }
    getElementById(id) {
      return this.querySelectorAll('*').find((e) => e.id === id) ?? null;
    }
  }
  Object.defineProperty(Element.prototype, 'shadowRoot', {
    get() {
      const s = shadows.get(this);
      return s?.mode === 'open' ? s : null;
    },
  });
  Element.prototype.attachShadow = function ({ mode }) {
    if (mode !== 'open' && mode !== 'closed') throw TypeError();
    if (shadows.has(this) || this.namespaceURI !== htmlNS || empty.has(this.localName))
      bad('NotSupportedError');
    const s = new ShadowRoot(this, mode);
    shadows.set(this, s);
    changed = true;
    return s;
  };
  function ancestorOf(parent, node) {
    for (; node; node = node instanceof ShadowRoot ? node.host : node.parentNode)
      if (node === parent) return true;
    return false;
  }
  function assigned(slot) {
    const s = slot.getRootNode();
    if (!(s instanceof ShadowRoot)) return [];
    if (s.querySelectorAll('slot').find((e) => e.name === slot.name) !== slot) return [];
    return s.host.childNodes.filter(
      (n) => (n.nodeType === 1 || n.nodeType === 3) && (n.attrs.slot || '') === slot.name,
    );
  }
  const slotProto = interfaces.get('slot');
  slotProto.assignedNodes = function () {
    return assigned(this);
  };
  slotProto.assignedElements = function () {
    return assigned(this).filter((n) => n.nodeType === 1);
  };
  reflect(HTMLElement.prototype, 'slot');
  function react(el, name, ...args) {
    try {
      el[name]?.(...args);
    } catch {}
  }
  function attributeChange(el, k, old, v) {
    if (upgraded.has(el) && definitions.get(el.localName)?.attributes.includes(k))
      react(el, 'attributeChangedCallback', k, old, v);
  }
  function upgrade(el) {
    if (upgraded.has(el) || el.namespaceURI !== htmlNS) return;
    const def = definitions.get(el.localName);
    if (!def) return;
    const prev = building;
    building = el;
    upgraded.add(el);
    Object.setPrototypeOf(el, def.ctor.prototype);
    try {
      new def.ctor();
    } catch {
      return;
    } finally {
      building = prev;
    }
    for (const k of def.attributes) if (el.hasAttribute(k)) attributeChange(el, k, null, el.attrs[k]);
  }
  function connection(el, connected) {
    if (!definitions.size) return;
    for (const node of [el, ...el.querySelectorAll('*')]) {
      if (connected) upgrade(node);
      if (upgraded.has(node)) react(node, connected ? 'connectedCallback' : 'disconnectedCallback');
    }
  }
  const customElements = {
    define(tag, ctor) {
      tag = String(tag);
      if (!/^[a-z][a-z\d._-]*-[a-z\d._-]*$/.test(tag)) bad('SyntaxError');
      if (definitions.has(tag) || ctorTags.has(ctor)) bad('NotSupportedError');
      if (definitions.size >= 128) bad('QuotaExceededError');
      if (!(ctor.prototype instanceof HTMLElement)) throw TypeError();
      definitions.set(tag, { ctor, attributes: Array.from(ctor.observedAttributes ?? [], String) });
      ctorTags.set(ctor, tag);
      for (const el of doc.querySelectorAll(tag)) {
        upgrade(el);
        if (el.isConnected) react(el, 'connectedCallback');
      }
      pendingTags.get(tag)?.resolve(ctor);
      pendingTags.delete(tag);
    },
    get(tag) {
      return definitions.get(String(tag))?.ctor;
    },
    getName(ctor) {
      return ctorTags.get(ctor) ?? null;
    },
    upgrade(root) {
      for (const el of [root, ...root.querySelectorAll('*')]) upgrade(el);
    },
    whenDefined(tag) {
      const ctor = this.get(tag);
      if (ctor) return Promise.resolve(ctor);
      if (!pendingTags.has(tag)) {
        let resolve;
        const promise = new Promise((fn) => (resolve = fn));
        pendingTags.set(tag, { promise, resolve });
      }
      return pendingTags.get(tag).promise;
    },
  };
  function layoutHTML(root) {
    rendering = true;
    try {
      return root.outerHTML;
    } finally {
      rendering = false;
    }
  }
  Object.assign(globalThis, { customElements, ShadowRoot });
