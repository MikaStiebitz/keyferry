'use strict';

// For keys of any website. Does nothing at all unless a request is open.
(() => {
  // Chrome may run this twice in a page: by itself, and after an update.
  if (globalThis.keyferryWeb) return;
  globalThis.keyferryWeb = true;

  const APPLE = 'https://appstoreconnect.apple.com';
  const UUID = /\b[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}\b/;
  const SHOWN = 4;
  // The button that creates the key.
  const CREATE = /\b(generate|create|issue|erstellen|erzeugen|generieren)\b/i;
  const ADD = /\b(add|new|hinzufügen|anlegen)\b/i;
  const KEY = /\b(tokens?|(api|access|secret)?[ -]?keys?|secrets?|credentials?|schlüssel)\b/i;
  // Buttons on the way there, if the agent names them.
  const STEP = /\b(next|continue|weiter|fortfahren|advanced|erweitert|more|mehr|configure|select|choose|auswählen|custom|classic|granular|restricted|standard|template|api|developers?|settings|einstellungen|permissions?|berechtigungen|scopes?|get started|integrations?)\b/i;
  // Whatever a request asks for, Keyferry presses none of these.
  const NEVER = /\b(delete|remove|revoke|cancel|pay|buy|order|purchase|checkout|transfer|upgrade|downgrade|subscribe|unsubscribe|invite|disable|deactivate|turn off|rotate|roll|regenerate|reset|publish|deploy|accept|agree|authorize|approve|grant|confirm|log ?out|sign ?out|disconnect|uninstall|archive|send|reveal|show|copy|export|anzeigen|kopieren|löschen|entfernen|widerrufen|abbrechen|bezahlen|kaufen|kündigen|deaktivieren|zurücksetzen|abmelden|zustimmen|akzeptieren|bestätigen)\b/i;
  const PRESSABLE = 'button,input[type=submit],input[type=button],[role=button],[role=tab],[role=menuitem],summary,a[href]';
  const PAYMENT = 'input[autocomplete^=cc-],iframe[src*="js.stripe.com"]';
  const COUNTDOWN = 3;
  const SETTLE = 400;
  const LOAD_LIMIT = 6000;
  const TICK = 1000;
  const ASK_EVERY = 3; // Ticks between two looks at the request.
  const QUIET = 2000; // Nothing has changed for so long: this is as far as it gets.
  const ANSWER = 7000; // How long a website may take to accept a form.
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
  let over = false;
  let observer;
  let ticking;
  let loaded = false; // Before that, many websites do not notice what is entered.
  let auto = false; // Full auto is on, and the human has not stopped it.
  let stopped = false;
  let created = false; // The key was asked for, on this page or the one before.
  let createdAt = 0;
  let opened = false; // A button was pressed that may show a key right away.
  let agreed = true; // Nothing to answer, or a question after the button was answered.
  let changes = true; // Since the last report.
  let counting = false;
  let progress = Date.now();
  let reported;
  let last; // State of the last report.
  const old = new Set(); // Keys that were there before.

  const bare = (host) => host.replace(/^www\./, '');
  const onHost = () => bare(location.hostname) === bare(request.host);

  async function start() {
    for (const pause of [0, 300, 1000, 2500]) {
      if (pause) await new Promise((resolve) => setTimeout(resolve, pause));
      const reply = await current();
      if (reply.ok) {
        request = reply.request;
        break;
      }
    }
    if (!request?.host) return;
    form = new globalThis.KeyferryForm(onHost() ? request.fill : {});
    pattern = new RegExp(request.pattern, 'g');
    auto = request.auto === true;
    created = request.created === true;
    createdAt = Date.now();
    document.addEventListener('click', (event) => {
      // A first "New key" often only opens the form.
      if (auto && !over && event.isTrusted && form.found && !form.empty &&
        buttons().includes(event.target.closest?.('button,input,[role=button]'))) void submitted();
    }, true);
    let waiting = false;
    const look = () => {
      changes = true;
      if (waiting || busy || over) return;
      waiting = true;
      setTimeout(() => { waiting = false; if (!busy && !over) update(); }, 150);
    };
    observer = new MutationObserver((records) => {
      if (records.some(({ addedNodes, target }) => !panel.contains(target) && ![...addedNodes].some(panel.contains))) look();
    });
    observer.observe(document, { subtree: true, childList: true, characterData: true, attributes: true });
    document.addEventListener('input', look, true);
    document.addEventListener('visibilitychange', () => { if (!document.hidden && !over) void follow(); });
    look();
    const ready = () => setTimeout(() => { loaded = true; progress = Date.now(); look(); }, SETTLE);
    if (document.readyState === 'complete') ready();
    else {
      addEventListener('load', ready, { once: true });
      setTimeout(ready, LOAD_LIMIT);
    }
    let ticks = 0;
    ticking = setInterval(() => {
      // An update of the extension cut this script off. The new one takes over.
      if (!chrome.runtime?.id) {
        stop();
        panel.hide();
        return;
      }
      ticks += 1;
      if (ticks % ASK_EVERY === 0) void follow();
      if (!busy) update();
      void report();
    }, TICK);
  }

  const current = () => send({ type: 'current', visible: !document.hidden });

  // The request can change or end while its page is open.
  let following = false;
  async function follow() {
    if (following) return;
    following = true;
    const reply = await current();
    following = false;
    if (over || !reply.ok) return;
    const next = reply.request;
    if (next?.request_id !== request.request_id) {
      if (busy && !counting) return; // The human is about to save or was just told.
      return end('This request has ended', 'If this page still shows the key, add it in the Keyferry app (⌘N).');
    }
    const corrected = next.revision !== request.revision;
    request = next;
    auto = next.auto === true && !stopped;
    if (!corrected) return;
    form.update(onHost() ? next.fill : {});
    changes = true;
    reported = undefined;
    created = next.created === true;
    progress = Date.now();
    shown = false;
    if (!busy) update();
  }

  function update() {
    if (!document.body) return;
    const { changed, again } = loaded ? form.run(document) : { changed: false, again: false };
    if (again) setTimeout(() => { if (!busy && !over) update(); }, globalThis.KeyferryForm.PAUSE + 50);
    if (changed || again) progress = Date.now();
    const found = search();
    if (auto && !created && !opened) found.forEach((key) => old.add(key));
    const fresh = found.filter((key) => !old.has(key));
    if (auto && (created || opened) && fresh.length === 1) return void save(fresh[0]);
    if (auto && loaded && !again && onHost()) {
      if (created) agree();
      else if (step()) return;
    }
    if (location.origin === APPLE) void tellIssuer();
    const same = found.length === keys.length && found.every((key, i) => key === keys[i]);
    if (same && !changed && shown) return;
    keys = found;
    ask();
  }

  // --- What full auto presses -------------------------------------------------

  const label = (button) => (button.value || button.textContent || button.getAttribute('aria-label') || '').replace(/\s+/g, ' ').trim();
  const usable = (button) => !button.disabled && button.getAttribute('aria-disabled') !== 'true' && button.checkVisibility() &&
    label(button) !== '' && label(button).length <= 60 && !NEVER.test(label(button)) &&
    !button.closest('form,dialog,[role=dialog]')?.querySelector(PAYMENT);

  function buttons(root = document) {
    const all = [...root.querySelectorAll('button,input[type=submit],[role=button]')].filter(usable);
    const named = all.filter((button) =>
      (CREATE.test(label(button)) || ADD.test(label(button))) && KEY.test(label(button)));
    if (named.length) return named;
    // Just "Create" will do on a page that is about keys.
    return KEY.test(location.pathname.replace(/[^a-z]+/gi, ' ')) ? all.filter((button) => CREATE.test(label(button))) : [];
  }

  function createButton() {
    const found = buttons();
    if (found.length === 1) return found[0];
    const hits = remaining().flatMap((name) => named(found, name));
    return hits.length === 1 ? hits[0] : undefined;
  }

  // Everything that leads on: buttons by their label, links to a page of the
  // same website.
  function steps() {
    return [...document.querySelectorAll(PRESSABLE)].filter(usable).filter((element) => {
      if (!element.matches('a[href]')) return [CREATE, ADD, KEY, STEP].some((words) => words.test(label(element)));
      const url = new URL(element.href, location.href);
      return url.protocol === 'https:' && bare(url.hostname) === bare(request.host) &&
        !NEVER.test(decodeURI(url.pathname).replace(/[^a-z]+/gi, ' '));
    });
  }

  function named(elements, name) {
    const plain = globalThis.KeyferryForm.plain;
    const exact = elements.filter((element) => plain(label(element)) === plain(name));
    return exact.length ? exact : elements.filter((element) => plain(label(element)).startsWith(`${plain(name)} `));
  }

  // What the agent named and what has not been pressed yet.
  function remaining() {
    const done = [...(request.pressed ?? [])];
    return (request.press ?? []).filter((name) => {
      const at = done.indexOf(name);
      if (at >= 0) done.splice(at, 1);
      return at < 0;
    });
  }

  function nextStep() {
    for (const name of remaining()) {
      const hits = named(steps(), name);
      if (hits.length === 1) return { name, button: hits[0] };
      if (hits.length) return undefined;
    }
    return undefined;
  }

  // Goes one step on, if it is clear which one. Says whether it did.
  function step() {
    const create = form.found && !form.empty ? createButton() : undefined;
    if (form.complete && create && !nextAfter(create)) {
      void createKey();
      return true;
    }
    const next = nextStep();
    if (!next || next.button === create || signIn()) return false;
    // A field that is on this page comes first.
    if (form.found && !form.empty && form.describe(document).not_set.some(({ here }) => here)) return false;
    void press(next);
    return true;
  }

  // The agent named a button that has its turn before the last one.
  const nextAfter = (create) => { const next = nextStep(); return next && next.button !== create; };

  async function press({ name, button }) {
    busy = true;
    progress = Date.now();
    search().forEach((key) => old.add(key));
    const { ok } = await send({ type: 'pressed', request_id: request.request_id, label: name });
    if (ok && auto && !over) {
      request.pressed = [...(request.pressed ?? []), name];
      if (form.empty && KEY.test(label(button)) && (CREATE.test(label(button)) || ADD.test(label(button)))) opened = true;
      button.click();
      await new Promise((resolve) => setTimeout(resolve, SETTLE));
    }
    progress = Date.now();
    busy = false;
  }

  // Remembered outside of this page, so a reload does not create a second key.
  async function submitted() {
    created = true;
    createdAt = Date.now();
    agreed = false;
    return (await send({ type: 'created', request_id: request.request_id, revision: request.revision })).ok;
  }

  async function createKey() {
    if (counting) return;
    counting = true;
    busy = true;
    const { revision } = request;
    const halt = () => { auto = false; stopped = true; counting = false; ask(); };
    for (let left = COUNTDOWN; left > 0; left--) {
      panel.show({
        title: `Creating the key in ${left} …`,
        lines: [Object.entries(request.fill).map(([name, value]) => `${name}: ${value}`).join(', ')],
        buttons: [['Stop', halt]],
      });
      await new Promise((resolve) => setTimeout(resolve, 1000));
      if (!auto || over) return void (counting = false);
    }
    counting = false;
    const button = form.complete && revision === request.revision ? createButton() : undefined;
    if (button && (await submitted())) button.click();
    ask();
  }

  // Some websites ask once more in a window of their own.
  function agree() {
    if (agreed || signIn()) return;
    const windows = [...document.querySelectorAll('dialog[open],[role=dialog],[role=alertdialog]')].filter((dialog) => dialog.checkVisibility());
    const found = windows.flatMap((dialog) => (dialog.querySelector('input:not([type=hidden]),textarea,select') ? [] : buttons(dialog)));
    if (found.length !== 1) return;
    agreed = true;
    found[0].click();
  }

  // --- What the agent learns ----------------------------------------------------

  const signIn = () => (created || form.empty || !form.found) &&
    [...document.querySelectorAll('input[type=password],input[autocomplete=one-time-code]')].some((field) => field.checkVisibility());

  function state() {
    if (!onHost()) return 'elsewhere';
    if (signIn()) return 'sign_in';
    if (created) {
      return Date.now() - createdAt > ANSWER && !form.empty && form.complete && createButton() ? 'not_accepted' : 'created';
    }
    if (!loaded || busy || Date.now() - progress < QUIET) return undefined;
    if (form.rest.length) return 'fields_not_set';
    return auto ? 'no_button' : 'ready';
  }

  // Names and options, so the agent can correct its request. Never what is in a
  // field, and nothing but the state once there can be a key on the page.
  async function report() {
    const now = state();
    if (!now || over || opened && keys.length || !changes && now === last) return;
    changes = false;
    last = now;
    const page = { state: now, address: location.origin + location.pathname };
    if (['fields_not_set', 'no_button', 'not_accepted', 'ready'].includes(now)) {
      Object.assign(page, form.describe(document));
      page.buttons = [...new Set(steps().map(label))];
      page.messages = messages(now === 'not_accepted' ? createButton()?.closest('form,dialog,[role=dialog]') : document);
    }
    const text = JSON.stringify(page);
    if (text === reported) return;
    reported = text;
    const reply = await send({ type: 'report', request_id: request.request_id, page });
    if (!reply.ok) {
      reported = undefined;
      changes = true;
    }
  }

  function messages(root) {
    if (!root) return [];
    const invalid = [...root.querySelectorAll('[aria-invalid=true],input:invalid,select:invalid,textarea:invalid')];
    const described = invalid.flatMap((field) => globalThis.KeyferryForm.byIds(field, 'aria-describedby')
      .concat(globalThis.KeyferryForm.byIds(field, 'aria-errormessage')));
    const alerts = [...root.querySelectorAll('[role=alert],[aria-live=assertive]')];
    return [...new Set([
      ...invalid.map((field) => [globalThis.KeyferryForm.names(field)[0], field.validationMessage].filter(Boolean).join(': ')),
      ...[...described, ...alerts].filter((node) => node.checkVisibility()).map((node) => node.innerText.trim()),
    ])].filter(Boolean).slice(0, 5);
  }

  // --- The key --------------------------------------------------------------------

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
    if (over) return;
    shown = true;
    busy = false;
    const rest = onHost() ? form.rest.map(([name, value]) => `${name}: ${value}`) : [];
    panel.show({
      title: `Your AI needs a key from ${request.host}`,
      lines: [
        ...(rest.length ? [`${auto ? 'Not set yet, your AI is told' : 'Please set yourself'}: ${rest.join(', ')}`] : []),
        keys.length
          ? 'Is it one of these? Your AI only gets the name.'
          : (onHost() ? '' : 'Sign in if you have to. ') +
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
    if (over) return;
    if (reply.ok) {
      if (copied) panel.emptyClipboard();
      end(`Saved as ${request.name}`, 'Your AI only knows the name. This page closes in a moment.');
    } else {
      // Not again by itself for the same key.
      old.add(value);
      panel.show({
        title: 'Key not saved',
        lines: [reply.message || 'Keyferry does not answer. Try again in a moment, or add the key in the Keyferry app (⌘N).'],
        buttons: [['Try again', () => save(value, copied)], ['Back', ask]],
      });
    }
  }

  async function cancel() {
    busy = true;
    const reply = await send({ type: 'cancel', request_id: request.request_id });
    if (reply.ok) end('Request cancelled', 'You can close this page.');
    else panel.show({ title: 'Could not cancel', lines: ['Just close this page.'] });
  }

  function stop() {
    over = true;
    observer.disconnect();
    clearInterval(ticking);
  }

  function end(title, line) {
    stop();
    panel.show({ title, lines: [line], buttons: [['Close', panel.hide]] });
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
