  // HTML interfaces: assign a shared prototype, not an extra object per element.
  const htmlNS = 'http://www.w3.org/1999/xhtml',
    svgNS = 'http://www.w3.org/2000/svg',
    mathNS = 'http://www.w3.org/1998/Math/MathML';
  const knownTags = new Set(
    'html head title base link meta style body article section nav aside h1 h2 h3 h4 h5 h6 hgroup header footer address p hr pre blockquote ol ul menu li dl dt dd figure figcaption main search div a em strong small s cite q dfn abbr ruby rt rp data time code var samp kbd sub sup i b u mark bdi bdo span br wbr ins del picture source img iframe embed object param video audio track map area table caption colgroup col tbody thead tfoot tr td th form label input button select datalist optgroup option textarea output progress meter fieldset legend details summary dialog script noscript template slot canvas'.split(
      ' ',
    ),
  );
  const interfaces = new Map();
  class HTMLElement extends Element {
    constructor(name) {
      if (building && ctorTags.get(new.target) === building.localName) {
        const el = building;
        building = null;
        return el;
      }
      super(ctorTags.get(new.target) ?? name);
      if (ctorTags.has(new.target)) {
        Object.setPrototypeOf(this, new.target.prototype);
        upgraded.add(this);
      }
    }
  }
  class HTMLUnknownElement extends HTMLElement {}
  class HTMLMediaElement extends HTMLElement {
    canPlayType(mime) {
      const [format, ...params] = String(mime)
        .toLowerCase()
        .split(';')
        .map((x) => x.trim());
      const codecs = (params.find((x) => x.startsWith('codecs=')) || '')
        .slice(7)
        .replaceAll('"', '')
        .split(',')
        .map((s) => s.trim());
      // Conservative baseline formats supported by the native MF player.
      const decoder = {
        'video/mp4': /^(?:avc[13](?:\.[a-f0-9]{6})?|mp4a\.40\.[25])$/,
        'audio/mp4': /^mp4a\.40\.[25]$/,
        'audio/mpeg': /^(mp3|mp4a\.6b)$/,
        'audio/wav': /^1$/,
        'audio/flac': /^flac$/,
        'audio/aac': /^mp4a\.40\.[25]$/,
      }[format];
      if (!(decoder instanceof RegExp)) return '';
      return !codecs[0]
        ? ['audio/mpeg', 'audio/flac'].includes(format)
          ? 'probably'
          : 'maybe'
        : codecs.every((c) => decoder.test(c))
          ? 'probably'
          : '';
    }
    get textTracks() {
      return this.querySelectorAll('track').map((e) => e.track);
    }
  }
  class HTMLTrackElement extends HTMLElement {
    get track() {
      const el = this;
      return (this._track ??= {
        get kind() {
          return el.getAttribute('kind') || 'subtitles';
        },
        get language() {
          return el.getAttribute('srclang') || '';
        },
        get label() {
          return el.getAttribute('label') || '';
        },
        mode: 'disabled',
        cues: [],
        addCue(cue) {
          this.cues.push(cue);
          this.cues.sort((a, b) => a.startTime - b.startTime);
        },
        removeCue(cue) {
          const i = this.cues.indexOf(cue);
          if (i < 0) bad('NotFoundError');
          this.cues.splice(i, 1);
        },
      });
    }
  }
  class HTMLTemplateElement extends HTMLElement {
    get content() {
      return (this._content ??= this.ownerDocument.createDocumentFragment());
    }
    get innerHTML() {
      return this.content.innerHTML;
    }
    set innerHTML(v) {
      this.content.innerHTML = v;
    }
    cloneNode(deep) {
      const c = super.cloneNode(false);
      if (deep) c.content.append(this.content.cloneNode(true));
      return c;
    }
  }
  class HTMLDialogElement extends HTMLElement {
    show() {
      this.open = true;
    }
    showModal() {
      if (this.open || !this.isConnected) bad('InvalidStateError');
      this.show();
      this.focus();
    }
    close(result) {
      if (!this.open) return;
      if (result !== undefined) this.returnValue = String(result);
      this.open = false;
      this.dispatchEvent(new Event('close'));
    }
  }
  class HTMLOutputElement extends HTMLElement {
    get value() {
      return this.textContent;
    }
    set value(v) {
      this.textContent = v;
    }
  }
  class HTMLProgressElement extends HTMLElement {
    get max() {
      return +this.attrs.max > 0 ? +this.attrs.max : 1;
    }
    set max(n) {
      this.setAttribute('max', n);
    }
    get value() {
      return Math.min(this.max, Math.max(0, +this.attrs.value || 0));
    }
    set value(n) {
      this.setAttribute('value', n);
    }
    get position() {
      return this.hasAttribute('value') ? this.value / this.max : -1;
    }
  }
  class HTMLMeterElement extends HTMLProgressElement {
    get min() {
      return +this.attrs.min || 0;
    }
    set min(n) {
      this.setAttribute('min', n);
    }
    get max() {
      return Math.max(this.min, Number(this.attrs.max ?? 1));
    }
    set max(n) {
      this.setAttribute('max', n);
    }
    get value() {
      return Math.min(this.max, Math.max(this.min, +this.attrs.value || 0));
    }
    set value(n) {
      this.setAttribute('value', n);
    }
  }
  Object.assign(globalThis, {
    HTMLElement,
    HTMLUnknownElement,
    HTMLMediaElement,
    HTMLTrackElement,
    HTMLDialogElement,
    HTMLTemplateElement,
    HTMLMeterElement,
    HTMLProgressElement,
    HTMLOutputElement,
  });
  for (const [tag, name] of Object.entries({
    slot: 'Slot',
    time: 'Time',
    data: 'Data',
    a: 'Anchor',
    ol: 'OList',
    input: 'Input',
    textarea: 'TextArea',
    select: 'Select',
    option: 'Option',
    form: 'Form',
    label: 'Label',
    button: 'Button',
    datalist: 'DataList',
    fieldset: 'FieldSet',
    output: 'Output',
    progress: 'Progress',
    meter: 'Meter',
    picture: 'Picture',
    img: 'Image',
    source: 'Source',
    script: 'Script',
    iframe: 'IFrame',
    template: 'Template',
    details: 'Details',
    dialog: 'Dialog',
    video: 'Video',
    audio: 'Audio',
    track: 'Track',
    canvas: 'Canvas',
  })) {
    const key = 'HTML' + name + 'Element',
      parent = ['audio', 'video'].includes(tag) ? HTMLMediaElement : HTMLElement;
    const ctor = (globalThis[key] ??= class extends parent {
      constructor() {
        super(tag);
      }
    });
    interfaces.set(tag, ctor.prototype);
  }
  function decorate(el, tag) {
    Object.setPrototypeOf(
      el,
      interfaces.get(tag) ??
        (knownTags.has(tag) || tag.includes('-') ? HTMLElement : HTMLUnknownElement).prototype,
    );
  }
  class SVGElement extends Element {}
  class SVGTextContentElement extends SVGElement {
    getNumberOfChars() {
      const text = this.textContent;
      return (this.closest('[xml:space="preserve"]') ? text : text.trim().replace(/[ \r\n\t]+/g, ' ')).length;
    }
  }
  function svgElement(el) {
    Object.setPrototypeOf(
      el,
      ['text', 'tspan', 'textPath'].includes(el.localName)
        ? SVGTextContentElement.prototype
        : SVGElement.prototype,
    );
  }
  Object.assign(globalThis, { SVGElement, SVGTextContentElement });
  function namespace(el, parent) {
    const tag = el.localName;
    const ns =
      tag === 'svg'
        ? svgNS
        : tag === 'math'
          ? mathNS
          : parent?.localName !== 'foreignobject'
            ? parent?.namespaceURI
            : null;
    if (ns === svgNS || ns === mathNS) {
      el.namespaceURI = ns;
      el.tagName = tag;
      if (ns === svgNS) svgElement(el);
      else Object.setPrototypeOf(el, Element.prototype);
    }
  }
  function reflect(proto, keys) {
    for (const key of keys.split(' '))
      Object.defineProperty(proto, key, {
        get() {
          return this.attrs[key.toLowerCase()] ?? '';
        },
        set(v) {
          this.setAttribute(key, v);
        },
      });
  }
  reflect(
    HTMLElement.prototype,
    'accessKey dateTime autocomplete dirName wrap formAction formEnctype formMethod formTarget enctype target rel',
  );
  reflect(HTMLMediaElement.prototype, 'preload');
  reflect(HTMLVideoElement.prototype, 'poster');
  for (const proto of [HTMLImageElement.prototype, HTMLSourceElement.prototype])
    reflect(proto, 'srcset sizes');
  for (const key of [
    'open',
    'reversed',
    'noValidate',
    'formNoValidate',
    'loop',
    'controls',
    'muted',
    'autoplay',
  ])
    Object.defineProperty(HTMLElement.prototype, key, {
      get() {
        return this.hasAttribute(key);
      },
      set(v) {
        if (v) this.setAttribute(key, '');
        else this.removeAttribute(key);
      },
    });
  for (const k of ['async', 'defer'])
    Object.defineProperty(HTMLScriptElement.prototype, k, {
      get() {
        return this.hasAttribute(k);
      },
      set(v) {
        if (v) this.setAttribute(k, '');
        else this.removeAttribute(k);
      },
    });
  for (const key of ['minLength', 'maxLength'])
    Object.defineProperty(HTMLElement.prototype, key, {
      get() {
        return /^\d+$/.test(this.attrs[key.toLowerCase()]) ? +this.attrs[key.toLowerCase()] : -1;
      },
      set(n) {
        if (n < 0) bad('IndexSizeError');
        this.setAttribute(key, Math.floor(n));
      },
    });
  for (const key of [
    'oninput',
    'onchange',
    'oninvalid',
    'onerror',
    'onclick',
    'onfocus',
    'onblur',
    'onload',
    'onsubmit',
    'onreset',
  ])
    HTMLElement.prototype[key] = null;
  for (const [proto, key, k] of [
    [HTMLAnchorElement.prototype, 'relList', 'rel'],
    [HTMLIFrameElement.prototype, 'sandbox', 'sandbox'],
  ])
    Object.defineProperty(proto, key, {
      get() {
        const el = this,
          tokens = () => el.getAttribute(k)?.split(/\s+/).filter(Boolean) || [];
        return {
          get value() {
            return el.getAttribute(k) || '';
          },
          set value(v) {
            el.setAttribute(k, v);
          },
          get length() {
            return tokens().length;
          },
          add(...v) {
            this.value = [...new Set([...tokens(), ...v])].join(' ');
          },
          remove(...v) {
            this.value = tokens()
              .filter((t) => !v.includes(t))
              .join(' ');
          },
          contains(t) {
            return tokens().includes(t);
          },
          [Symbol.iterator]() {
            return tokens()[Symbol.iterator]();
          },
          toString() {
            return this.value;
          },
        };
      },
      set(v) {
        this.setAttribute(k, v);
      },
    });
  Object.defineProperties(HTMLElement.prototype, {
    translate: {
      get() {
        return this.hasAttribute('translate')
          ? this.attrs.translate !== 'no'
          : (this.parentElement?.translate ?? true);
      },
      set(v) {
        this.setAttribute('translate', v ? 'yes' : 'no');
      },
    },
    contentEditable: {
      get() {
        const s = this.attrs.contenteditable;
        return s === '' ? 'true' : ['true', 'false', 'plaintext-only'].includes(s) ? s : 'inherit';
      },
      set(v) {
        if (v === 'inherit') this.removeAttribute('contenteditable');
        else if (['true', 'false', 'plaintext-only'].includes(String(v)))
          this.setAttribute('contenteditable', v);
        else bad('SyntaxError');
      },
    },
    isContentEditable: {
      get() {
        return this.contentEditable === 'inherit'
          ? (this.parentElement?.isContentEditable ?? this.ownerDocument.designMode === 'on')
          : this.contentEditable !== 'false';
      },
    },
  });
  Object.assign(Element.prototype, {
    insertAdjacentElement(where, el) {
      switch (String(where).toLowerCase()) {
        case 'afterbegin':
          return this.insertBefore(el, this.firstChild);
        case 'beforeend':
          return this.appendChild(el);
        case 'beforebegin':
          return this.parentNode?.insertBefore(el, this) ?? null;
        case 'afterend':
          return this.parentNode?.insertBefore(el, this.nextSibling) ?? null;
        default:
          bad('SyntaxError');
      }
    },
    insertAdjacentText(where, s) {
      this.insertAdjacentElement(where, text(s));
    },
    insertAdjacentHTML(where, s) {
      const frag = this.ownerDocument.createDocumentFragment();
      frag.append(...parse(s));
      this.insertAdjacentElement(where, frag);
    },
  });
