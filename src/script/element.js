
  class Element {
    constructor(name, attrs = null, value = '') {
      this.localName = name.startsWith('#') ? null : name.toLowerCase();
      this.tagName = this.localName ? name.toUpperCase() : name;
      if (this.localName) decorate(this, this.localName);
      this.attrs = attrs ? Object.assign(Object.create(null), attrs) : Object.create(null);
      this.childNodes = [];
      this.parentNode = null;
      this._value = !this.localName ? value : undefined;
      this.namespaceURI = !this.localName ? null : 'http://www.w3.org/1999/xhtml';
      this.prefix = null;
      if (attrs && !options.passive)
        for (const key of ['onclick', 'oninput', 'onchange', 'onsubmit'])
          if (attrs[key])
            try {
              this[key] = new Function('event', attrs[key]);
            } catch {}
    }
    getBoundingClientRect() {
      // Approximate explicit CSS pixel boxes. No native layout in the JS process.
      const px = (k) => {
        const s = this.style[k];
        if (
          !s &&
          ['width', 'height'].includes(k) &&
          ['img', 'input', 'canvas', 'svg', 'video'].includes(this.localName)
        )
          return parseFloat(this.attrs[k]) || 0;
        return /^-?[0-9.]+px$/.test(s) ? parseFloat(s) || 0 : 0;
      };
      const x = px('left'),
        y = px('top'),
        width = Math.max(0, px('width')),
        height = Math.max(0, px('height'));
      return { x, y, width, height, left: x, top: y, right: x + width, bottom: y + height };
    }
    get offsetWidth() {
      return Math.round(this.getBoundingClientRect().width);
    }
    get offsetHeight() {
      return Math.round(this.getBoundingClientRect().height);
    }
    hasChildNodes() {
      return !!this.childNodes.length;
    }
    get style() {
      return (this._style ??= stylesOf(this));
    }
    set style(v) {
      this.setAttribute('style', v);
    }
    get nodeType() {
      return this.tagName === '#document-fragment'
        ? 11
        : this.tagName === '#doctype'
          ? 10
          : this.tagName === '#text'
            ? 3
            : this.tagName === '#comment'
              ? 8
              : 1;
    }
    get nodeName() {
      return this.nodeType === 10 ? this.name : this.nodeType === 3 ? '#text' : this.tagName;
    }
    get ownerDocument() {
      return this._doc ?? doc;
    }
    get isConnected() {
      return this.getRootNode({ composed: true }).nodeType === 9;
    }
    getRootNode(opts) {
      let n = this;
      while (n.parentNode) n = n.parentNode;
      return opts?.composed && n instanceof ShadowRoot ? n.host.getRootNode(opts) : n;
    }
    get contentDocument() {
      return initialDocument(this);
    }
    get contentWindow() {
      return this._proxy ?? this.contentDocument?.defaultView ?? null;
    }
    get parentElement() {
      return this.parentNode?.nodeType === 1 ? this.parentNode : null;
    }
    get data() {
      return this.localName === 'object' ? new URL(this.attrs.data || '', href).href : this.value;
    }
    set data(v) {
      if (this.localName === 'object') {
        this.setAttribute('data', v);
        return;
      }
      const old = this.value;
      if (old !== String(v)) {
        adjustText(this, 0, old.length, String(v).length);
        this._value = String(v);
        changed = true;
        mutation(this, 'characterData', [], [], null, old);
      }
    }
    get nodeValue() {
      return [3, 8].includes(this.nodeType) ? this.value : null;
    }
    set nodeValue(v) {
      if (this.nodeType === 3) this.data = v;
    }
    get lastChild() {
      return this.childNodes.at(-1) ?? null;
    }
    get firstElementChild() {
      return this.children[0] ?? null;
    }
    get lastElementChild() {
      return this.children.at(-1) ?? null;
    }
    get previousSibling() {
      const a = this.parentNode?.childNodes;
      return a?.[a.indexOf(this) - 1] ?? null;
    }
    get nextSibling() {
      const a = this.parentNode?.childNodes;
      return a?.[a.indexOf(this) + 1] ?? null;
    }
    get attributes() {
      return Object.entries(this.attrs).map(([name, value]) => ({
        name,
        value,
        nodeName: name,
        nodeValue: value,
      }));
    }
    get classList() {
      const el = this,
        list = () => el.className.split(/\s+/).filter(Boolean);
      return {
        contains: (x) => list().includes(x),
        add(...v) {
          el.className = [...new Set([...list(), ...v])].join(' ');
        },
        remove(...v) {
          el.className = list()
            .filter((x) => !v.includes(x))
            .join(' ');
        },
        toggle(x, force) {
          let a = force ?? !this.contains(x);
          if (a) this.add(x);
          else this.remove(x);
          return !!a;
        },
      };
    }
    get children() {
      return this.childNodes.filter((c) => c.nodeType === 1);
    }
    get firstChild() {
      return this.childNodes[0] ?? null;
    }
    get textContent() {
      if (this.nodeType === 3 || this.nodeType === 8) return this.value;
      if (this.childNodes.length === 1 && this.childNodes[0].nodeType === 3) return this.childNodes[0].value;
      return this.childNodes
        .filter((n) => n.nodeType !== 8)
        .map((c) => c.textContent)
        .join('');
    }
    set textContent(s) {
      if ([3, 8].includes(this.nodeType)) this.data = s;
      else this.replaceChildren(...(s == null || s === '' ? [] : [String(s)]));
    }
    get innerText() {
      return this.textContent;
    }
    set innerText(s) {
      this.textContent = s;
    }
    get innerHTML() {
      return this.childNodes.map((c) => c.outerHTML).join('');
    }
    set innerHTML(s) {
      this.replaceChildren(...parse(s));
    }
    get outerHTML() {
      const work = [this],
        out = [];
      while (work.length) {
        const node = work.pop();
        if (typeof node === 'string') {
          out.push(node);
          continue;
        }
        const t = node.localName;
        if (rendering && t === 'canvas' && node._context) {
          const png = node.toDataURL();
          if (png.length < 262144 && png !== 'data:,')
            out.push(`<img width="${Number(node.width)}" height="${Number(node.height)}" src="${esc(png)}">`);
          continue;
        }
        if (buttons.has(node)) {
          out.push(
            `<a href="rustotube:button/${buttons.get(node)}">${esc(['radio', 'checkbox'].includes(node.type) ? (node.checked ? '☑' : '☐') : node.textContent || node.value || 'Кнопка')}</a> `,
          );
          continue;
        }
        if (['script', 'iframe', 'noscript', 'template'].includes(t)) continue;
        if (node.nodeType === 3) {
          out.push(
            node.parentNode?.localName === 'style'
              ? node.value.replace(/<\/style/gi, '<\\/style')
              : esc(node.value),
          );
          continue;
        }
        if (!t || !/^[a-z][\w:-]*$/.test(t)) continue;
        let tag = '<' + t;
        for (const [k, v] of Object.entries(node.attrs))
          if (/^[a-z][\w-]*$/.test(k)) tag += ` ${k}="${esc(v)}"`;
        out.push(tag + '>');
        if (empty.has(t)) continue;
        work.push(`</${t}>`);
        let children = node.childNodes;
        if (rendering) {
          const shadow = shadows.get(node);
          if (shadow) children = shadow.childNodes;
          if (t === 'slot') {
            const a = assigned(node);
            if (a.length) children = a;
          }
        }
        for (let i = children.length - 1; i >= 0; i--) work.push(children[i]);
      }
      return out.join('');
    }
    hasAttribute(k) {
      return this.getAttribute(k) !== null;
    }
    getElementsByTagName(k) {
      return this.querySelectorAll(k);
    }
    getElementsByClassName(k) {
      return this.querySelectorAll('.' + k);
    }
    removeChild(c) {
      if (c.parentNode !== this) bad('NotFoundError');
      c.remove();
      return c;
    }
    replaceChild(c, old) {
      if (c !== old) {
        this.insertBefore(c, old);
        old.remove();
      }
      return old;
    }
    cloneNode(deep) {
      const el = new Element(this.localName ?? this.tagName, this.attrs, this.value);
      if (deep) for (const c of this.childNodes) el.appendChild(c.cloneNode(true));
      return el;
    }
    getAttribute(k) {
      return this.attrs[String(k).toLowerCase()] ?? null;
    }
    setAttribute(k, v) {
      k = validate(k).toLowerCase();
      v = String(v);
      const old = this.getAttribute(k);
      if (old === v) return;
      if (observers.size || boxObservers.size) mutation(this, 'attributes', [], [], k, old);
      if (k === 'src' || k === 'sandbox' || k === 'srcdoc') this._frame = null;
      if (k === 'style') this._style = null;
      if (k === 'id' && v && !byId.has(String(v))) byId.set(String(v), this);
      this.attrs[k] = v;
      changed = true;
      if (k === 'src') record(this);
      if (definitions.size) attributeChange(this, k, old, v);
    }
    removeAttribute(k) {
      k = String(k).toLowerCase();
      if (!this.hasAttribute(k)) return;
      mutation(this, 'attributes', [], [], k, this.attrs[k]);
      if (k === 'style') this._style = null;
      if (k === 'src' || k === 'sandbox' || k === 'srcdoc') this._frame = null;
      const old = this.attrs[k];
      delete this.attrs[k];
      changed = true;
      if (definitions.size) attributeChange(this, k, old, null);
    }
    appendChild(c) {
      return this.insertBefore(c, null);
    }
    insertBefore(c, next) {
      if (!(c instanceof Element)) throw new TypeError();
      if (next && next.parentNode !== this) bad('NotFoundError');
      if (c === next) return c;
      if (
        ![1, 9, 11].includes(this.nodeType) ||
        c.nodeType === 9 ||
        (c.nodeType === 10 && this.nodeType !== 9) ||
        c === this ||
        (c.childNodes.length && ancestorOf(c, this))
      )
        bad('HierarchyRequestError');
      if (c instanceof ShadowRoot) bad('HierarchyRequestError');
      if (c.nodeType === 11) {
        for (const n of c.childNodes.slice()) this.insertBefore(n, next);
        return c;
      }
      if (
        this.nodeType === 9 &&
        (c.nodeType === 3 ||
          (c.nodeType === 1 && this.documentElement && this.documentElement !== c) ||
          (c.nodeType === 10 && this.doctype))
      )
        bad('HierarchyRequestError');
      if (c.parentNode) c.remove();
      const i = next ? this.childNodes.indexOf(next) : this.childNodes.length;
      if (this.nodeType === 9 || (this._doc && this._doc !== doc) || (c._doc && c._doc !== doc)) {
        const d = this.nodeType === 9 ? this : this.ownerDocument;
        if ((c._doc ?? doc) !== d) {
          const work = [c];
          while (work.length) {
            const n = work.pop();
            n._doc = d;
            for (const ch of n.childNodes) work.push(ch);
          }
        }
      }
      if (ranges.size && i < this.childNodes.length) adjustInsert(this, i);
      c.parentNode = this;
      if (next) this.childNodes.splice(i, 0, c);
      else this.childNodes.push(c);
      changed = true;
      if (observers.size || boxObservers.size) mutation(this, 'childList', [c]);
      if (c.attrs.src) record(c);
      if (definitions.size && c.isConnected) connection(c, true);
      return c;
    }
    append(...nodes) {
      for (const n of nodes) this.appendChild(n instanceof Element ? n : text(n));
    }
    remove() {
      if (this.parentNode) {
        const was = definitions.size && this.isConnected;
        const arr = this.parentNode.childNodes,
          i = arr.indexOf(this);
        if (cursors.size || ranges.size) beforeRemove(this, i);
        arr.splice(i, 1);
        if (observers.size || boxObservers.size) mutation(this.parentNode, 'childList', [], [this]);
        this.parentNode = null;
        changed = true;
        if (was) connection(this, false);
      }
    }
    replaceChildren(...nodes) {
      while (this.lastChild) this.lastChild.remove();
      this.append(...nodes);
    }
    querySelectorAll(sel) {
      const out = [],
        simple = /^[\w-]+$/.test(sel) ? sel.toLowerCase() : null,
        selectors = simple
          ? null
          : String(sel)
              .split(',')
              .map((s) => selector(s.trim()).test),
        work = this.children.reverse();
      while (work.length) {
        const c = work.pop();
        if (simple ? c.localName === simple : selectors.some((test) => test(c))) out.push(c);
        for (let i = c.childNodes.length - 1; i >= 0; i--)
          if (c.childNodes[i].nodeType === 1) work.push(c.childNodes[i]);
      }
      return out;
    }
    querySelector(s) {
      return this.querySelectorAll(s)[0] ?? null;
    }
    get length() {
      return this.localName === 'form'
        ? this.elements.length
        : this.localName === 'select'
          ? this.options.length
          : [3, 8].includes(this.nodeType)
            ? this.data.length
            : undefined;
    }
    add(el, before = null) {
      this.insertBefore(el, typeof before === 'number' ? this.options[before] : before);
    }
    get rowIndex() {
      return this.closest('table')?.rows.indexOf(this) ?? -1;
    }
    get sectionRowIndex() {
      return this.parentNode?.rows.indexOf(this) ?? -1;
    }
    get caption() {
      return this.children.find((c) => c.localName === 'caption') ?? null;
    }
    createCaption() {
      return this.caption ?? this.insertBefore(new Element('caption'), this.firstChild);
    }
    deleteCaption() {
      this.caption?.remove();
    }
    deleteTHead() {
      this.tHead?.remove();
    }
    deleteTFoot() {
      this.tFoot?.remove();
    }
    set caption(v) {
      if (v !== this.caption) {
        this.deleteCaption();
        if (v) this.insertBefore(v, this.firstChild);
      }
    }
    set tHead(v) {
      if (v !== this.tHead) {
        this.deleteTHead();
        if (v)
          this.insertBefore(
            v,
            this.children.find((e) => !['caption', 'colgroup'].includes(e.localName)),
          );
      }
    }
    set tFoot(v) {
      if (v !== this.tFoot) {
        this.deleteTFoot();
        if (v) this.appendChild(v);
      }
    }
    get tBodies() {
      return collection(this.children.filter((c) => c.localName === 'tbody'));
    }
    get tHead() {
      return this.children.find((c) => c.localName === 'thead') ?? null;
    }
    get tFoot() {
      return this.children.find((c) => c.localName === 'tfoot') ?? null;
    }
    createTHead() {
      return (
        this.tHead ??
        this.insertBefore(
          new Element('thead'),
          this.children.find((e) => !['caption', 'colgroup'].includes(e.localName)),
        )
      );
    }
    createTFoot() {
      return this.tFoot ?? this.appendChild(new Element('tfoot'));
    }
    createTBody() {
      return this.insertBefore(new Element('tbody'), this.tBodies.at(-1)?.nextSibling);
    }
    get rows() {
      const top = [],
        middle = [],
        bottom = [];
      for (const el of this.children) {
        if (el.localName === 'tr') middle.push(el);
        else if (this.localName === 'table' && ['thead', 'tfoot', 'tbody'].includes(el.localName))
          (el.localName === 'thead' ? top : el.localName === 'tfoot' ? bottom : middle).push(...el.rows);
      }
      return collection([...top, ...middle, ...bottom]);
    }
    get cells() {
      return collection(this.children.filter((e) => ['td', 'th'].includes(e.localName)));
    }
    insertCell(i = -1) {
      const cells = this.cells;
      if (i < -1 || i > cells.length) bad('IndexSizeError');
      return this.insertBefore(new Element('td'), cells[i]);
    }
    insertRow(i = -1) {
      const rows = this.rows;
      if (i < -1 || i > rows.length) bad('IndexSizeError');
      const parent =
        (rows[i] ?? rows.at(-1))?.parentNode ??
        (this.localName === 'table' ? (this.tBodies.at(-1) ?? this.createTBody()) : this);
      return parent.insertBefore(new Element('tr'), rows[i]);
    }
    get dataset() {
      const key = (k) => 'data-' + kebab(k),
        el = this;
      return (this._dataset ??= new Proxy(Object.create(null), {
        get: (_, k) => el.attrs[key(k)],
        set(_, k, v) {
          el.setAttribute(key(k), v);
          return true;
        },
        deleteProperty(_, k) {
          el.removeAttribute(key(k));
          return true;
        },
        has: (_, k) => el.hasAttribute(key(k)),
        ownKeys: () =>
          Object.keys(el.attrs)
            .filter((k) => k.startsWith('data-'))
            .map((k) => k.slice(5).replace(/-([a-z])/g, (_, x) => x.toUpperCase())),
        getOwnPropertyDescriptor(_, k) {
          if (el.hasAttribute(key(k)))
            return { enumerable: true, configurable: true, value: el.attrs[key(k)] };
        },
      }));
    }
    get defaultSelected() {
      return this.hasAttribute('selected');
    }
    set defaultSelected(v) {
      this.selected = v;
    }
    get selectedIndex() {
      return this.options.findIndex((o) => o.selected);
    }
    set selectedIndex(i) {
      this.options.forEach((o, n) => (o.selected = n === Number(i)));
    }
    get labels() {
      return collection(
        root
          .querySelectorAll('label')
          .filter((el) => (this.id && el.htmlFor === this.id) || el.contains(this)),
      );
    }
    get control() {
      return this.htmlFor ? this.ownerDocument.getElementById(this.htmlFor) : this.querySelector(fields);
    }
    get httpEquiv() {
      return this.attrs['http-equiv'] ?? '';
    }
    set httpEquiv(v) {
      this.setAttribute('http-equiv', v);
    }
    get form() {
      if (!this.attrs.form) return this.closest('form');
      const f = this.getRootNode()
        .querySelectorAll('form')
        .find((n) => n.id === this.attrs.form);
      return f ?? null;
    }
    get labels() {
      return collection(
        this.getRootNode()
          .querySelectorAll('label')
          .filter((n) => n.control === this),
      );
    }
    get list() {
      const el = this.ownerDocument.getElementById(this.attrs.list || '');
      return el?.localName === 'datalist' ? el : null;
    }
    get elements() {
      return collection(this.querySelectorAll(fields));
    }
    get options() {
      return collection(this.querySelectorAll('option'));
    }
    get type() {
      const type = (this.attrs.type || '').toLowerCase();
      if (this.localName === 'input') return types.includes(type) ? type : 'text';
      if (this.localName === 'button') return ['button', 'reset'].includes(type) ? type : 'submit';
      return type;
    }
    set type(v) {
      this.setAttribute('type', v);
    }
    get value() {
      if (this.localName === 'select') {
        const a = this.options;
        return (a.find((o) => o.selected) || a[0])?.value ?? '';
      }
      if (this.localName === 'option') return this.attrs.value ?? this.textContent;
      if (
        this.localName === 'input' &&
        this._value === undefined &&
        (numericTypes.has(this.type) || this.type === 'color')
      )
        return cleaned(this, this.attrs.value || '');
      return this._value ?? this.attrs.value ?? (['radio', 'checkbox'].includes(this.type) ? 'on' : '');
    }
    set value(v) {
      v = String(v);
      if (this.localName === 'select') {
        for (const o of this.options) o.selected = o.value === v;
        return;
      }
      if (this.localName === 'input') v = cleaned(this, v.replace(/[\r\n]/g, ''));
      this._value = v;
      changed = true;
    }
    get checked() {
      return this._checked ?? this.hasAttribute('checked');
    }
    set checked(v) {
      if (v && this.type === 'radio' && this.name)
        for (const el of (this.form || this.getRootNode()).querySelectorAll('input'))
          if (el.type === 'radio' && el.name === this.name) el._checked = false;
      this._checked = !!v;
      changed = true;
    }
    stepDown(n = 1) {
      this.stepUp(-n);
    }
    get validity() {
      return valid(this);
    }
    get willValidate() {
      return !this.disabled && !this.readOnly && !['hidden', 'button', 'reset', 'submit'].includes(this.type);
    }
    get validationMessage() {
      return this.validity.valid ? '' : this._error || 'Invalid value';
    }
    setCustomValidity(s) {
      this._error = String(s);
    }
    checkValidity() {
      if (this.localName === 'form') return this.elements.every((e) => e.checkValidity());
      if (!this.willValidate || this.validity.valid) return true;
      this.dispatchEvent(new Event('invalid', { cancelable: true }));
      return false;
    }
    reportValidity() {
      const ok = this.checkValidity();
      if (!ok)
        (this.localName === 'form'
          ? this.elements.find((e) => e.willValidate && !e.validity.valid)
          : this
        )?.focus();
      return ok;
    }
    reset() {
      if (this.dispatchEvent(new Event('reset', { cancelable: true, bubbles: true })))
        for (const el of this.elements) el._checked = el._value = undefined;
    }
    focus() {
      if (doc.activeElement !== this) {
        doc.activeElement = this;
        this.dispatchEvent(new Event('focus'));
      }
    }
    blur() {
      if (doc.activeElement === this) {
        doc.activeElement = body;
        this.dispatchEvent(new Event('blur'));
      }
    }
    matches(sel) {
      return matches(this, sel);
    }
    closest(sel) {
      for (let p = this; p; p = p.parentElement) if (matches(p, sel)) return p;
      return null;
    }
    contains(el) {
      for (; el; el = el.parentNode) if (el === this) return true;
      return false;
    }
    click() {
      activate(this);
    }
    play() {
      record(this);
      return Promise.resolve();
    }
    load() {
      record(this);
    }
    pause() {}
  }
