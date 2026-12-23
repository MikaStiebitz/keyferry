'use strict';

// Fills in the fields an agent named, by the label a human reads: inputs, menus,
// radio buttons and lists of checkboxes, also those that a website built itself.
// It never submits, never touches passwords, and leaves a field alone once it is set.
globalThis.KeyferryForm = class KeyferryForm {
  static CONTROLS =
    'input:not([type=hidden],[type=password],[type=file],[type=submit],[type=button],[type=image],[type=reset]),textarea,select';
  static SWITCHES = '[role=checkbox]:not(input),[role=switch]:not(input)';
  static ITEMS = '[role=menuitemcheckbox],[role=menuitemradio],[role=checkbox],[role=radio],[role=switch]';
  static MENUS = '[role=combobox],[aria-haspopup=listbox],[aria-haspopup=menu]';
  static GROUPS = '[role=radiogroup],[role=group],[role=menu],[role=listbox],fieldset,details';
  // An option that only makes the real choice appear.
  static NARROW = /^(only )?(select(ed)?|specific|choose|custom)\b/;
  static TRIES = 3;
  static PAUSE = 400;

  #open;
  #done = new Map(); // label → whether it is still set
  #tries = new Map(); // label → how often, and when last

  constructor(fill) {
    this.#open = new Map(Object.entries(fill));
  }

  // What is still for the human to set, as [label, value].
  get rest() {
    return [...this.#open];
  }

  // Whether the form is on this page at all, and not behind another button.
  get found() {
    return this.#done.size > 0 || this.#open.size === 0;
  }

  // Everything that was asked for is set, right now.
  get complete() {
    return this.#open.size === 0 && this.#done.size > 0 && [...this.#done.values()].every((check) => check());
  }

  // Returns whether anything changed, and whether to look again soon.
  run(root) {
    let changed = false;
    let again = false;
    if (this.#open.size === 0) return { changed, again };
    const controls = [...root.querySelectorAll(`${KeyferryForm.CONTROLS},${KeyferryForm.SWITCHES}`)].filter(
      (control) => !control.disabled && control.getAttribute('aria-disabled') !== 'true' && !control.readOnly && control.getAttribute('role') !== 'combobox',
    );
    let choices;
    for (const [label, value] of this.#open) {
      const control = KeyferryForm.find(controls, label);
      if (control && KeyferryForm.set(control, value)) {
        const state = KeyferryForm.state(control);
        this.#finish(label, () => KeyferryForm.state(control) === state);
        changed = true;
        continue;
      }
      choices ??= KeyferryForm.choices(root);
      const result = this.#choose(choices, label, value);
      changed ||= result === 'set';
      again ||= result === 'again';
    }
    return { changed, again };
  }

  #finish(label, check) {
    this.#open.delete(label);
    this.#done.set(label, check);
  }

  #choose(choices, label, value) {
    const { choice, options, near } = KeyferryForm.match(choices, label, value);
    if (options?.every((option) => option.picked())) {
      this.#finish(label, () => options.every((option) => option.picked()));
      return 'set';
    }
    const last = this.#tries.get(label) ?? { count: 0, time: -Infinity, options: null };
    // Some menus take a chosen entry out of the list.
    if (last.options?.every((option) => option.picked())) {
      this.#finish(label, () => last.options.every((option) => option.picked()));
      return 'set';
    }
    const now = Date.now();
    if (now - last.time < KeyferryForm.PAUSE) return 'again';
    const narrow = options ? undefined : near.flatMap((entry) => entry.options)
      .filter((option) => option.names.some((name) => KeyferryForm.NARROW.test(name)) && !option.picked());
    const closed = options ? undefined : near.find((entry) => entry.open && !entry.options.length);
    if (last.count >= KeyferryForm.TRIES || !(options || closed || narrow.length === 1)) return 'none';
    this.#tries.set(label, { count: last.count + 1, time: now, options });
    if (options) {
      // Entries of a closed menu often react already. If not, open it first.
      if (last.count > 0) choice.open?.();
      for (const option of options) if (!option.picked()) option.pick();
    } else if (narrow.length === 1) {
      narrow[0].pick();
    } else {
      closed.open();
    }
    return 'again';
  }

  static plain(text) {
    return (text ?? '').replace(/[\s*:]+/g, ' ').trim().toLowerCase();
  }

  static byIds(element, attribute) {
    return (element.getAttribute(attribute) ?? '')
      .split(/\s+/)
      .filter(Boolean)
      .map((id) => element.ownerDocument.getElementById(id))
      .filter(Boolean);
  }

  static names(control) {
    const labelled = KeyferryForm.byIds(control, 'aria-labelledby').map((label) => label.textContent);
    return [
      ...[...(control.labels ?? [])].map((label) => label.textContent),
      ...labelled,
      labelled.join(' '),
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

  static state(control) {
    if (control.matches(KeyferryForm.SWITCHES)) return control.getAttribute('aria-checked') === 'true';
    return control.type === 'checkbox' || control.type === 'radio' ? control.checked : control.value;
  }

  static set(control, value) {
    if (typeof KeyferryForm.state(control) === 'boolean') {
      const on = /^(yes|true|on)$/i.test(value);
      if (!on && !/^(no|false|off)$/i.test(value)) return false;
      if (KeyferryForm.state(control) !== on) control.click();
      return KeyferryForm.state(control) === on;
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
    KeyferryForm.write(control, next);
    return control.value === next;
  }

  // Frameworks replace the setter on the element; the one of its class still works.
  static write(control, value) {
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(control), 'value').set.call(control, value);
    for (const event of ['input', 'change']) control.dispatchEvent(new Event(event, { bubbles: true }));
  }

  // --- Choices: one name, several options -----------------------------------

  // Self-made menus listen to different events, so they get all of a real click.
  static press(element) {
    const at = { bubbles: true, cancelable: true, composed: true, button: 0 };
    const mouse = { ...at, pointerId: 1, pointerType: 'mouse', isPrimary: true };
    element.dispatchEvent(new PointerEvent('pointerdown', { ...mouse, buttons: 1 }));
    element.dispatchEvent(new MouseEvent('mousedown', { ...at, buttons: 1 }));
    element.dispatchEvent(new PointerEvent('pointerup', mouse));
    element.dispatchEvent(new MouseEvent('mouseup', at));
    element.click();
  }

  static choices(root) {
    const groups = new Map();
    const add = (key, box, option) => {
      if (!groups.has(key)) groups.set(key, { box, options: [], names: KeyferryForm.groupNames(box) });
      groups.get(key).options.push(option);
    };
    for (const input of root.querySelectorAll('input[type=radio],input[type=checkbox]')) {
      if (input.disabled) continue;
      const box = input.closest(KeyferryForm.GROUPS);
      if (!box && input.type === 'checkbox') continue;
      const names = [...KeyferryForm.names(input), KeyferryForm.plain(input.value)].filter(Boolean);
      const key = input.type === 'radio' && input.name ? `${input.form?.id}/${input.name}` : box ?? input.parentElement;
      add(key, box ?? input.parentElement, { names, pick: () => input.click(), picked: () => input.checked });
    }
    for (const item of root.querySelectorAll(KeyferryForm.ITEMS)) {
      if (item.matches('input,[aria-disabled=true]')) continue;
      const box = item.parentElement?.closest(KeyferryForm.GROUPS);
      if (box) add(box, box, KeyferryForm.item(item));
    }
    const menus = [...root.querySelectorAll(KeyferryForm.MENUS)]
      .filter((menu) => !menu.matches(':disabled,[aria-disabled=true]'))
      .map((menu) => KeyferryForm.menu(menu, root));
    return [...groups.values(), ...menus].map((choice) => ({ ...choice, heading: KeyferryForm.heading(choice.box) }));
  }

  static item(item) {
    const names = [KeyferryForm.plain(item.textContent), ...KeyferryForm.names(item)].filter(Boolean);
    const scope = item.closest('fieldset,form');
    const same = (node) => KeyferryForm.plain(node.textContent) === names[0];
    return {
      names,
      pick: () => KeyferryForm.press(item),
      picked: () => {
        const now = item.isConnected && same(item)
          ? item
          : [...(scope?.querySelectorAll(KeyferryForm.ITEMS) ?? [])].find(same);
        if (now) return now.getAttribute('aria-checked') === 'true';
        return Boolean(scope?.isConnected) && KeyferryForm.plain(scope.textContent).includes(names[0]);
      },
    };
  }

  static menu(menu, root) {
    const lists = [...KeyferryForm.byIds(menu, 'aria-controls'), ...KeyferryForm.byIds(menu, 'aria-owns')];
    // Never a plain menuitem: that is a command such as "Delete", not a choice.
    const inside = (list) => [...list.querySelectorAll('[role=option],[role=menuitemradio]')];
    let entries = lists.flatMap(inside);
    if (!entries.length && menu.getAttribute('aria-expanded') === 'true') {
      const shown = [...root.querySelectorAll('[role=listbox],[role=menu]')].filter((list) => inside(list).length);
      if (shown.length === 1) entries = inside(shown[0]);
    }
    const text = () => {
      if (menu.tagName === 'INPUT') return KeyferryForm.plain(menu.value);
      const copy = menu.cloneNode(true);
      for (const list of copy.querySelectorAll('[role=listbox],[role=menu]')) list.remove();
      return KeyferryForm.plain(copy.textContent);
    };
    return {
      box: menu,
      names: KeyferryForm.names(menu),
      options: entries.filter((entry) => entry.getAttribute('aria-disabled') !== 'true').map((entry) => {
        const names = [KeyferryForm.plain(entry.textContent), KeyferryForm.plain(entry.getAttribute('data-value'))]
          .filter(Boolean);
        return { names, pick: () => KeyferryForm.press(entry), picked: () => menu.isConnected && text() === names[0] };
      }),
      open: () => { if (menu.getAttribute('aria-expanded') !== 'true') KeyferryForm.press(menu); },
    };
  }

  static groupNames(box) {
    const names = KeyferryForm.names(box);
    const legend = box.closest('fieldset')?.querySelector('legend')?.textContent;
    const summary = box.closest('details')?.querySelector('summary')?.textContent;
    return [...names, ...[legend, summary].map(KeyferryForm.plain).filter(Boolean)];
  }

  // The headline that a human would read above it.
  static heading(box) {
    for (let at = box; at && at !== box.ownerDocument.body; at = at.parentElement) {
      for (let before = at.previousElementSibling; before; before = before.previousElementSibling) {
        const headings = before.matches('h1,h2,h3,h4,h5,h6') ? [before] : [...before.querySelectorAll('h1,h2,h3,h4,h5,h6')];
        if (headings.length) return KeyferryForm.plain(headings.at(-1).textContent);
      }
    }
    return '';
  }

  // The options that a value names: one, or several with commas between them.
  static offered(choice, value) {
    const pick = (text) => {
      const wanted = KeyferryForm.plain(text);
      const exact = choice.options.filter((option) => option.names.includes(wanted));
      if (exact.length) return exact[0];
      const close = choice.options.filter((option) => option.names.some((name) => name.startsWith(`${wanted} `)));
      return close.length === 1 ? close[0] : undefined;
    };
    const whole = pick(value);
    if (whole) return [whole];
    const parts = value.split(',').map((part) => part.trim()).filter(Boolean).map(pick);
    return parts.length > 1 && parts.every(Boolean) ? parts : undefined;
  }

  // Several choices may carry the same name. The first way of matching that finds
  // the value decides, and only if it finds it once. A wrong right is worse than none.
  static match(choices, label, value) {
    const wanted = KeyferryForm.plain(label);
    const ways = [
      ({ names }) => names.includes(wanted),
      ({ names }) => names.some((name) => name.startsWith(`${wanted} `)),
      ({ heading }) => heading === wanted,
      ({ names }) => names.some((name) => wanted.startsWith(`${name} `)),
    ];
    const near = [];
    for (const way of ways) {
      const named = choices.filter(way);
      const hits = named.map((choice) => ({ choice, options: KeyferryForm.offered(choice, value) }))
        .filter(({ options }) => options);
      if (hits.length === 1) return { ...hits[0], near };
      if (hits.length > 1) return { near: [] };
      near.push(...named.filter((choice) => !near.includes(choice)));
    }
    return { near };
  }
};
