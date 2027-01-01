
  Object.assign(Element.prototype, nodeTypes, eventMethods);
  for (const key of [
    'id',
    'className',
    'src',
    'href',
    'alt',
    'name',
    'action',
    'method',
    'title',
    'htmlFor',
    'placeholder',
    'min',
    'max',
    'step',
    'pattern',
    'srcdoc',
  ]) {
    const k = key === 'className' ? 'class' : key === 'htmlFor' ? 'for' : key;
    Object.defineProperty(Element.prototype, key, {
      get() {
        return this.attrs[k] ?? '';
      },
      set(v) {
        this.setAttribute(k, v);
      },
    });
  }
  const doc = new Document(true);
  const root = new Element('html'),
    head = new Element('head'),
    body = new Element('body');
  root.append(head, body);
  const stack = [head];
  let inHead = true;
  for (const [tag, value, attrs] of events) {
    if (tag === '#title') {
      title = value.trim();
      continue;
    }
    if (tag === '#style') {
      const el = new Element('style');
      el.textContent = value;
      head.append(el);
      continue;
    }
    if (tag === 'html' || tag === 'body' || tag === 'head') {
      if (tag === 'body') inHead = false;
      const node = tag === 'html' ? root : tag === 'head' ? head : body;
      Object.assign(node.attrs, attrs);
      stack.splice(0, stack.length, inHead ? head : body);
      continue;
    }
    if (tag[0] === '/') {
      if (tag === '/head') {
        stack.splice(0, stack.length, body);
        inHead = false;
      } else
        for (let i = stack.length - 1; i > 0; --i)
          if ((stack[i].nodeType === 11 ? 'template' : stack[i].localName) === tag.slice(1)) {
            stack.length = i;
            break;
          }
      continue;
    }
    if (
      inHead &&
      !['script', 'base', 'link', 'meta', 'noscript', 'template'].includes(tag) &&
      !(tag === '#text' && !value.trim())
    ) {
      inHead = false;
      stack.splice(0, stack.length, body);
    }
    const el = new Element(tag, attrs, value);
    if (el.localName) namespace(el, stack.at(-1));
    stack.at(-1).appendChild(el);
    if (
      !empty.has(tag) &&
      tag !== 'script' &&
      tag !== 'iframe' &&
      tag !== 'textarea' &&
      tag !== '#text' &&
      stack.length < 128
    )
      stack.push(tag === 'template' ? el.content : el);
  }
  changed = false;
  media.clear();
  const location = {
    href,
    origin,
    pathname,
    hostname,
    protocol: href.split('/')[0],
    host: origin.split('//')[1],
    search: query ? '?' + query : '',
    hash: fragment ? '#' + fragment : '',
    toString() {
      return this.href;
    },
  };
  const doctype = standards ? implementation.createDocumentType('html', '', '') : null;
  if (doctype) doc.append(doctype);
  doc.append(root);
  changed = false;
  Object.defineProperty(doc, 'title', {
    get() {
      return title;
    },
    set(v) {
      title = String(v);
    },
  });
  Object.assign(doc, {
    visibilityState: 'visible',
    designMode: 'off',
    activeElement: body,
    defaultView: globalThis,
    compatMode: standards ? 'CSS1Compat' : 'BackCompat',
    location,
    URL: href,
    readyState: 'loading',
    getElementById(id) {
      id = String(id);
      if (!id) return null;
      const cached = byId.get(id);
      if (cached?.id === id) {
        let p = cached;
        while (p && p !== root) p = p.parentNode;
        if (p === root) return cached;
      }
      const work = [root];
      while (work.length) {
        const n = work.pop();
        if (n.attrs.id === id) {
          byId.set(id, n);
          return n;
        }
        for (let i = n.childNodes.length - 1; i >= 0; i--)
          if (n.childNodes[i].nodeType === 1) work.push(n.childNodes[i]);
      }
      return null;
    },
    write(...s) {
      const anchor =
        this.readyState === 'loading' ? body.querySelectorAll('script').at(-1)?.nextSibling : null;
      for (const node of parse(s.join('')))
        body.insertBefore(node, anchor?.parentNode === body ? anchor : null);
    },
  });
  // Observe media-like GET intents only. These stubs never issue requests,
  // expose responses or forward script-supplied headers to the native player.
  function observe(method, url) {
    if (String(method).toUpperCase() !== 'GET' || media.size >= 24) return;
    const src = String(url),
      path = src.split(/[?#]/, 1)[0];
    if (/\.(mp4|m4v|webm|mov)$/i.test(path)) media.set(src, ['video', src]);
    if (/\.(mp3|m4a|aac|flac|wav)$/i.test(path)) media.set(src, ['audio', src]);
  }
  class XMLHttpRequest {
    open(method, url) {
      this.method = method;
      this.url = url;
      this.readyState = 1;
    }
    setRequestHeader() {}
    send() {
      observe(this.method, this.url);
      this.status = 0;
      this.readyState = 4;
      this.onerror?.();
    }
  }
  const noop = () => {};
  let clock = 0,
    seq = 0;
  const error = noop;
  let scheduled = null;
  const start = Date.now(),
    time = Date.now,
    now = () => (legacy ? clock : time() - start);
  function schedule(fn, ms, args, repeat) {
    if (timers.length >= 128 || typeof fn !== 'function') return 0;
    const id = ++seq,
      delay = Math.min(2147483647, Math.max(repeat ? 16 : 0, Number(ms) || 0));
    timers.push({ id, at: (scheduled ?? now()) + delay, repeat: repeat ? delay : 0, fn: () => fn(...args) });
    return id;
  }
  function clear(id) {
    const i = timers.findIndex((t) => t.id === id);
    if (i >= 0) timers.splice(i, 1);
  }
  Object.assign(globalThis, {
    ...eventMethods,
    DOMException,
    Event,
    CustomEvent,
    history: navigation(),
    window: globalThis,
    self: globalThis,
    document: doc,
    location,
    Element,
    XMLHttpRequest,
    fetch(url, init) {
      if (urls.has(String(url)) && (!init?.method || init.method === 'GET'))
        return Promise.resolve(new Response(urls.get(String(url))));
      observe(init?.method || url?.method || 'GET', url?.url ?? url);
      return Promise.reject(new TypeError('Network API not available'));
    },
    screen: { width: 1024, height: 768 },
    innerWidth: 1024,
    innerHeight: 768,
    devicePixelRatio: 1,
    navigator: {
      userAgent: 'Rustotube/0.13',
      language: 'ru-RU',
      languages: ['ru-RU', 'ru'],
      platform: 'Win32',
    },
    console: { log: error, warn: noop, error, info: noop },
    alert: error,
    Image: function (w, h) {
      const img = new Element('img');
      if (w) img.width = w;
      if (h) img.height = h;
      return img;
    },
    getComputedStyle,
    Audio: function (src) {
      const el = new Element('audio');
      if (src) el.src = src;
      return el;
    },
    setTimeout: (fn, ms, ...args) => schedule(fn, ms, args, false),
    clearTimeout: clear,
    setInterval: (fn, ms, ...args) => schedule(fn, ms, args, true),
    clearInterval: clear,
    requestAnimationFrame: (fn) => schedule(() => fn(now()), 16, [], false),
    cancelAnimationFrame: clear,
    requestIdleCallback: (fn, opts) => {
      const t = now();
      return schedule(
        () => {
          const start = now();
          fn({
            didTimeout: now() - t >= opts?.timeout,
            timeRemaining: () => Math.max(0, 8 - (now() - start)),
          });
        },
        1,
        [],
        false,
      );
    },
    cancelIdleCallback: clear,
    queueMicrotask: (fn) => Promise.resolve().then(fn),
  });
  const messages = [];
  function proxy(to) {
    return Object.freeze({
      postMessage(data, target = '/') {
        if (messages.length >= 8) return;
        const copy = JSON.stringify(data);
        if (copy && copy.length <= 4096)
          messages.push([to, target === '/' ? origin : String(target), JSON.parse(copy)]);
      },
    });
  }
  const frames = Array.from({ length: options.frames || 0 }, (_, i) => proxy(i));
  const parent = options.child ? proxy(-1) : globalThis;
  Object.assign(globalThis, { frames, parent, top: parent, length: frames.length });
  root.querySelectorAll('iframe').forEach((e, i) => {
    e._isolated = true;
    e._proxy = frames[i] ?? null;
  });
  if (!options.passive && body.attrs.onload)
    try {
      globalThis.onload = new Function('event', body.attrs.onload);
    } catch {}
  const actions = () =>
    body
      .querySelectorAll('button,input,[role=button]')
      .filter(
        (el) =>
          !el.disabled &&
          (el.onclick ||
            handlers.get(el)?.some((h) => h.type === 'click') ||
            el.localName === 'button' ||
            ['radio', 'checkbox', 'button', 'submit'].includes(el.type)),
      )
      .slice(0, 64);
  let first = true;
  return (cmd) => {
    if (cmd === 'tick') {
      if (!timers.length) return false;
      timers.sort((a, b) => a.at - b.at || a.id - b.id);
      if (timers[0].at > (legacy ? 15000 : now())) return false;
      const t = timers.shift();
      clock = t.at;
      if (t.repeat) {
        t.at = now() + t.repeat;
        timers.push(t);
      }
      scheduled = Math.max(t.at, now() - 80);
      try {
        t.fn();
      } catch (e) {
        error(e);
      } finally {
        scheduled = null;
      }
      return true;
    }
    if (cmd === true) {
      const wait = timers.length
        ? Math.max(0, Math.ceil(Math.min(...timers.map((t) => t.at)) - now()))
        : null;
      buttons.clear();
      if (!options.agent) actions().forEach((el, id) => buttons.set(el, id));
      const html =
        changed || (first && (buttons.size || body.querySelector('noscript') || options.child))
          ? styles + layoutHTML(root)
          : first
            ? ''
            : null;
      first = changed = false;
      const result = [title, html, [...media.values()]];
      if (!legacy)
        result.push({
          wait,
          messages: messages.splice(0),
          controls: options.agent ? controls().map(info) : undefined,
          extracted: options.agent ? extracted : undefined,
          proposal,
          failure,
        });
      return JSON.stringify(result);
    }
    proposal = null;
    failure = '';
    if (typeof cmd === 'number') {
      actions()[cmd]?.click();
      changed = true;
      return;
    }
    if (cmd) {
      if (cmd.op === 'message')
        for (const data of cmd.events)
          dispatch.call(
            globalThis,
            Object.assign(new Event('message'), {
              origin: cmd.origin,
              data,
              source: cmd.from < 0 ? parent : frames[cmd.from],
            }),
          );
      else if (options.agent && cmd.op !== 'timer') agentAction(cmd);
      return;
    }
    doc.readyState = 'interactive';
    doc.dispatchEvent(new Event('DOMContentLoaded', { bubbles: true }));
    doc.readyState = 'complete';
    dispatch.call(globalThis, new Event('load'));
  };
};
