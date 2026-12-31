  const indexOfNode = (n) => n.parentNode.childNodes.indexOf(n),
    character = (n) => [3, 8].includes(n.nodeType);
  const extent = (n) => (character(n) ? n.data.length : n.childNodes.length);
  function adjust(fn) {
    for (const ref of ranges) {
      const r = ref.deref();
      if (!r) {
        ranges.delete(ref);
        continue;
      }
      fn(r.start);
      fn(r.end);
    }
  }
  function adjustInsert(n, i) {
    if (ranges.size)
      adjust((p) => {
        if (p[0] === n && p[1] > i) p[1]++;
      });
  }
  function adjustText(n, i, count, length) {
    if (ranges.size)
      adjust((p) => {
        if (p[0] === n && p[1] > i) p[1] = p[1] <= i + count ? i : p[1] + length - count;
      });
  }
  Object.assign(Element.prototype, {
    replaceData(i, count, s) {
      if (i < 0 || i > this.length) bad('IndexSizeError');
      const old = this.data;
      s = String(s);
      count = Math.min(count >>> 0, old.length - i);
      adjustText(this, i, count, s.length);
      this._value = old.slice(0, i) + s + old.slice(i + count);
      changed = true;
      mutation(this, 'characterData', [], [], null, old);
    },
    insertData(i, s) {
      this.replaceData(i, 0, s);
    },
    deleteData(i, n) {
      this.replaceData(i, n, '');
    },
    appendData(s) {
      this.insertData(this.length, s);
    },
    splitText(i) {
      if (i < 0 || i > this.length) bad('IndexSizeError');
      const tail = this.ownerDocument.createTextNode(this.data.slice(i));
      if (this.parentNode) {
        const at = indexOfNode(this) + 1;
        this.parentNode.insertBefore(tail, this.nextSibling);
        adjust((p) => {
          if (p[0] === this && p[1] > i) {
            p[0] = tail;
            p[1] -= i;
          } else if (p[0] === this.parentNode && p[1] === at) p[1]++;
        });
      }
      this.deleteData(i, this.length);
      return tail;
    },
  });
  function edge(n, after = false) {
    if (!n.parentNode) bad('InvalidNodeTypeError');
    return [n.parentNode, indexOfNode(n) + Number(after)];
  }
  function compare([a, i], [b, j]) {
    if (a === b) return Math.sign(i - j);
    if (a.getRootNode() !== b.getRootNode()) return NaN;
    if (a.contains(b)) {
      while (b.parentNode !== a) b = b.parentNode;
      return i <= indexOfNode(b) ? -1 : 1;
    }
    if (b.contains(a)) return -compare([b, j], [a, i]);
    while (!a.parentNode.contains(b)) a = a.parentNode;
    while (b.parentNode !== a.parentNode) b = b.parentNode;
    return Math.sign(indexOfNode(a) - indexOfNode(b));
  }
  class Range {
    constructor(d = doc) {
      this.start = [d, 0];
      this.end = [d, 0];
      track(ranges, this);
    }
    get startContainer() {
      return this.start[0];
    }
    get startOffset() {
      return this.start[1];
    }
    get endContainer() {
      return this.end[0];
    }
    get endOffset() {
      return this.end[1];
    }
    get commonAncestorContainer() {
      let n = this.startContainer;
      while (!n.contains(this.endContainer)) n = n.parentNode;
      return n;
    }
    get collapsed() {
      return this.startContainer === this.endContainer && this.startOffset === this.endOffset;
    }
    point(n, i) {
      if (n.nodeType === 10) bad('InvalidNodeTypeError');
      if (i >>> 0 > extent(n)) bad('IndexSizeError');
      return [n, i >>> 0];
    }
    setStart(n, i) {
      this.start = this.point(n, i);
      if (!(compare(this.start, this.end) <= 0)) this.collapse(true);
    }
    setEnd(n, i) {
      this.end = this.point(n, i);
      if (!(compare(this.start, this.end) <= 0)) this.collapse(false);
    }
    setStartBefore(n) {
      this.setStart(...edge(n));
    }
    setStartAfter(n) {
      this.setStart(...edge(n, true));
    }
    setEndBefore(n) {
      this.setEnd(...edge(n));
    }
    setEndAfter(n) {
      this.setEnd(...edge(n, true));
    }
    collapse(start = false) {
      if (start) this.end = this.start.slice();
      else this.start = this.end.slice();
    }
    selectNodeContents(n) {
      this.start = this.point(n, 0);
      this.end = [n, extent(n)];
    }
    selectNode(n) {
      this.start = edge(n);
      this.end = edge(n, true);
    }
    compareBoundaryPoints(mode, r) {
      if (![0, 1, 2, 3].includes(mode)) bad('NotSupportedError');
      return compare(
        [this.start, this.end, this.end, this.start][mode],
        [r.start, r.start, r.end, r.end][mode],
      );
    }
    cloneRange() {
      const r = new Range();
      r.start = this.start.slice();
      r.end = this.end.slice();
      return r;
    }
    detach() {}
    insertNode(n) {
      const [a, i] = this.start,
        collapsed = this.collapsed;
      if (a.nodeType === 8) bad('HierarchyRequestError');
      const next = a.nodeType === 3 ? a.splitText(i) : a.childNodes[i],
        parent = a.nodeType === 3 ? a.parentNode : a;
      parent.insertBefore(n, next);
      if (collapsed) this.setEnd(parent, next ? indexOfNode(next) : parent.childNodes.length);
    }
    // Build the partial ancestor chain before moving any original nodes.
    contents(move = false, asText = false) {
      const base = this.commonAncestorContainer,
        d = base.ownerDocument || base,
        frag = asText ? null : d.createDocumentFragment(),
        ops = [];
      let result = '';
      if (this.collapsed) return asText ? '' : frag;
      const scan = (n, out) => {
        if (character(n)) {
          const i = n === this.startContainer ? this.startOffset : 0,
            j = n === this.endContainer ? this.endOffset : n.length;
          const s = n.data.slice(i, j);
          if (asText) {
            if (n.nodeType === 3) result += s;
            return;
          }
          out.append(n.nodeType === 3 ? d.createTextNode(s) : d.createComment(s));
          if (move) ops.push(() => n.deleteData(i, j - i));
          return;
        }
        for (let i = 0; i < n.childNodes.length; i++) {
          if (compare([n, i + 1], this.start) <= 0) continue;
          if (compare([n, i], this.end) >= 0) break;
          const c = n.childNodes[i];
          if (!c.contains(this.startContainer) && !c.contains(this.endContainer)) {
            if (asText) {
              if (c.nodeType !== 8) result += c.textContent;
            } else if (move) ops.push(() => out.append(c));
            else out.append(c.cloneNode(true));
          } else if (asText || character(c)) scan(c, out);
          else {
            const shell = c.cloneNode(false);
            if (move) ops.push(() => out.append(shell));
            else out.append(shell);
            scan(c, shell);
          }
        }
      };
      scan(base, frag);
      if (move) {
        let n = this.startContainer;
        while (n !== base && n.parentNode !== base) n = n.parentNode;
        for (const op of ops) op();
        if (n !== base) this.setStartAfter(n);
        this.collapse(true);
      }
      return asText ? result : frag;
    }
    cloneContents() {
      return this.contents();
    }
    extractContents() {
      return this.contents(true);
    }
    deleteContents() {
      this.extractContents();
    }
    toString() {
      return this.contents(false, true);
    }
    surroundContents(n) {
      for (let p of [this.startContainer, this.endContainer])
        while (p !== this.commonAncestorContainer) {
          if (p.nodeType !== 3) bad('InvalidStateError');
          p = p.parentNode;
        }
      const f = this.extractContents();
      this.insertNode(n);
      n.replaceChildren(f);
      this.selectNode(n);
    }
  }
  for (const o of [Range, Range.prototype])
    Object.assign(o, { START_TO_START: 0, START_TO_END: 1, END_TO_END: 2, END_TO_START: 3 });
  globalThis.Range = Range;
