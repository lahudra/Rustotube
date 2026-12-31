  class Selection {
    constructor(d) {
      this.d = d;
      this.range = null;
    }
    get rangeCount() {
      return +!!this.range;
    }
    get isCollapsed() {
      return this.range?.collapsed ?? true;
    }
    get type() {
      return !this.range ? 'None' : this.isCollapsed ? 'Caret' : 'Range';
    }
    get anchorNode() {
      return this.range?.startContainer ?? null;
    }
    get anchorOffset() {
      return this.range?.startOffset ?? 0;
    }
    get focusNode() {
      return this.range?.endContainer ?? null;
    }
    get focusOffset() {
      return this.range?.endOffset ?? 0;
    }
    getRangeAt(i) {
      if (i !== 0 || !this.range) bad('IndexSizeError');
      return this.range;
    }
    select(r) {
      this.range = r;
      this.d.dispatchEvent(new Event('selectionchange'));
    }
    addRange(r) {
      if (!this.range && r.startContainer.getRootNode() === this.d) this.select(r);
    }
    removeRange(r) {
      if (r !== this.range) bad('NotFoundError');
      this.removeAllRanges();
    }
    removeAllRanges() {
      if (this.range) this.select(null);
    }
    empty() {
      this.removeAllRanges();
    }
    collapse(n, i = 0) {
      if (!n) return this.empty();
      const r = this.d.createRange();
      r.setStart(n, i);
      r.collapse(true);
      this.select(r);
    }
    collapseToStart() {
      this.getRangeAt(0).collapse(true);
    }
    collapseToEnd() {
      this.getRangeAt(0).collapse(false);
    }
    selectAllChildren(n) {
      const r = this.d.createRange();
      r.selectNodeContents(n);
      this.select(r);
    }
    deleteFromDocument() {
      this.range?.deleteContents();
    }
    toString() {
      return this.range?.toString() ?? '';
    }
  }
  Document.prototype.getSelection = function () {
    return (this._selection ??= new Selection(this));
  };
  globalThis.getSelection = () => doc.getSelection();
  const commands = {
    bold: 'b',
    italic: 'i',
    underline: 'u',
    strikethrough: 's',
    inserttext: '',
    delete: '',
    selectall: '',
    inserthtml: '',
  };
  Object.assign(Document.prototype, {
    queryCommandSupported(k) {
      return Object.hasOwn(commands, String(k).toLowerCase());
    },
    queryCommandEnabled(k) {
      const node = this.getSelection().anchorNode ?? this.activeElement;
      return (
        this.queryCommandSupported(k) &&
        (k === 'selectall' || !!(node?.localName ? node : node?.parentElement)?.isContentEditable)
      );
    },
    queryCommandState(k) {
      const n = this.getSelection().anchorNode,
        tag = commands[String(k).toLowerCase()];
      return !!(tag && (n?.localName ? n : n?.parentElement)?.closest(tag));
    },
    queryCommandValue(k) {
      return this.queryCommandState(k) ? 'true' : 'false';
    },
    queryCommandIndeterm(k) {
      const r = this.getSelection().range,
        tag = commands[String(k).toLowerCase()];
      return !!(tag && r && r.cloneContents().querySelector(tag) && !this.queryCommandState(k));
    },
    execCommand(command, ui = false, value = '') {
      const k = String(command).toLowerCase(),
        s = this.getSelection();
      if (!this.queryCommandEnabled(k)) return false;
      if (k === 'selectall') {
        s.selectAllChildren(this.activeElement ?? this.body);
        return true;
      }
      if (!s.range) s.collapse(this.activeElement);
      const r = s.range;
      const start = r.startContainer,
        end = r.endContainer,
        el = start.nodeType === 1 ? start : start.parentElement;
      if (!(end.nodeType === 1 ? end : end.parentElement)?.isContentEditable) return false;
      if (!el.dispatchEvent(new Event('beforeinput', { bubbles: true, cancelable: true }))) return false;
      if (commands[k]) {
        if (r.collapsed) return false;
        r.surroundContents(this.createElement(commands[k]));
      } else {
        r.deleteContents();
        if (k !== 'delete') {
          const node = k === 'inserttext' ? this.createTextNode(value) : this.createDocumentFragment();
          if (k === 'inserthtml') node.innerHTML = value;
          r.insertNode(node);
          r.collapse(false);
        }
      }
      el.dispatchEvent(new Event('input', { bubbles: true }));
      return true;
    },
  });
  class DataTransfer {
    constructor() {
      this.dropEffect = 'none';
      this.effectAllowed = 'uninitialized';
      this.data = new Map();
      this.files = new FileList();
    }
    get types() {
      return [...this.data.keys()];
    }
    get items() {
      return this.types.map((type) => ({
        type,
        kind: 'string',
        getAsString: (fn) => setTimeout(() => fn(this.getData(type)), 0),
      }));
    }
    getData(t) {
      return this.data.get(String(t).toLowerCase()) ?? '';
    }
    setData(t, v) {
      if (this.data.size >= 32 || String(v).length > 65536) bad('QuotaExceededError');
      this.data.set(String(t).toLowerCase(), String(v));
    }
    clearData(t) {
      if (t === undefined) this.data.clear();
      else this.data.delete(String(t).toLowerCase());
    }
  }
  // Synthetic events only: never read or write the system clipboard.
  class ClipboardEvent extends Event {
    constructor(t, o = {}) {
      super(t, o);
      this.clipboardData = o.clipboardData ?? null;
    }
  }
  class MouseEvent extends UIEvent {
    constructor(t, o = {}) {
      super(t, o);
      for (const k of [
        'clientX',
        'clientY',
        'screenX',
        'screenY',
        'button',
        'buttons',
        'movementX',
        'movementY',
      ])
        this[k] = Number(o[k] ?? 0);
      for (const k of ['altKey', 'ctrlKey', 'shiftKey', 'metaKey']) this[k] = !!o[k];
      this.relatedTarget = o.relatedTarget ?? null;
    }
    get x() {
      return this.clientX;
    }
    get y() {
      return this.clientY;
    }
  }
  class DragEvent extends MouseEvent {
    constructor(t, o = {}) {
      super(t, o);
      this.dataTransfer = o.dataTransfer ?? null;
    }
  }
  class PointerEvent extends MouseEvent {
    constructor(t, o = {}) {
      super(t, o);
      for (const [k, v] of Object.entries({
        pointerId: 0,
        width: 1,
        height: 1,
        pressure: this.buttons ? 0.5 : 0,
        tiltX: 0,
        tiltY: 0,
        twist: 0,
        pointerType: '',
        isPrimary: false,
      }))
        this[k] = o[k] ?? v;
    }
  }
  for (const e of 'drag dragstart dragenter dragover dragleave dragend drop pointerdown pointerup pointermove pointercancel copy cut paste'.split(
    ' ',
  ))
    HTMLElement.prototype['on' + e] = null;
  Object.defineProperties(HTMLElement.prototype, {
    draggable: {
      get() {
        return (
          this.attrs.draggable === 'true' ||
          (this.attrs.draggable !== 'false' &&
            (this.localName === 'img' || (this.localName === 'a' && this.hasAttribute('href'))))
        );
      },
      set(v) {
        this.setAttribute('draggable', !!v);
      },
    },
    spellcheck: {
      get() {
        return this.hasAttribute('spellcheck')
          ? this.attrs.spellcheck !== 'false'
          : (this.parentElement?.spellcheck ?? true);
      },
      set(v) {
        this.setAttribute('spellcheck', !!v);
      },
    },
  });
  class PopStateEvent extends Event {
    constructor(t, o = {}) {
      super(t, o);
      this.state = o.state ?? null;
    }
  }
  function navigation() {
    const stack = [{ url: href, state: null }];
    let index = 0;
    function update() {
      const u = new URL(stack[index].url);
      for (const k of ['href', 'pathname', 'search', 'hash']) location[k] = u[k];
      doc.URL = u.href;
    }
    function write(replace, data, url) {
      const u = new URL(url == null ? location.href : url, location.href);
      if (u.origin !== origin || u.username || u.password) bad('SecurityError');
      const entry = { url: u.href, state: cloneValue(data) };
      if (!replace) {
        stack.splice(++index);
        if (index >= 64) {
          stack.shift();
          index--;
        }
      }
      stack[index] = entry;
      update();
    }
    return {
      get state() {
        return stack[index].state;
      },
      get length() {
        return stack.length;
      },
      pushState(data, title, url) {
        write(false, data, url);
      },
      replaceState(data, title, url) {
        write(true, data, url);
      },
      go(delta) {
        const n = index + Math.trunc(delta);
        if (stack[n] && n !== index)
          setTimeout(() => {
            if (!stack[n]) return;
            index = n;
            update();
            dispatch.call(globalThis, new PopStateEvent('popstate', { state: this.state }));
          }, 0);
      },
      back() {
        this.go(-1);
      },
      forward() {
        this.go(1);
      },
    };
  }
  Object.assign(globalThis, {
    Selection,
    DataTransfer,
    DragEvent,
    ClipboardEvent,
    MouseEvent,
    PointerEvent,
    PopStateEvent,
  });
