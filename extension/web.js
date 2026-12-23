'use strict';

// For keys of any website. Does nothing at all unless a request is open.
(() => {
  const APPLE = 'https://appstoreconnect.apple.com';
  const UUID = /\b[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}\b/;
  const SHOWN = 4;
  // The button that creates the key. Whatever a request asks for, Keyferry
  // presses no other one.
  const CREATE = /\b(generate|create|issue|erstellen|erzeugen|generieren)\b/i;
  const ADD = /\b(add|new|hinzufügen|anlegen)\b/i;
  const KEY = /\b(tokens?|(api|access|secret)?[ -]?keys?|secrets?|credentials?|schlüssel)\b/i;
  const NEVER = /\b(delete|remove|revoke|cancel|pay|buy|order|transfer|upgrade|subscribe|invite)\b/i;
  const COUNTDOWN = 3;
  const SETTLE = 400;
  const LOAD_LIMIT = 6000;
  const panel = globalThis.keyferryPanel;

  const send = async (message) => {
    try {
      return (await chrome.runtime.sendMessage(message)) ?? { ok: false };
    } catch {
      return { ok: false };
    }
  };

  let request;
  let form;
  let pattern;
  let keys = [];
  let busy = false; // A question or a result is on the panel.
  let issuer;
  let shown = false;
  let observer;
  let loaded = false; // Before that, many websites do not notice what is entered.
  let auto = false; // Full auto is on, and the human has not stopped it.
  let created = false; // The key was asked for, on this page or the one before.
  let counting = false;
  const old = new Set(); // Keys that were there before.

  async function start() {
    for (const pause of [0, 300, 1000, 2500]) {
      if (pause) await new Promise((resolve) => setTimeout(resolve, pause));
      const reply = await send({ type: 'current' });
      if (reply.ok) {
        request = reply.request;
        break;
      }
    }
    if (!request?.host) return;
    form = new globalThis.KeyferryForm(location.hostname === request.host ? request.fill : {});
    pattern = new RegExp(request.pattern, 'g');
    auto = request.auto === true;
    created = request.created === true;
    if (auto) {
      document.addEventListener('click', (event) => {
        // A first "New key" often only opens the form.
        if (event.isTrusted && form.found && buttons().includes(event.target.closest?.('button,input,[role=button]'))) void submitted();
      }, true);
    }
    let waiting = false;
    const look = () => {
      if (waiting || busy) return;
      waiting = true;
      setTimeout(() => { waiting = false; if (!busy) update(); }, 150);
    };
    observer = new MutationObserver((changes) => {
      if (changes.some(({ addedNodes, target }) => !panel.contains(target) && ![...addedNodes].some(panel.contains))) look();
    });
    observer.observe(document, { subtree: true, childList: true, characterData: true, attributes: true });
    document.addEventListener('input', look, true);
    look();
    const ready = () => setTimeout(() => { loaded = true; look(); }, SETTLE);
    if (document.readyState === 'complete') ready();
    else {
      addEventListener('load', ready, { once: true });
      setTimeout(ready, LOAD_LIMIT);
    }
  }

  function update() {
    if (!document.body) return;
    const { changed, again } = loaded ? form.run(document) : { changed: false, again: false };
    if (again) setTimeout(() => { if (!busy) update(); }, globalThis.KeyferryForm.PAUSE + 50);
    const found = search();
    if (auto && !created) {
      found.forEach((key) => old.add(key));
      const button = form.complete ? createButton() : undefined;
      if (button) return void create();
    }
    const fresh = found.filter((key) => !old.has(key));
    if (auto && created && fresh.length === 1) return void save(fresh[0]);
    if (location.origin === APPLE) void tellIssuer();
    const same = found.length === keys.length && found.every((key, i) => key === keys[i]);
    if (same && !changed && shown) return;
    keys = found;
    ask();
  }

  function buttons() {
    const label = (button) => (button.value || button.textContent || button.getAttribute('aria-label') || '').trim();
    const usable = [...document.querySelectorAll('button,input[type=submit],[role=button]')].filter((button) =>
      !button.disabled && button.getAttribute('aria-disabled') !== 'true' && button.checkVisibility() &&
      label(button).length <= 40 && !NEVER.test(label(button)));
    const named = usable.filter((button) =>
      (CREATE.test(label(button)) || ADD.test(label(button))) && KEY.test(label(button)));
    if (named.length) return named;
    // Just "Create" will do on a page that is about keys.
    return KEY.test(location.pathname.replace(/[^a-z]+/gi, ' ')) ? usable.filter((button) => CREATE.test(label(button))) : [];
  }

  function createButton() {
    const found = buttons();
    return found.length === 1 ? found[0] : undefined;
  }

  // Remembered outside of this page, so a reload does not create a second key.
  async function submitted() {
    created = true;
    return (await send({ type: 'created', request_id: request.request_id })).ok;
  }

  async function create() {
    if (counting) return;
    counting = true;
    busy = true;
    const stop = () => { auto = false; counting = false; ask(); };
    for (let left = COUNTDOWN; left > 0; left--) {
      panel.show({
        title: `Creating the key in ${left} …`,
        lines: [Object.entries(request.fill).map(([label, value]) => `${label}: ${value}`).join(', ')],
        buttons: [['Stop', stop]],
      });
      await new Promise((resolve) => setTimeout(resolve, 1000));
      if (!auto) return;
    }
    counting = false;
    const button = form.complete ? createButton() : undefined;
    if (button && (await submitted())) button.click();
    ask();
  }

  // Keys whose shape gives them away, in the text and in fields that show them.
  function search() {
    const texts = [document.body.innerText];
    for (const field of document.querySelectorAll('input:not([type=hidden],[type=password]),textarea')) {
      texts.push(field.value);
    }
    const found = new Set(texts.flatMap((text) => text.match(pattern) ?? []));
    return [...found].slice(0, SHOWN);
  }

  function ask() {
    shown = true;
    busy = false;
    const rest = form.rest.map(([label, value]) => `${label}: ${value}`);
    panel.show({
      title: `Your AI needs a key from ${request.host}`,
      lines: [
        ...(rest.length ? [`Please set yourself: ${rest.join(', ')}`] : []),
        keys.length
          ? 'Is it one of these? Your AI only gets the name.'
          : (location.hostname === request.host ? '' : 'Sign in if you have to. ') +
            (auto && created
              ? 'Keyferry saves the new key as soon as it appears. If the page asks for a password or a code, enter it. ' +
                'If nothing happens, copy the key and click “Save copied key”.'
              : 'Check the form and create the key. Then copy it and click “Save copied key”. ' +
                'A key file you download here goes into the vault on its own.'),
      ],
      keys: keys.map((key) => [`${key.slice(0, 12)}…`, () => save(key)]),
      buttons: [['Save copied key', savePasted], ['Move aside', panel.move], ['Cancel request', cancel]],
    });
  }

  function savePasted() {
    const text = panel.pasted().trim();
    if (!text) {
      busy = true;
      panel.show({ title: 'Nothing copied yet', lines: ['Copy the key on this page first.'], buttons: [['Back', ask]] });
    } else if (/^\S{16,}$/.test(text) || text.includes('PRIVATE KEY-----')) {
      void save(text, true);
    } else {
      busy = true;
      panel.show({
        title: 'Is this the key?',
        lines: [`What you copied last does not look like one: ${text.length} characters${/\s/.test(text) ? ' with spaces' : ''}.`],
        buttons: [['Save it', () => save(text, true)], ['Back', ask]],
      });
    }
  }

  async function save(value, copied = false) {
    busy = true;
    panel.show({ title: 'Saving the key …' });
    const reply = await send({ type: 'capture', request_id: request.request_id, value });
    if (reply.ok) {
      if (copied) panel.emptyClipboard();
      end(`Saved as ${request.name}`, 'Your AI only knows the name. This page closes in a moment.');
    } else {
      panel.show({ title: 'Key not saved', lines: [reply.message || 'Keyferry cannot be reached.'], buttons: [['Back', ask]] });
    }
  }

  async function cancel() {
    busy = true;
    const reply = await send({ type: 'cancel', request_id: request.request_id });
    if (reply.ok) end('Request cancelled', 'You can close this page.');
    else panel.show({ title: 'Could not cancel', lines: ['Just close this page.'] });
  }

  function end(title, line) {
    observer.disconnect();
    panel.show({ title, lines: [line] });
  }

  // Commands need Apple's issuer ID next to the key. It is no secret.
  async function tellIssuer() {
    const text = document.body.innerText;
    const at = text.search(/issuer id/i);
    const id = at < 0 ? null : text.slice(at, at + 200).match(UUID)?.[0];
    if (!id || id === issuer) return;
    issuer = id;
    const reply = await send({ type: 'issuer', request_id: request.request_id, issuer: id });
    if (!reply.ok) issuer = null;
  }

  void start();
})();
