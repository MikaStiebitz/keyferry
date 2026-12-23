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

  // Words that change what a choice means. A match that brings one along is none.
  static TRICKY = /^(no|not|none|never|without|except|all|any|every|full|admin|write|delete|unlimited|kein|keine|alle|nie|ohne)$/;

  #fill = {};
  #open = new Map();
  #done = new Map(); // label → whether it is still set
  #tries = new Map(); // label → how often, and when last
  #seen = new Map(); // name of a menu → what it offered while it was open

  constructor(fill) {
    this.update(fill);
  }

  // The agent corrected its request. What is set already stays.
  update(fill) {
    for (const label of this.#done.keys()) if (fill[label] !== this.#fill[label]) this.#done.delete(label);
    this.#open = new Map(Object.entries(fill).filter(([label]) => !this.#done.has(label)));
    this.#tries.clear();
    this.#fill = { ...fill };
  }

  // Nothing was named, so nothing can be missing.
  get empty() {
    return Object.keys(this.#fill).length === 0;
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
    const controls = KeyferryForm.controls(root);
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

  static controls(root) {
    return [...root.querySelectorAll(`${KeyferryForm.CONTROLS},${KeyferryForm.SWITCHES}`)].filter((control) =>
      !control.disabled && control.getAttribute('aria-disabled') !== 'true' && !control.readOnly &&
      control.getAttribute('role') !== 'combobox');
  }

  // What the agent has to know to correct its request: names and options, never
  // what somebody entered.
  describe(root) {
    const shown = (element) => element.checkVisibility() || [...(element.labels ?? [])].some((label) => label.checkVisibility());
    const choices = KeyferryForm.choices(root);
    const boxes = choices.map(({ box }) => box);
    const single = KeyferryForm.controls(root).filter((control) => shown(control) && control.type !== 'search' &&
      control.type !== 'radio' && !boxes.includes(control) &&
      !(KeyferryForm.state(control) !== control.value && boxes.some((box) => box.matches('[role=menu],[role=listbox],[role=radiogroup]') && box.contains(control))));
    const all = [
      ...single.map((control) => ({
        names: KeyferryForm.names(control),
        heading: KeyferryForm.heading(control),
        required: control.required === true,
        options: control.tagName === 'SELECT' ? [...control.options].map((option) => option.textContent.trim())
          : typeof KeyferryForm.state(control) === 'boolean' ? ['yes', 'no'] : [],
      })),
      ...choices.filter(({ box }) => shown(box)).map(({ names, heading, options, box }) => ({
        names,
        heading,
        required: box.getAttribute('aria-required') === 'true',
        options: options.length ? options.map((option) => option.names[0]) : this.#seen.get(names[0]) ?? [],
      })),
    ].filter(({ names, heading }) => names.length || heading);
    const count = new Map();
    for (const { names } of all) count.set(names[0], (count.get(names[0]) ?? 0) + 1);
    const fields = all.map(({ names, heading, required, options }) => ({
      names, heading, required, options: [...new Set(options.filter(Boolean))],
      name: !names.length ? heading : count.get(names[0]) > 1 && heading && heading !== names[0] ? `${heading} › ${names[0]}` : names[0],
    }));
    const about = (label) => {
      for (const way of KeyferryForm.ways(label)) {
        const hits = fields.filter(way);
        if (hits.length) return hits;
      }
      return [];
    };
    const named = new Set([...this.#done.keys()].flatMap(about));
    const missing = [...this.#open.keys(), ...[...this.#done].filter(([, check]) => !check()).map(([label]) => label)];
    const not_set = missing.flatMap((label) => {
      const hits = about(label);
      hits.forEach((hit) => named.add(hit));
      if (!hits.length) return [{ name: label, options: [], here: false }];
      return hits.map(({ name, options }) => ({ name: hits.length > 1 ? name : label, options, here: true }));
    });
    return { not_set, other_fields: fields.filter((field) => !named.has(field)).map(({ name, options, required }) => ({ name, options, required })) };
  }

  #finish(label, check) {
    this.#open.delete(label);
    this.#done.set(label, check);
  }

  #choose(choices, label, value) {
    const { choice, options, near } = KeyferryForm.match(choices, label, value);
    for (const entry of near) {
      if (entry.open && entry.options.length) this.#seen.set(entry.names[0], entry.options.map((option) => option.names[0]));
    }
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
    const { wanted, heading } = KeyferryForm.split(label);
    if (heading) controls = controls.filter((control) => KeyferryForm.heading(control) === heading);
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
      const options = [...control.options].filter((option) => !option.disabled)
        .map((option) => ({ option, names: [KeyferryForm.plain(option.textContent), KeyferryForm.plain(option.value)].filter(Boolean) }));
      const found = KeyferryForm.best(options, value);
      if (!found) return false;
      next = found.option.value;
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

  static words(text) {
    return text.split(/[^\p{L}\p{N}@/._-]+/u).filter(Boolean);
  }

  // The same text, or the only option that begins with it or has all of its words.
  static best(options, text) {
    const wanted = KeyferryForm.plain(text);
    const exact = options.find((option) => option.names.includes(wanted));
    if (exact) return exact;
    const words = KeyferryForm.words(wanted);
    if (!words.length) return undefined;
    const means = (name) => KeyferryForm.words(name).every((word) => words.includes(word) || !KeyferryForm.TRICKY.test(word));
    for (const way of [
      (name) => name.startsWith(`${wanted} `),
      (name) => { const has = KeyferryForm.words(name); return words.every((word) => has.includes(word)); },
    ]) {
      const close = options.filter((option) => option.names.some((name) => way(name) && means(name)));
      if (close.length) return close.length === 1 ? close[0] : undefined;
    }
    return undefined;
  }

  // "Organizations › Permissions" is the field under that heading.
  static split(label) {
    const parts = label.split(/\s[›>]\s/).map(KeyferryForm.plain);
    return parts.length === 2 && parts.every(Boolean) ? { heading: parts[0], wanted: parts[1] } : { wanted: KeyferryForm.plain(label) };
  }

  static ways(label) {
    const { wanted, heading } = KeyferryForm.split(label);
    if (heading) {
      const under = (choice) => choice.heading === heading;
      return [
        (choice) => under(choice) && choice.names.includes(wanted),
        (choice) => under(choice) && choice.names.some((name) => name.startsWith(`${wanted} `)),
      ];
    }
    return [
      ({ names }) => names.includes(wanted),
      ({ names }) => names.some((name) => name.startsWith(`${wanted} `)),
      ({ heading: above }) => above === wanted,
      ({ names }) => names.some((name) => wanted.startsWith(`${name} `)),
    ];
  }

  // The options that a value names: one, or several with commas between them.
  static offered(choice, value) {
    const pick = (text) => KeyferryForm.best(choice.options, text);
    const whole = pick(value);
    if (whole) return [whole];
    const parts = value.split(',').map((part) => part.trim()).filter(Boolean).map(pick);
    return parts.length > 1 && parts.every(Boolean) ? parts : undefined;
  }

  // Several choices may carry the same name. The first way of matching that finds
  // the value decides, and only if it finds it once. A wrong right is worse than none.
  static match(choices, label, value) {
    const near = [];
    for (const way of KeyferryForm.ways(label)) {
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
