([events, href, origin, pathname, hostname, query, fragment, standards], options, raster) => {
  const legacy = Array.isArray(options);
  const esc = (s) =>
    typeof s === 'string' && !/[&<>"]/.test(s)
      ? s
      : String(s)
          .replaceAll('&', '&amp;')
          .replaceAll('<', '&lt;')
          .replaceAll('>', '&gt;')
          .replaceAll('"', '&quot;');
  const empty = new Set('area base br col embed hr img input link meta param source track wbr'.split(' '));
  const media = new Map(),
    timers = [],
    buttons = new Map();
  const byId = new Map();
  let title = '',
    styles = '',
    changed = false;
  const text = (s) => new Element('#text', null, String(s));
  function record(el) {
    let type = el.localName;
    if (type === 'img' && el.src && typeof setTimeout === 'function')
      setTimeout(() => el.onerror?.({ type: 'error', target: el }), 0);
    if (type === 'source') type = el.parentNode?.localName;
    if ((type === 'video' || type === 'audio') && el.src && media.size < 24) media.set(el, [type, el.src]);
  }
  function parse(html) {
    const base = new Element('fragment'),
      stack = [base];
    const unescape = (s) =>
      s.replace(
        /&(lt|gt|amp|quot|apos|nbsp);/g,
        (_, x) => ({ lt: '<', gt: '>', amp: '&', quot: '"', apos: "'", nbsp: '\xa0' })[x],
      );
    let count = 0;
    for (const [part, end, name, raw] of String(html).matchAll(
      /<!--[^]*?-->|<(\/?)([a-zA-Z][\w:-]*)((?:[^>"']|"[^"]*"|'[^']*')*)>|[^<]+|</g,
    )) {
      if (++count > 8192) throw new RangeError();
      if (!name) {
        if (!part.startsWith('<!--')) stack.at(-1).append(text(unescape(part)));
        continue;
      }
      const tag = name.toLowerCase();
      if (end) {
        for (let i = stack.length - 1; i > 0; i--)
          if ((stack[i].nodeType === 11 ? 'template' : stack[i].localName) === tag) {
            stack.length = i;
            break;
          }
        continue;
      }
      if (tag === 'body' && stack.at(-1).localName === 'head') stack.pop();
      if (blockTags.has(tag))
        for (let i = stack.length - 1; i > 0; i--) {
          if (stack[i].localName === 'p') {
            stack.length = i;
            break;
          }
          if (blockTags.has(stack[i].localName)) break;
        }
      if (tag === 'tr' && stack.at(-1).localName === 'table')
        stack.push(stack.at(-1).appendChild(new Element('tbody')));
      const attrs = Object.create(null);
      for (const [, key, a, b, c] of raw.matchAll(
        /([^\s=/>]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+)))?/g,
      ))
        attrs[key.toLowerCase()] = unescape(a ?? b ?? c ?? '');
      const el = new Element(tag, attrs);
      if (el.localName) namespace(el, stack.at(-1));
      stack.at(-1).appendChild(el);
      if (!empty.has(tag) && !(el.namespaceURI !== htmlNS && raw.endsWith('/')) && stack.length < 80)
        stack.push(tag === 'template' ? el.content : el);
    }
    return base.childNodes.slice();
  }
  const kebab = (k) =>
    k === 'cssFloat' ? 'float' : String(k).replace(/[A-Z]/g, (c) => '-' + c.toLowerCase());
  function stylesOf(el) {
    const store = Object.create(null);
    for (const pair of (el.attrs.style || '').split(';')) {
      let i = pair.indexOf(':');
      if (i > 0) store[pair.slice(0, i).trim()] = pair.slice(i + 1).trim();
    }
    const css = () =>
      Object.keys(store)
        .map((k) => k + ':' + store[k])
        .join(';');
    const set = (k, v) => {
      store[k] = String(v);
      el.setAttribute('style', css());
    };
    return new Proxy(
      {
        setProperty: set,
        getPropertyValue: (k) => store[k] || '',
        removeProperty(k) {
          delete store[k];
          el.setAttribute('style', css());
        },
      },
      {
        set(o, k, v) {
          if (k === 'cssText') el.setAttribute('style', v);
          else set(kebab(k), v);
          return true;
        },
        get(o, k) {
          return k === 'cssText' ? css() : (o[k] ?? store[kebab(k)] ?? '');
        },
      },
    );
  }
