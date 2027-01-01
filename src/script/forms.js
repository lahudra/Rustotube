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
      if (p.hidden || p.attrs['aria-hidden'] === 'true' || /(?:^|;)\s*(?:display\s*:\s*none|visibility\s*:\s*hidden)\b/i.test(p.attrs.style || ''))
        return false;
    return !['hidden', 'password', 'file'].includes(el.type);
  }
  function controls() {
    return body
      .querySelectorAll(fields + ',form,[role=button]')
      .filter(available)
      .slice(0, 160);
  }
  function agentName(e) {
    const labelled = (e.attrs['aria-labelledby'] || '').split(/\s+/).slice(0, 4)
      .map((id) => id && doc.getElementById(id)?.textContent).filter(Boolean).join(' ');
    return (labelled || e.attrs['aria-label'] || e.closest('label')?.textContent ||
        (e.id && e.labels[0]?.textContent) ||
        ((e.localName === 'button' || e.attrs.role === 'button') && e.textContent) ||
        e.placeholder || e.title || e.id || '').trim().replace(/\s+/g, ' ').slice(0, 90);
  }
  function info(e) {
    const label = agentName(e);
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
  let extracted;
  function extract(cmd) {
    // Do not expose input values, hidden descendants, raw attributes or executable content.
    const visible = (node) => available(node) && !node.closest('script,style,template,noscript,textarea,input,[aria-hidden=true]');
    const rows = [];
    let total = 0;
    for (const node of body.querySelectorAll(cmd.css)) {
      if (!visible(node)) continue;
      if (total++ < cmd.from || rows.length >= cmd.limit) continue;
      let text = '';
      const collect = (el) => {
        for (const child of el.childNodes) {
          if (text.length >= 320) break;
          if (child.nodeType === 3) text += ' ' + child.data.slice(0,320);
          else if (child.nodeType === 1 && visible(child)) collect(child);
        }
      };
      collect(node);
      rows.push([node.localName, text.trim().replace(/\s+/g,' ').slice(0,320)]);
    }
    extracted = {total, rows};
  }
  function agentAction(cmd) {
    extracted = undefined;
    try {
      if (cmd.op === 'query') return extract(cmd);
      if (cmd.op !== 'run') return interact(cmd);
      // Bind batch refs once. Removing a control must never retarget its index.
      const initial = controls();
      for (let i = 0; i < cmd.steps.length; i++) {
        interact(cmd.steps[i], initial);
        if (failure) { failure = `step ${i+1}: ${failure}`; break; }
        if (proposal) break;
      }
    } catch { failure = 'Invalid selector or DOM action'; }
  }
  function interact(cmd, initial) {
    let candidates = controls();
    if (cmd.css || cmd.label) {
      candidates = candidates.filter((e) => cmd.css ? e.matches(cmd.css) :
        [agentName(e), e.name].some((s) => s.toLowerCase() === cmd.label.toLowerCase()));
      if (candidates.length !== 1) {
        failure = candidates.length ? 'Ambiguous control' : 'Control not found';
        return;
      }
    }
    const el = initial && cmd.index !== undefined ? initial[cmd.index] : candidates[cmd.index ?? 0];
    if (!el || !candidates.includes(el) || el.disabled || el.closest('fieldset[disabled]')) {
      failure = 'Unavailable control';
      return;
    }
    if (cmd.op === 'focus') return el.focus();
    if (cmd.op === 'hover') {
      for (const type of ['mouseover','mouseenter','mousemove'])
        el.dispatchEvent(new MouseEvent(type, { bubbles: type !== 'mouseenter' }));
      return;
    }
    if (cmd.op === 'check' || cmd.op === 'uncheck') {
      const want = cmd.op === 'check';
      if (el.type !== 'checkbox' && !(want && el.type === 'radio')) { failure = 'Not checkable'; return; }
      if (el.checked !== want) el.click();
      if (el.checked !== want) failure = 'Check cancelled';
      return;
    }
    if (cmd.op === 'press') {
      el.focus();
      const key = cmd.value === 'Space' ? ' ' : cmd.value;
      const fire = type => el.dispatchEvent(Object.assign(new Event(type, {bubbles:true,cancelable:true}), {key,code:cmd.value}));
      if (fire('keydown')) {
        if (key === 'Enter') {
          if (el.localName === 'button' || ['button','submit','reset'].includes(el.type)) el.click();
          else if (el.localName === 'input' && el.form) submit(el.form,null);
        } else if (key === ' ' && (el.localName === 'button' || ['checkbox','radio','button'].includes(el.type))) el.click();
      }
      fire('keyup');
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
      cmd.op !== 'fill' || el.readOnly ||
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
