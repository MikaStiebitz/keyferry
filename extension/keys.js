'use strict';

// Finds the new key on a page: by the shape that a service gives its keys, or else
// by how random a value looks in a place where websites show one.
globalThis.KeyferryKeys = class KeyferryKeys {
  static PRIVATE = /-----BEGIN [A-Z ]{0,30}PRIVATE KEY-----/;
  static DATABASE = /^[a-z][a-z0-9+]{2,20}:\/\/[^\s:/@]{0,128}:[^\s@]{6,256}@\S+$/;
  static UUID = /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i;
  static PLACES = 'input:not([type=hidden],[type=password],[type=checkbox],[type=radio]),input[type=password][readonly],textarea,code,pre,kbd,samp,clipboard-copy,[data-clipboard-text],[class*=mono i]';
  // Next to a secret stands what everybody may know.
  static HARMLESS = /\b(id|public|publishable|url|endpoint|name|fingerprint|account|region|bucket)\b/;

  #pattern;

  constructor(pattern) {
    this.#pattern = new RegExp(pattern, 'g');
  }

  // Has the shape of a known service, as a whole.
  known(text) {
    return text.match(this.#pattern)?.[0] === text || KeyferryKeys.PRIVATE.test(text) || KeyferryKeys.DATABASE.test(text);
  }

  // Whether something that was copied can be a key.
  likely(text) {
    return this.known(text) || (/^[\x21-\x7e]{16,8192}$/.test(text) && !/:\/\/|@/.test(text) && /[a-z]/i.test(text) && /\d/.test(text));
  }

  static random(text) {
    if (!/^[\w+/=.~:-]{20,512}$/.test(text) || KeyferryKeys.UUID.test(text) || !/\d/.test(text) || !/[a-z]/i.test(text) ||
      /^[/.]|:\/\/|\.{3}/.test(text)) return false;
    const count = new Map();
    for (const letter of text) count.set(letter, (count.get(letter) ?? 0) + 1);
    let entropy = 0;
    for (const times of count.values()) entropy -= (times / text.length) * Math.log2(times / text.length);
    return entropy >= 3.5;
  }

  // All known shapes, in the text and in fields that show them.
  shaped(root) {
    const places = KeyferryDom.all(root, KeyferryKeys.PLACES).filter((element) => element.childElementCount === 0 || element.matches('code,pre'))
      .flatMap((element) => KeyferryKeys.#content(element).match(this.#pattern) ?? []);
    const found = [...new Set([...places, ...KeyferryDom.texts(root, this.#pattern)])];
    // A key that the page writes in several pieces.
    return found.filter((key) => !found.some((longer) => longer !== key && longer.startsWith(key)));
  }

  static #content(element) {
    return (element.getAttribute('data-clipboard-text') ?? element.value ?? element.getAttribute('value') ?? element.textContent ?? '').trim();
  }

  // Values in the places where websites show a key, with what is written next to them.
  values(root) {
    return KeyferryDom.all(root, KeyferryKeys.PLACES)
      // Not what somebody typed.
      .filter((element) => KeyferryDom.visible(element) && (!element.matches('input,textarea') || element.readOnly || element.disabled))
      .map((element) => ({ value: KeyferryKeys.#content(element), label: KeyferryKeys.label(element) }))
      .filter(({ value }) => this.known(value) || KeyferryKeys.random(value));
  }

  // The value that stands next to this label, whatever it looks like.
  labelled(root, label) {
    const wanted = KeyferryDom.plain(label);
    const hits = KeyferryDom.all(root, KeyferryKeys.PLACES)
      .filter((element) => KeyferryDom.visible(element) && KeyferryKeys.label(element) === wanted)
      .map(KeyferryKeys.#content).filter((value) => value.length >= 8 && !/\s/.test(value));
    return new Set(hits).size === 1 ? hits[0] : undefined;
  }

  // What is written next to a value or its button.
  static label(element) {
    const names = element.matches('input,textarea') ? KeyferryForm.names(element) : [KeyferryDom.plain(element.getAttribute('aria-label'))];
    const named = names.find((name) => name && !/^copy\b|^kopieren/.test(name) && !KeyferryKeys.like(name));
    if (named) return named;
    for (let at = element, up = 0; at && up < 4; at = at.parentElement, up += 1) {
      for (let before = at.previousElementSibling; before; before = before.previousElementSibling) {
        const text = KeyferryDom.plain(before.textContent);
        // A value of its own is no label.
        if (text && text.length <= 60 && !KeyferryKeys.like(text) && !before.matches(KeyferryKeys.PLACES) && !before.querySelector(KeyferryKeys.PLACES)) return text;
        if (text) break;
      }
    }
    return '';
  }

  // Whether a text could hold a key or a part of one.
  static like(text) {
    return text.split(/[^\p{L}\p{N}]+/u).some((part) => part.length >= 28 || (part.length >= 12 && /\d/.test(part) && /\p{L}/u.test(part))) ||
      text.split(/\s+/).some((word) => word.length >= 16 && (word.match(/\d/g) ?? []).length >= 4);
  }

  // Recognizes a value on the next page without keeping it. 32 bits say next to nothing
  // about a key.
  static print(value) {
    let hash = 2166136261;
    for (const letter of value) hash = Math.imul(hash ^ letter.codePointAt(0), 16777619);
    return hash >>> 0;
  }

  static named(found, name) {
    const wanted = KeyferryDom.plain(name);
    const hits = found.filter(({ label }) => label === wanted || label.startsWith(`${wanted} `));
    return new Set(hits.map(({ value }) => value)).size === 1 ? hits[0] : undefined;
  }

  // The one that is the key, if that is clear. `take` is the label that the agent named.
  // `sure` marks values with the shape of a known service. Any other one must not be
  // called something else.
  static choose(found, take) {
    const byValue = [...new Map(found.map((entry) => [entry.value, entry])).values()];
    const hit = take && KeyferryKeys.named(byValue, take);
    if (hit) return hit;
    const wanted = KeyferryDom.plain(take).split(' ').filter(Boolean);
    const other = (label) => KeyferryKeys.HARMLESS.test(label) ||
      (take && label && !label.split(' ').some((word) => wanted.includes(word)));
    if (byValue.length === 1) return byValue[0].sure || !other(byValue[0].label) ? byValue[0] : undefined;
    const secret = byValue.filter(({ label }) => !KeyferryKeys.HARMLESS.test(label));
    return secret.length === 1 ? secret[0] : undefined;
  }
};
