  const NodeFilter = { FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3, SHOW_ALL: 0xffffffff };
  for (const [k, v] of Object.entries(nodeTypes)) NodeFilter['SHOW_' + k.slice(0, -5)] = 1 << (v - 1);
  class Traversal {
    constructor(root, whatToShow = 0xffffffff, filter = null) {
      this.root = root;
      this.whatToShow = whatToShow >>> 0;
      this.filter = filter;
    }
    accept(n) {
      if (this.busy) bad('InvalidStateError');
      if (!(this.whatToShow & (1 << (n.nodeType - 1)))) return 3;
      if (!this.filter) return 1;
      this.busy = true;
      try {
        return Number(typeof this.filter === 'function' ? (0, this.filter)(n) : this.filter.acceptNode(n));
      } finally {
        this.busy = false;
      }
    }
  }
  // Track live positions without retaining discarded iterators or subtrees.
  const cursors = new Set(),
    ranges = new Set();
  function track(set, obj) {
    if (set.size >= 128) for (const ref of set) if (!ref.deref()) set.delete(ref);
    if (set.size >= 512) bad('QuotaExceededError');
    set.add(new WeakRef(obj));
  }
  function following(n, root, skip = false) {
    if (!skip && n.firstChild) return n.firstChild;
    while (n && n !== root) {
      if (n.nextSibling) return n.nextSibling;
      n = n.parentNode;
    }
    return null;
  }
  function preceding(n, root) {
    if (n === root) return null;
    if (!n.previousSibling) return n.parentNode;
    n = n.previousSibling;
    while (n.lastChild) n = n.lastChild;
    return n;
  }
  class NodeIterator extends Traversal {
    constructor(...args) {
      super(...args);
      this.referenceNode = this.root;
      this.pointerBeforeReferenceNode = true;
      track(cursors, this);
    }
    detach() {} // Deprecated; per DOM it no longer invalidates the iterator.
    move(forward) {
      let n = this.referenceNode,
        before = this.pointerBeforeReferenceNode;
      while (n) {
        if (before !== forward) n = forward ? following(n, this.root) : preceding(n, this.root);
        if (!n) return null;
        before = !forward;
        const prev = preceding(n, this.root),
          next = following(n, this.root, true);
        const ok = this.accept(n) === 1;
        if (this.root.contains(n)) {
          if (ok) {
            this.referenceNode = n;
            this.pointerBeforeReferenceNode = before;
            return n;
          }
        } else {
          if (ok) {
            this.referenceNode = next || prev || this.root;
            this.pointerBeforeReferenceNode = !!next;
            return n;
          }
          n = forward ? next : prev;
          before = forward;
        }
      }
      return null;
    }
    nextNode() {
      return this.move(true);
    }
    previousNode() {
      return this.move(false);
    }
  }
  class TreeWalker extends Traversal {
    constructor(...args) {
      super(...args);
      this.currentNode = this.root;
    }
    parentNode() {
      let n = this.currentNode;
      while (n && n !== this.root) {
        n = n.parentNode;
        if (n && this.accept(n) === 1) return (this.currentNode = n);
      }
      return null;
    }
    branch(start, reverse) {
      const step = reverse ? 'previousSibling' : 'nextSibling',
        child = reverse ? 'lastChild' : 'firstChild';
      let n = start;
      while (n) {
        const result = this.accept(n);
        if (result === 1) return (this.currentNode = n);
        if (result === 3 && n[child]) {
          n = n[child];
          continue;
        }
        while (n && !n[step]) {
          n = n.parentNode;
          if (n === start.parentNode) return null;
        }
        n = n?.[step];
      }
      return null;
    }
    firstChild() {
      return this.branch(this.currentNode.firstChild, false);
    }
    lastChild() {
      return this.branch(this.currentNode.lastChild, true);
    }
    sibling(reverse) {
      for (let n = this.currentNode; n && n !== this.root; ) {
        const found = this.branch(reverse ? n.previousSibling : n.nextSibling, reverse);
        if (found) return found;
        n = n.parentNode;
        if (n === this.root || (n && this.accept(n) === 1)) break;
      }
      return null;
    }
    nextSibling() {
      return this.sibling(false);
    }
    previousSibling() {
      return this.sibling(true);
    }
    nextNode() {
      let n = this.currentNode,
        skip = false;
      while ((n = following(n, this.root, skip))) {
        const a = this.accept(n);
        if (a === 1) return (this.currentNode = n);
        skip = a === 2;
      }
      return null;
    }
    previousNode() {
      let n = this.currentNode;
      while (n && n !== this.root) {
        if (n.previousSibling) {
          n = n.previousSibling;
          let a = this.accept(n);
          while (a !== 2 && n.lastChild) {
            n = n.lastChild;
            a = this.accept(n);
          }
          if (a === 1) return (this.currentNode = n);
        } else {
          n = n.parentNode;
          if (n && this.accept(n) === 1) return (this.currentNode = n);
        }
      }
      return null;
    }
  }
  function beforeRemove(n, i) {
    for (const ref of cursors) {
      const it = ref.deref();
      if (!it) {
        cursors.delete(ref);
        continue;
      }
      if (!n.contains(it.referenceNode) || n.contains(it.root)) continue;
      const after = it.pointerBeforeReferenceNode && following(n, it.root, true);
      it.referenceNode = after || preceding(n, it.root);
      it.pointerBeforeReferenceNode = !!after;
    }
    if (ranges.size)
      adjust((p) => {
        if (n.contains(p[0])) {
          p[0] = n.parentNode;
          p[1] = i;
        } else if (p[0] === n.parentNode && p[1] > i) p[1]--;
      });
  }
  Object.assign(globalThis, { TreeWalker, NodeIterator, NodeFilter });
