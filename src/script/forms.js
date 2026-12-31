  const types =
    'hidden text search password email url tel date month week time datetime-local range color number checkbox radio submit reset button file image'.split(
      ' ',
    );
  const fields = 'input,textarea,select,button';
  function collection(items) {
    items.item = (i) => items[i] ?? null;
    items.namedItem = (s) => items.find((e) => e.id === s || e.name === s) ?? null;
    for (const el of items) for (const n of [el.name, el.id]) if (n && !(n in items)) items[n] = el;
    return items;
  }
  for (const prop of ['disabled', 'readOnly', 'required', 'multiple', 'hidden', 'selected', 'autofocus']) {
    Object.defineProperty(Element.prototype, prop, {
      get() {
        return this.hasAttribute(prop);
      },
      set(v) {
        if (v) this.setAttribute(prop, '');
        else this.removeAttribute(prop);
      },
    });
  }
  function valid(el) {
    const v = el.value,
      num = numberOf(el.type, v),
      numeric = Number.isFinite(num),
      units = numeric ? (num - baseOf(el)) / stepOf(el) : 0;
    let patternMismatch = false;
    if (el.hasAttribute('pattern') && v)
      try {
        patternMismatch = !new RegExp('^(?:' + el.pattern + ')$', 'u').test(v);
      } catch {}
    const flags = {
      patternMismatch,
      customError: !!el._error,
      valueMissing: el.required && (el.type === 'checkbox' || el.type === 'radio' ? !el.checked : !v),
      typeMismatch:
        !!v &&
        ((el.type === 'email' &&
          !v.split(el.multiple ? ',' : /[]/).every((x) => /^[^\s@]+@[^\s@]+$/.test(x.trim()))) ||
          (el.type === 'url' && !/^[a-z][\w+.-]*:\S+$/i.test(v))),
      rangeOverflow: numeric && el.max !== '' && num > numberOf(el.type, el.max),
      rangeUnderflow: numeric && el.min !== '' && num < numberOf(el.type, el.min),
      stepMismatch: numeric && el.step !== 'any' && Math.abs(units - Math.round(units)) > 1e-8,
    };
    flags.valid = !Object.values(flags).some(Boolean);
    return flags;
  }
  let proposal = null,
    failure = '';
  function submit(form, button) {
    if (!form || form.localName !== 'form') return;
    if (!form.noValidate && !button?.formNoValidate && !form.checkValidity()) {
      failure = 'Invalid form';
      return;
    }
    const ev = new Event('submit', { bubbles: true, cancelable: true });
    ev.submitter = button;
    if (!form.dispatchEvent(ev) || !options.agent) return;
    const pairs = [];
    for (const e of form.elements) {
      if (
        !e.name ||
        e.disabled ||
        e.closest('fieldset[disabled]') ||
        ['reset', 'button', 'image'].includes(e.type) ||
        (e.type === 'submit' && e !== button)
      )
        continue;
      if (['password', 'file'].includes(e.type)) {
        failure = 'Sensitive form not supported';
        return;
      }
      if (['checkbox', 'radio'].includes(e.type) && !e.checked) continue;
      pairs.push([e.name, e.value]);
    }
    proposal = [button?.formMethod || form.method || 'get', button?.formAction || form.action, pairs];
  }
  function activate(el) {
    if (el.disabled) return;
    const check = ['checkbox', 'radio'].includes(el.type),
      before = el.checked;
    if (el.type === 'checkbox') el.indeterminate = false;
    if (check) el.checked = el.type === 'radio' || !before;
    if (!el.dispatchEvent(new PointerEvent('click', { bubbles: true, cancelable: true }))) {
      if (check) el.checked = before;
      return;
    }
    if (check) notify(el);
    if (el.type === 'submit') submit(el.form, el);
    if (el.type === 'reset') el.form?.reset();
  }
  function notify(el) {
    for (const type of ['input', 'change']) el.dispatchEvent(new Event(type, { bubbles: true }));
  }
  function available(el) {
    for (let p = el; p; p = p.parentElement)
      if (p.hidden || /(?:^|;)\s*(?:display\s*:\s*none|visibility\s*:\s*hidden)\b/i.test(p.attrs.style || ''))
        return false;
    return !['hidden', 'password', 'file'].includes(el.type);
  }
  function controls() {
    return body
      .querySelectorAll(fields + ',form,[role=button]')
      .filter(available)
      .slice(0, 160);
  }
  function info(e) {
    const label =
      e.attrs['aria-label'] ||
      e.placeholder ||
      e.title ||
      (e.localName === 'button' ? e.textContent : e.closest('label')?.textContent) ||
      e.id;
    return [
      e.localName,
      e.type,
      e.name,
      label.slice(0, 90),
      e.disabled
        ? 'disabled'
        : e.readOnly
          ? 'readonly'
          : ['checkbox', 'radio'].includes(e.type)
            ? e.checked
              ? 'checked'
              : 'unchecked'
            : e.value.slice(0, 80),
      e.localName === 'select'
        ? e.options.slice(0, 16).map((x) => [x.value.slice(0, 60), x.textContent.slice(0, 60)])
        : null,
    ];
  }
  function interact(cmd) {
    const el = controls()[cmd.index];
    if (!el || el.disabled || el.closest('fieldset[disabled]')) {
      failure = 'Unavailable control';
      return;
    }
    if (cmd.op === 'click') {
      el.click();
      return;
    }
    if (cmd.op === 'submit') {
      submit(el.localName === 'form' ? el : el.form, el.type === 'submit' ? el : null);
      return;
    }
    if (
      el.readOnly ||
      !['textarea', 'input', 'select'].includes(el.localName) ||
      ['checkbox', 'radio', 'submit', 'reset', 'button', 'image'].includes(el.type)
    ) {
      failure = 'Not editable';
      return;
    }
    if (el.localName === 'select' && !el.options.some((o) => !o.disabled && o.value === cmd.value)) {
      failure = 'Unknown option';
      return;
    }
    el.focus();
    el.value = cmd.value;
    notify(el);
  }
