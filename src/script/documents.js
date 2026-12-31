  // The tree is local to this realm. Network-backed frames keep their opaque
  // proxy; a dynamically created frame starts with a fresh, inert document.
  const own = (node, d) => {
    node._doc = d;
    return node;
  };
  class Document extends Element {
    constructor(html = false) {
      super('#document');
      this.html = html;
      this.defaultView = null;
      this.implementation = implementation;
    }
    get nodeType() {
      return 9;
    }
    get ownerDocument() {
      return null;
    }
    get documentElement() {
      return this.childNodes.find((n) => n.nodeType === 1) ?? null;
    }
    get doctype() {
      return this.childNodes.find((n) => n.nodeType === 10) ?? null;
    }
    get head() {
      return this.documentElement?.childNodes.find((n) => n.localName === 'head') ?? null;
    }
    get body() {
      if (this === doc && body.parentNode === root && root.parentNode === doc) return body;
      return this.documentElement?.childNodes.find((n) => n.localName === 'body') ?? null;
    }
    get title() {
      return this.querySelector('title')?.textContent ?? '';
    }
    set title(v) {
      if (this.head)
        (this.head.querySelector('title') || this.head.appendChild(this.createElement('title'))).textContent =
          v;
    }
    get forms() {
      return collection(this.querySelectorAll('form'));
    }
    get links() {
      return collection(this.querySelectorAll('a[href],area[href]'));
    }
    get images() {
      return collection(this.querySelectorAll('img'));
    }
    get styleSheets() {
      return this.querySelectorAll('style').map((e) => e.sheet);
    }
    getElementById(id) {
      return this.querySelectorAll('*').find((n) => n.id === String(id) && n.id) || null;
    }
    createElement(t) {
      if (!this.html) return this.createElementNS(null, t);
      const el = own(new Element(validate(t)), this);
      if (definitions.size) upgrade(el);
      return el;
    }
    createElementNS(ns, t) {
      const el = own(Object.assign(new Element(String(t)), qualified(ns, t)), this);
      if (ns === svgNS) svgElement(el);
      return el;
    }
    createTextNode(s) {
      return own(text(s), this);
    }
    createComment(s) {
      return own(new Element('#comment', {}, String(s)), this);
    }
    createDocumentFragment() {
      return own(new Element('#document-fragment'), this);
    }
    createEvent(name) {
      return /^uievents?$/i.test(name) ? new UIEvent('') : new Event('');
    }
    createNodeIterator(...args) {
      return new NodeIterator(...args);
    }
    createTreeWalker(...args) {
      return new TreeWalker(...args);
    }
    createRange() {
      return new Range(this);
    }
    open() {
      this._source = '';
      this.replaceChildren();
      return this;
    }
    write(...parts) {
      this._source = (this._source ?? '') + parts.join('');
    }
    writeln(...parts) {
      this.write(...parts, '\n');
    }
    close() {
      if (this._source == null) return;
      const m =
        /^\s*<!doctype\s+(\w+)(?:\s+public\s+["']([^"']*)["'])?(?:\s+(?:system\s+)?["']([^"']*)["'])?\s*>/i.exec(
          this._source,
        );
      if (m) this.append(implementation.createDocumentType(m[1].toLowerCase(), m[2] || '', m[3] || ''));
      const html = this.createElement('html'),
        h = this.createElement('head'),
        b = this.createElement('body');
      this.append(html);
      html.append(h, b);
      let inHead = true;
      const put = (node) => {
        if (['html', 'head', 'body'].includes(node.localName)) {
          if (node.localName === 'body') inHead = false;
          for (const c of node.childNodes.slice()) put(c);
          return;
        }
        if (
          !['title', 'style', 'base', 'link', 'meta', 'script'].includes(node.localName) &&
          !(node.nodeType === 3 && !node.data.trim())
        )
          inHead = false;
        (inHead ? h : b).append(node);
      };
      parse(this._source.slice(m?.[0].length || 0)).forEach(put);
      this._source = null;
    }
  }
  Object.assign(implementation, {
    createDocumentType(name, publicId = '', systemId = '') {
      qualified('urn:doctype', name);
      return Object.assign(new Element('#doctype'), { name, publicId, systemId });
    },
    createDocument(ns, name, doctype) {
      const d = new Document();
      if (doctype) d.append(doctype);
      if (name) d.append(d.createElementNS(ns, name));
      return d;
    },
    createHTMLDocument(title) {
      const d = new Document(true);
      d.open();
      d.write('<!doctype html>');
      d.close();
      if (title != null) d.title = title;
      return d;
    },
  });
  Object.assign(globalThis, { Document, Node: Element, UIEvent });
  function initialDocument(f) {
    if (f.localName !== 'iframe' || !f.isConnected || f.hasAttribute('sandbox') || f._isolated) return null;
    const src = f.src.trim();
    if (
      src &&
      !f.hasAttribute('srcdoc') &&
      src !== 'about:blank' &&
      /^[a-z][\w+.-]*:|^[\/\\]{2}/i.test(src) &&
      !src.startsWith(origin + '/')
    )
      return null;
    if (!f._frame) {
      const d = new Document(true);
      d.open();
      d.write(f.srcdoc || '');
      d.close();
      d.defaultView = { document: d, frameElement: f, getComputedStyle };
      f._frame = d;
    }
    return f._frame;
  }
