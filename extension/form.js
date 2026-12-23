'use strict';

// Fills in the fields an agent named, by the label a human reads. It never
// submits, never touches passwords, and touches every field only once.
globalThis.KeyferryForm = class KeyferryForm {
  static CONTROLS =
    'input:not([type=hidden],[type=password],[type=file],[type=submit],[type=button],[type=image],[type=reset]),textarea,select';

  #open;

  constructor(fill) {
    this.#open = new Map(Object.entries(fill));
  }

  // What is still for the human to set, as [label, value].
  get rest() {
    return [...this.#open];
  }

  // Returns whether anything changed.
  run(root) {
    if (this.#open.size === 0) return false;
    const controls = [...root.querySelectorAll(KeyferryForm.CONTROLS)].filter(
      (control) => !control.disabled && !control.readOnly,
    );
    let changed = false;
    for (const [label, value] of this.#open) {
      const control = KeyferryForm.find(controls, label);
      if (control && KeyferryForm.set(control, value)) {
        this.#open.delete(label);
        changed = true;
      }
    }
    return changed;
  }

  static plain(text) {
    return (text ?? '').replace(/[\s*:]+/g, ' ').trim().toLowerCase();
  }

  static names(control) {
    const labelled = (control.getAttribute('aria-labelledby') ?? '')
      .split(/\s+/)
      .filter(Boolean)
      .map((id) => control.ownerDocument.getElementById(id)?.textContent);
    return [
      ...[...(control.labels ?? [])].map((label) => label.textContent),
      ...labelled,
      control.getAttribute('aria-label'),
      control.getAttribute('placeholder'),
      control.getAttribute('name'),
    ].map(KeyferryForm.plain).filter(Boolean);
  }

  // An exact label wins. A label that only begins the same must be the only one.
  static find(controls, label) {
    const wanted = KeyferryForm.plain(label);
    const exact = controls.find((control) => KeyferryForm.names(control).includes(wanted));
    if (exact) return exact;
    const close = controls.filter((control) =>
      KeyferryForm.names(control).some((name) => name.startsWith(`${wanted} `)));
    return close.length === 1 ? close[0] : undefined;
  }

  static set(control, value) {
    if (control.type === 'checkbox' || control.type === 'radio') {
      const on = /^(yes|true|on)$/i.test(value);
      if (!on && !/^(no|false|off)$/i.test(value)) return false;
      if (control.checked !== on) control.click();
      return control.checked === on;
    }
    let next = value;
    if (control.tagName === 'SELECT') {
      const wanted = KeyferryForm.plain(value);
      const option = [...control.options].find(
        (entry) => KeyferryForm.plain(entry.textContent) === wanted || KeyferryForm.plain(entry.value) === wanted,
      );
      if (!option) return false;
      next = option.value;
    }
    // Frameworks replace the setter on the element; the one of its class still works.
    const type = Object.getPrototypeOf(control);
    Object.getOwnPropertyDescriptor(type, 'value').set.call(control, next);
    for (const event of ['input', 'change']) control.dispatchEvent(new Event(event, { bubbles: true }));
    return control.value === next;
  }
};
