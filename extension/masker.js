'use strict';

// Finds GitHub tokens, or the keys it is given, anywhere in a DOM tree and replaces
// them. The originals stay in memory only, so the page can be restored if nobody
// asked for them.
globalThis.KeyferryMasker = class KeyferryMasker {
  static PATTERN = /(?<![A-Za-z0-9_])github_pat_[A-Za-z0-9_]{36,255}(?![A-Za-z0-9_])/g;
  static MASK = '••••••••••••';

  #records = [];
  #pattern = KeyferryMasker.PATTERN;
  #hint = 'github_pat_';

  static of(value) {
    const masker = new KeyferryMasker();
    masker.#pattern = new RegExp(RegExp.escape(value), 'g');
    masker.#hint = value;
    return masker;
  }

  // Tokens in `skip` stay visible. Returns the distinct tokens masked now.
  scan(root, skip = new Set()) {
    const found = new Set();
    const visit = (node) => {
      if (node.nodeType === 3) this.#text(node, skip, found);
      else if (node.nodeType === 1) this.#element(node, skip, found);
      for (let child = node.firstChild; child; child = child.nextSibling) visit(child);
    };
    visit(root);
    return found;
  }

  // Puts back every place that held `token` and still shows the mask.
  restore(token) {
    const keep = [];
    for (const record of this.#records) {
      if (!record.tokens.has(token)) keep.push(record);
      else if (record.read() === record.masked) record.write(record.original);
    }
    this.#records = keep;
  }

  forget(token) {
    this.#records = this.#records.filter((record) => !record.tokens.has(token));
  }

  #replace(original, skip, found) {
    const tokens = new Set();
    const masked = original.replace(this.#pattern, (token) => {
      if (skip.has(token)) return token;
      tokens.add(token);
      found.add(token);
      return KeyferryMasker.MASK;
    });
    return { masked, tokens };
  }

  #apply(original, read, write, skip, found) {
    if (typeof original !== 'string' || !original.includes(this.#hint)) return;
    const { masked, tokens } = this.#replace(original, skip, found);
    if (tokens.size === 0) return;
    this.#records.push({ original, masked, tokens, read, write });
    write(masked);
  }

  #text(node, skip, found) {
    // Text of one element can be split over neighbouring text nodes; judge the
    // whole run, starting at its first node.
    let first = node;
    while (first.previousSibling?.nodeType === 3) first = first.previousSibling;
    const run = [first];
    while (run.at(-1).nextSibling?.nodeType === 3) run.push(run.at(-1).nextSibling);
    if (run.length === 1) {
      this.#apply(node.data, () => node.data, (v) => { node.data = v; }, skip, found);
      return;
    }
    const parts = run.map((n) => n.data);
    const joined = parts.join('');
    this.#apply(
      joined,
      () => run.map((n) => n.data).join(''),
      (value) => {
        const restoring = value === joined;
        run.forEach((n, i) => { n.data = restoring ? parts[i] : i === 0 ? value : ''; });
      },
      skip,
      found,
    );
  }

  #element(element, skip, found) {
    // The live value first: writing the attribute can change it.
    if (typeof element.value === 'string' && 'defaultValue' in element) {
      this.#apply(element.value, () => element.value, (v) => { element.value = v; }, skip, found);
    }
    for (const { name, value } of [...element.attributes]) {
      this.#apply(
        value,
        () => element.getAttribute(name),
        (v) => element.setAttribute(name, v),
        skip,
        found,
      );
    }
  }
};
