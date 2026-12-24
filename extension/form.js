'use strict';

// Fills in the fields an agent named, by the label a human reads: inputs, menus,
// radio buttons and lists of checkboxes, also those that a website built itself.
//
// It remembers no success. Every pass compares what the page shows with what was
// asked for and does the next thing that is missing. So a menu that closed, a form
// that was drawn again or a page that was loaded again only costs another pass.
// What the human changes stays the way the human wants it. It never submits and
// never touches passwords.
globalThis.KeyferryForm = class KeyferryForm {
  static CONTROLS =
    'input:not([type=hidden],[type=password],[type=file],[type=submit],[type=button],[type=image],[type=reset]),textarea,select';
  static SWITCHES = '[role=checkbox]:not(input),[role=switch]:not(input)';
  static ITEMS = '[role=menuitemcheckbox],[role=menuitemradio],[role=checkbox],[role=radio],[role=switch],button[aria-pressed]';
  static MENUS = '[role=combobox],[aria-haspopup=listbox],[aria-haspopup=menu],[aria-haspopup=dialog][aria-expanded]';
  static GROUPS = '[role=radiogroup],[role=group],[role=menu],[role=listbox],fieldset,details';
  static AROUND = 'dialog,[role=dialog],[role=alertdialog],[aria-modal=true]';
  // An option that only makes the real choice appear.
  static NARROW = /^(only )?(select(ed)?|specific|choose|custom)\b/;
  // How long the page gets to react, longer each time. Afterwards it is stuck, and
  // looked at now and then.
  static PAUSES = [400, 700, 1200, 2000, 3000];
  static REST = 8000;
  // A change so soon after the human used a field was theirs.
  static TOUCHED = 2500;
  // See KeyferryDom.press. The real click twice, because pages often wake up late.
  static WAYS = [0, 0, 1, 2, 0];
  static OPTION = '[role=option],[role=menuitemradio],[role=menuitemcheckbox],[role=listbox],[role=menu]';

  // Words that change what a choice means. A match that brings one along is none.
  static TRICKY = /^(no|not|none|never|without|except|all|any|every|full|admin|write|delete|unlimited|kein|keine|alle|nie|ohne)$/;

  #fields = [];
  #offers = new Map(); // name of a menu → what it offered while it was open

  constructor(fill) {
    this.update(fill);
  }

  // The agent corrected its request. The rest goes on where it is.
  update(fill) {
    const before = new Map(this.#fields.map((field) => [field.label, field]));
    this.#fields = Object.entries(fill).map(([label, value]) => {
      const old = before.get(label);
      return { ...(old?.value === value ? old : { label, value }), tries: 0, next: 0 };
    });
  }

  // Something was in the way, such as the human. That was no real try.
  retry() {
    for (const field of this.#fields) Object.assign(field, { tries: 0, next: 0 });
  }

  // The page goes on to its next step. What is set need not stay on the page.
  goOn() {
    for (const field of this.#fields) if (field.done) field.behind = true;
  }

  // The human used something on the page, right now. If a field changes soon after, that
  // was them. Later the element can be gone, or its menu closed.
  touch(target) {
    for (const field of this.#fields) {
      if (field.element?.isConnected && KeyferryForm.#by(target, field.element)) field.touchedAt = Date.now();
    }
  }

  // Nothing was named, so nothing can be missing.
  get empty() { return this.#fields.length === 0; }
  get #open() { return this.#fields.filter((field) => !field.done && !field.human); }
  // What is still to be set, as [label, value].
  get rest() { return this.#open.map(({ label, value }) => [label, value]); }
  // For the human: what was asked for and how far it is.
  get list() {
    return this.#fields.map(({ label, value, done, human }) => ({ label, value, state: human ? 'human' : done ? 'done' : 'open' }));
  }
  // Fields that the human set to something else.
  get human() { return this.#fields.filter((field) => field.human).map((field) => field.label); }
  // Whether any of the fields is on this page, and not behind another button.
  get here() { return this.#fields.some((field) => field.element?.isConnected); }
  get missingHere() { return this.#open.some((field) => field.element?.isConnected); }
  get found() { return this.empty || this.#fields.some((field) => field.done || field.element?.isConnected); }
  // Everything is the way the agent asked for it, right now.
  get complete() { return !this.empty && this.#fields.every((field) => field.done && !field.human); }
  // Everything is set, perhaps to something the human prefers.
  get ready() { return !this.empty && this.#open.length === 0; }
  // No field gets anywhere any more without a correction.
  get stuck() { return this.#open.length > 0 && this.#open.every((field) => field.still || field.tries >= KeyferryForm.PAUSES.length); }

  // The window or form that holds the fields.
  get scope() {
    const at = this.#fields.map((field) => field.element).filter((element) => element?.isConnected).at(-1);
    return at && (KeyferryDom.closest(at, KeyferryForm.AROUND) ?? KeyferryDom.closest(at, 'form'));
  }

  // Compares and does what comes next. `hold` only looks. Returns whether anything
  // changed, and whether to look again soon.
  run(root, { hold = false, hidden = false } = {}) {
    let changed = false;
    let again = false;
    if (this.empty) return { changed, again };
    const controls = KeyferryForm.controls(root);
    let choices;
    const now = Date.now();
    // One menu at a time: opening the next one closes the first.
    const waiting = this.#fields.find((field) => field.opening && !field.done && now < field.next && field.tries < KeyferryForm.PAUSES.length);
    for (const field of this.#fields) {
      const before = field.done || field.human;
      const seen = this.#look(field, controls, () => (choices ??= KeyferryForm.choices(root)));
      field.element = seen.element ?? (field.element?.isConnected ? field.element : undefined);
      if (seen.set) {
        Object.assign(field, { done: true, human: false, opening: false, tries: 0, next: 0 });
        changed ||= !before;
        continue;
      }
      if (field.human) continue;
      if (field.done && seen.element && now - (field.touchedAt ?? 0) < KeyferryForm.TOUCHED) {
        Object.assign(field, { done: false, human: true });
        changed = true;
        continue;
      }
      if (field.behind && !seen.element) continue;
      changed ||= field.done;
      field.done = false;
      field.problem = seen.problem;
      field.still = !seen.act;
      if (!seen.act) continue;
      if (hold) {
        again = true;
        continue;
      }
      if (now < field.next || (waiting && waiting !== field && seen.opens)) {
        again ||= field.tries < KeyferryForm.PAUSES.length;
        continue;
      }
      field.opening = Boolean(seen.opens);
      // Another way each time, as long as it is the same thing to do.
      field.way = field.doing === seen.doing ? field.way + 1 : 0;
      field.doing = seen.doing;
      seen.act(KeyferryForm.WAYS[field.way % KeyferryForm.WAYS.length]);
      const pause = KeyferryForm.PAUSES[field.tries];
      field.next = Date.now() + (hidden ? 2000 : pause ?? KeyferryForm.REST);
      // Many websites draw nothing in the background, so that is no fault of the way.
      if (!hidden && pause) field.tries += 1;
      again ||= Boolean(pause);
      changed = true;
      if (seen.opens) break;
    }
    return { changed, again };
  }

  // Whether what the human used belongs to this field. The list of a menu often is
  // elsewhere on the page. A box around the field counts if it holds nothing else.
  static #by(touched, element) {
    if (KeyferryDom.holds(element, touched) || [...(element.labels ?? [])].some((label) => KeyferryDom.holds(label, touched))) return true;
    if (KeyferryDom.closest(touched, KeyferryForm.OPTION)) return element.getAttribute('aria-expanded') === 'true';
    return touched.matches?.('label,span,div') && touched.contains(element) &&
      [...touched.querySelectorAll(`${KeyferryForm.CONTROLS},${KeyferryForm.ITEMS},${KeyferryForm.MENUS},button`)].every((other) => element.contains(other));
  }

  // Lists that take a chosen entry out show it next to them.
  static #listed(field, near) {
    return near.some(({ open, box, options }) => {
      const around = !open && box.closest('fieldset,form');
      return around && field.chosen.every((names) => !options.some((option) => option.names[0] === names[0]) &&
        KeyferryDom.plain(around.textContent).includes(names[0]));
    });
  }

  // What the page shows for a field, and how to get it to what was asked for.
  #look(field, controls, choices) {
    const control = KeyferryForm.find(controls, field.label);
    if (control) {
      if (KeyferryForm.holds(control, field.value)) return { set: true, element: control };
      const act = KeyferryForm.setter(control, field.value);
      if (act) return { element: control, act, doing: 'set', problem: field.tries > 1 ? 'resets' : undefined };
    }
    const { choice, options, near, several } = KeyferryForm.match(choices(), field.label, field.value);
    for (const entry of near) {
      if (entry.open && entry.options.length) this.#offers.set(entry.names[0], entry.options.map((option) => option.names[0]));
    }
    const element = choice?.box ?? near[0]?.box ?? control;
    if (options?.every((option) => option.picked()) || field.check?.()) return { set: true, element };
    // A closed menu shows what was chosen, although its entries are gone.
    if (field.chosen && (near.some((entry) => entry.shows?.(field.chosen)) || KeyferryForm.#listed(field, near))) return { set: true, element };
    const problem = several ? 'unclear' : !element ? 'not_here' : options ? (field.tries > 1 ? 'resets' : undefined) : 'no_such_option';
    if (options) {
      return {
        element, problem, opens: Boolean(choice.open), doing: 'pick',
        act: (way) => {
          field.check = () => options.every((option) => option.picked());
          field.chosen = options.map((option) => option.names);
          // Entries of a closed menu often react already. If not, open it first.
          if (field.tries > 0) choice.open?.(way);
          for (const option of options) if (!option.picked()) option.pick(way);
        },
      };
    }
    const narrow = near.flatMap((entry) => entry.options)
      .filter((option) => option.names.some((name) => KeyferryForm.NARROW.test(name)) && !option.picked());
    if (narrow.length === 1) return { element, problem, doing: 'narrow', act: (way) => narrow[0].pick(way) };
    const menu = near.find((entry) => entry.open && (entry.expanded() || !entry.options.length));
    if (menu && !menu.expanded()) {
      // It was open, and nothing in it fits. Only the agent can help.
      const offers = this.#offers.get(menu.names[0]);
      if (offers && !menu.search() && !KeyferryForm.offered({ options: offers.map((name) => ({ names: [name] })) }, field.value)) return { element: menu.box, problem };
      return { element: menu.box, problem, opens: true, doing: 'open', act: menu.open };
    }
    const search = menu?.search();
    if (search) return this.#search(field, menu, search, problem);
    return { element, problem };
  }

  // Long lists show only what fits the text that was typed.
  #search(field, menu, search, problem) {
    const parts = field.parts ??= [field.value];
    if (parts.length === 1 && field.tries >= 2 && field.value.includes(',')) {
      field.parts = field.value.split(',').map((part) => part.trim()).filter(Boolean);
      return this.#search(field, menu, search, problem);
    }
    const got = field.got ??= new Set();
    const wanted = parts.find((part) => !got.has(part));
    if (!wanted) return { set: true, element: menu.box };
    const option = KeyferryForm.best(menu.options, wanted);
    return {
      element: menu.box, problem, opens: true, doing: option ? 'pick' : 'type',
      act: (way) => {
        if (!option) {
          KeyferryForm.write(search, wanted);
          return;
        }
        option.pick(way);
        got.add(wanted);
        field.tries = 0;
        if (search !== menu.box) KeyferryForm.write(search, '');
      },
    };
  }

  static controls(root) {
    return KeyferryDom.all(root, `${KeyferryForm.CONTROLS},${KeyferryForm.SWITCHES}`).filter((control) =>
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
        open: (control.required === true || control.getAttribute('aria-required') === 'true') && KeyferryForm.state(control) === '',
        required: control.required === true || control.getAttribute('aria-required') === 'true',
        options: control.tagName === 'SELECT' ? [...control.options].map((option) => option.textContent.trim())
          : typeof KeyferryForm.state(control) === 'boolean' ? ['yes', 'no'] : [],
      })),
      ...choices.filter(({ box }) => shown(box)).map(({ names, heading, options, box, open }) => ({
        names,
        heading,
        open: !open && options.length > 1 && options.every((option) => option.single && !option.picked()),
        required: box.getAttribute('aria-required') === 'true',
        options: options.length ? options.map((option) => option.text ?? option.names[0]) : this.#offers.get(names[0]) ?? [],
      })),
    ].filter(({ names, heading }) => names.length || heading);
    const count = new Map();
    for (const { names } of all) count.set(names[0], (count.get(names[0]) ?? 0) + 1);
    const fields = all.map(({ names, heading, required, options, open }) => ({
      names, heading, required, open, options: [...new Set(options.filter(Boolean))],
      name: !names.length ? heading : count.get(names[0]) > 1 && heading && heading !== names[0] ? `${heading} › ${names[0]}` : names[0],
    }));
    const about = (label) => {
      for (const way of KeyferryForm.ways(label)) {
        const hits = fields.filter(way);
        if (hits.length) return hits;
      }
      return [];
    };
    const open = this.#open;
    const named = new Set(this.#fields.filter((field) => !open.includes(field)).flatMap(({ label }) => about(label)));
    const not_set = open.flatMap(({ label, problem }) => {
      const hits = about(label);
      hits.forEach((hit) => named.add(hit));
      if (!hits.length) return [{ name: label, options: [], problem: 'not_here' }];
      return hits.map(({ name, options }) => ({
        name: hits.length > 1 ? name : label, options, problem: hits.length > 1 ? 'unclear' : problem ?? 'no_such_option',
      }));
    });
    return { not_set, other_fields: fields.filter((field) => !named.has(field)).map(({ name, options, required, open }) => ({ name, options, required, open })) };
  }

  static byIds(element, attribute) {
    const root = element.getRootNode();
    return (element.getAttribute(attribute) ?? '')
      .split(/\s+/)
      .filter(Boolean)
      .map((id) => root.getElementById?.(id) ?? element.ownerDocument.getElementById(id))
      .filter(Boolean);
  }

  // The words of a label, without the field that may be inside of it. Cards have
  // a title and an explanation, with nothing but a new line between them.
  static wording(label, gap = ' ') {
    const words = [];
    const walk = (node) => {
      if (node.nodeType === 3) words.push(node.data);
      else if (node.nodeType === 1 && !node.matches('select,textarea,script,style,[role=listbox],[role=combobox]')) {
        const block = !KeyferryForm.INLINE.test(node.localName);
        if (block) words.push(gap);
        node.childNodes.forEach(walk);
        if (block) words.push(gap);
      }
    };
    label.childNodes.forEach(walk);
    return words.join('');
  }
  // The title of a card and what the agent gets to read: "title (explanation)".
  static card(node) {
    const parts = KeyferryForm.wording(node, '\n').split('\n').map(KeyferryDom.plain).filter(Boolean);
    return parts.length > 1 ? { title: parts[0], text: `${parts[0]} (${parts.slice(1).join(' ')})` } : {};
  }
  static INLINE = /^(a|abbr|b|bdi|bdo|cite|code|em|font|i|kbd|label|mark|s|small|span|strong|sub|sup|svg|u|wbr)$/;

  // Text right above or in front of a field that has no proper label.
  static beside(control) {
    for (let at = control, up = 0; at && up < 3; at = at.parentElement, up += 1) {
      const before = at.previousElementSibling;
      if (!before) continue;
      if (before.matches('input,select,textarea,button') || before.querySelector('input,select,textarea,button')) return '';
      const text = before.textContent.trim();
      return text.length <= 60 ? text : '';
    }
    return '';
  }

  static names(control) {
    const labelled = KeyferryForm.byIds(control, 'aria-labelledby').map((label) => KeyferryForm.wording(label));
    const proper = [
      ...[...(control.labels ?? [])].map((label) => KeyferryForm.wording(label)),
      ...labelled,
      labelled.join(' '),
      control.getAttribute('aria-label'),
    ];
    const text = control.matches(KeyferryForm.CONTROLS) && !['radio', 'checkbox'].includes(control.type);
    return [
      ...proper,
      ...(proper.some((name) => name?.trim()) || !text ? [] : [KeyferryForm.beside(control)]),
      control.getAttribute('placeholder'),
      control.getAttribute('name'),
    ].map(KeyferryDom.plain).filter(Boolean);
  }

  // An exact label wins. A label that only begins the same must be the only one.
  static find(controls, label) {
    const { wanted, heading } = KeyferryForm.split(label);
    if (heading) controls = controls.filter((control) => KeyferryForm.heading(control) === heading);
    const exact = controls.filter((control) => KeyferryForm.names(control).includes(wanted));
    if (exact.length) return exact.find((control) => control.checkVisibility()) ?? exact[0];
    const close = controls.filter((control) =>
      KeyferryForm.names(control).some((name) => name.startsWith(`${wanted} `)));
    return close.length === 1 ? close[0] : undefined;
  }

  static state(control) {
    if (control.matches(KeyferryForm.SWITCHES)) return control.getAttribute('aria-checked') === 'true';
    return control.type === 'checkbox' || control.type === 'radio' ? control.checked : control.value;
  }

  static ON = /^(yes|true|on|ja)$/i;
  static OFF = /^(no|false|off|nein)$/i;

  // "90 days" also fits a field for a date.
  static wantedText(control, value) {
    const span = control.type === 'date' && value.match(/^(\d{1,4}) ?(day|tag|week|woche|month|monat|year|jahr)/i);
    if (!span) return value;
    const date = new Date();
    const count = Number(span[1]);
    const unit = span[2].toLowerCase();
    if (/day|tag/.test(unit)) date.setDate(date.getDate() + count);
    else if (/week|woche/.test(unit)) date.setDate(date.getDate() + 7 * count);
    else if (/month|monat/.test(unit)) date.setMonth(date.getMonth() + count);
    else date.setFullYear(date.getFullYear() + count);
    return [date.getFullYear(), date.getMonth() + 1, date.getDate()].map((part) => String(part).padStart(2, '0')).join('-');
  }

  static option(control, value) {
    return KeyferryForm.best([...control.options].filter((option) => !option.disabled)
      .map((option) => ({ option, names: [KeyferryDom.plain(option.textContent), KeyferryDom.plain(option.value)].filter(Boolean) })), value)?.option;
  }

  static holds(control, value) {
    const state = KeyferryForm.state(control);
    if (typeof state === 'boolean') return (state ? KeyferryForm.ON : KeyferryForm.OFF).test(value);
    if (control.tagName === 'SELECT') return KeyferryForm.option(control, value)?.selected === true;
    // Some websites write it their own way: "My key" becomes "my-key".
    const bare = (text) => text.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, '');
    const wanted = KeyferryForm.wantedText(control, value);
    return state === wanted || (bare(wanted) !== '' && bare(state) === bare(wanted));
  }

  // How to set it, if the value fits the field at all.
  static setter(control, value) {
    if (typeof KeyferryForm.state(control) === 'boolean') {
      return KeyferryForm.ON.test(value) || KeyferryForm.OFF.test(value) ? (way) => (way ? KeyferryDom.press(control, way) : control.click()) : undefined;
    }
    if (control.tagName !== 'SELECT') return () => KeyferryForm.write(control, KeyferryForm.wantedText(control, value));
    const option = KeyferryForm.option(control, value);
    return option && (() => KeyferryForm.write(control, option.value));
  }

  // Frameworks replace the setter on the element; the one of its class still works.
  // Many check a field only once it was entered and left.
  static write(control, value) {
    const tell = (type, make = FocusEvent, more = {}) => control.dispatchEvent(new make(type, { composed: true, ...more }));
    tell('focus');
    tell('focusin', FocusEvent, { bubbles: true });
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(control), 'value').set.call(control, value);
    tell('input', InputEvent, { bubbles: true, inputType: 'insertText', data: value });
    tell('change', Event, { bubbles: true });
    tell('blur');
    tell('focusout', FocusEvent, { bubbles: true });
  }

  // --- Choices: one name, several options -----------------------------------

  static choices(root) {
    const groups = new Map();
    const add = (key, box, option) => {
      if (!groups.has(key)) groups.set(key, { box, options: [], names: KeyferryForm.groupNames(box) });
      groups.get(key).options.push(option);
    };
    for (const input of KeyferryDom.all(root, 'input[type=radio],input[type=checkbox]')) {
      if (input.disabled) continue;
      const box = KeyferryDom.closest(input, KeyferryForm.GROUPS);
      if (!box && input.type === 'checkbox') continue;
      const { title, text } = KeyferryForm.card(input.labels?.[0] ?? input);
      const names = [title, ...KeyferryForm.names(input), KeyferryDom.plain(input.value)].filter(Boolean);
      const key = input.type === 'radio' && input.name ? `${input.form?.id}/${input.name}` : box ?? input.parentElement;
      add(key, box ?? input.parentElement, { names, text, single: input.type === 'radio', pick: () => input.click(), picked: () => input.isConnected && input.checked });
    }
    for (const item of KeyferryDom.all(root, KeyferryForm.ITEMS)) {
      if (item.matches('input,[aria-disabled=true],:disabled')) continue;
      const box = item.parentElement && (KeyferryDom.closest(item.parentElement, KeyferryForm.GROUPS) ?? KeyferryForm.together(item));
      if (box) add(box, box, KeyferryForm.item(item));
    }
    const menus = KeyferryDom.all(root, KeyferryForm.MENUS)
      .filter((menu) => !menu.matches(':disabled,[aria-disabled=true]'))
      .map((menu) => KeyferryForm.menu(menu, root));
    return [...groups.values(), ...menus].map((choice) => ({ ...choice, heading: KeyferryForm.heading(choice.box) }));
  }

  // Cards next to each other, although nothing says that they belong together.
  static together(item) {
    const kind = item.matches('[role=radio]') ? '[role=radio]' : item.matches('button[aria-pressed]') ? 'button[aria-pressed]' : undefined;
    if (!kind) return null;
    for (let at = item.parentElement, up = 0; at && up < 3; at = at.parentElement, up += 1) {
      if (at.querySelectorAll(kind).length > 1) return at;
    }
    return null;
  }

  static on(item) {
    return ['aria-checked', 'aria-pressed'].some((name) => item.getAttribute(name) === 'true') || item.getAttribute('data-state') === 'checked';
  }

  static item(item) {
    const { title, text } = KeyferryForm.card(item);
    const names = [title, KeyferryDom.plain(KeyferryForm.wording(item)), ...KeyferryForm.names(item)].filter(Boolean);
    const scope = item.closest('fieldset,form');
    const same = (node) => (KeyferryForm.card(node).title ?? KeyferryDom.plain(KeyferryForm.wording(node))) === names[0];
    return {
      names,
      text,
      single: item.matches('[role=radio],[role=menuitemradio],button[aria-pressed]'),
      pick: (way) => KeyferryDom.press(item, way),
      picked: () => {
        const now = item.isConnected && same(item)
          ? item
          : [...(scope?.querySelectorAll(KeyferryForm.ITEMS) ?? [])].find(same);
        if (now) return KeyferryForm.on(now);
        // Some lists take a chosen entry out and show it somewhere else.
        return Boolean(scope?.isConnected) && KeyferryDom.plain(scope.textContent).includes(names[0]);
      },
    };
  }

  static menu(menu, root) {
    const lists = [...KeyferryForm.byIds(menu, 'aria-controls'), ...KeyferryForm.byIds(menu, 'aria-owns')];
    const expanded = () => menu.getAttribute('aria-expanded') === 'true';
    // Never a plain menuitem: that is a command such as "Delete", not a choice.
    const inside = (list) => [...list.querySelectorAll('[role=option],[role=menuitemradio]')];
    let entries = lists.flatMap(inside);
    if (!entries.length && expanded()) {
      const shown = KeyferryDom.all(root, '[role=listbox],[role=menu]').filter((list) => inside(list).length && KeyferryDom.visible(list));
      if (shown.length === 1) {
        entries = inside(shown[0]);
        lists.push(shown[0]);
      }
    }
    const text = () => {
      if (menu.tagName === 'INPUT') return KeyferryDom.plain(menu.value);
      const copy = menu.cloneNode(true);
      for (const list of copy.querySelectorAll('[role=listbox],[role=menu]')) list.remove();
      return KeyferryDom.plain(copy.textContent);
    };
    // The button may show only the first words of an entry.
    // But "Read" is not "Read and write".
    const more = (rest) => /[&+,/]/.test(rest) || KeyferryForm.words(rest).some((word) => KeyferryForm.TRICKY.test(word) || /^(and|or|und|oder|plus)$/.test(word));
    const says = (name) => {
      const now = text();
      return now !== '' && (now === name || (now.length > 3 && name.startsWith(`${now} `) && !more(name.slice(now.length))));
    };
    return {
      box: menu,
      names: KeyferryForm.names(menu),
      options: entries.filter((entry) => entry.getAttribute('aria-disabled') !== 'true').map((entry) => {
        const names = [KeyferryDom.plain(entry.textContent), KeyferryDom.plain(entry.getAttribute('data-value'))].filter(Boolean);
        return {
          names,
          pick: (way) => KeyferryDom.press(entry, way),
          picked: () => menu.isConnected && (says(names[0]) || (entry.isConnected && KeyferryForm.on(entry))),
        };
      }),
      expanded,
      shows: (chosen) => chosen.every((names) => says(names[0])),
      search: () => (menu.tagName === 'INPUT' ? menu
        : [...lists, menu].map((list) => (list.parentElement ?? list).querySelector('input:not([type=checkbox],[type=radio],[type=hidden])')).find(Boolean)),
      open: (way) => { if (!expanded()) KeyferryDom.press(menu, way); },
    };
  }

  static groupNames(box) {
    const names = KeyferryForm.names(box);
    const legend = box.closest('fieldset')?.querySelector('legend')?.textContent;
    const summary = box.closest('details')?.querySelector('summary')?.textContent;
    return [...names, ...[legend, summary].map(KeyferryDom.plain).filter(Boolean)];
  }

  // The headline that a human would read above it.
  static heading(box) {
    for (let at = box; at && at !== box.ownerDocument.body; at = KeyferryDom.parent(at)) {
      for (let before = at.previousElementSibling; before; before = before.previousElementSibling) {
        const headings = before.matches('h1,h2,h3,h4,h5,h6') ? [before] : [...before.querySelectorAll('h1,h2,h3,h4,h5,h6')];
        if (headings.length) return KeyferryDom.plain(headings.at(-1).textContent);
      }
    }
    return '';
  }

  static words(text) {
    return text.split(/[^\p{L}\p{N}@/._-]+/u).filter(Boolean);
  }

  // The same text, or the only option that begins with it or has all of its words.
  static best(options, text) {
    const wanted = KeyferryDom.plain(text);
    const exact = options.find((option) => option.names.includes(wanted)) ??
      options.find((option) => option.text && wanted.startsWith(`${option.names[0]} (`));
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
    const parts = label.split(/\s[›>]\s/).map(KeyferryDom.plain);
    return parts.length === 2 && parts.every(Boolean) ? { heading: parts[0], wanted: parts[1] } : { wanted: KeyferryDom.plain(label) };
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
      if (hits.length === 1) return { ...hits[0], near: [...near, hits[0].choice] };
      if (hits.length > 1) return { near: [], several: true };
      near.push(...named.filter((choice) => !near.includes(choice)));
    }
    return { near };
  }
};
