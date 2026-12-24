'use strict';

// For keys of any website. Does nothing at all unless a request is open.
//
// Each pass looks at the page as it is now and does the next thing that is missing.
// So it does not matter whether the human scrolls, clicks somewhere, changes the tab
// or loads the page again: the next pass starts from what is there.
(() => {
  // Chrome may run this twice in a page: by itself, and after an update.
  if (globalThis.keyferryWeb) return;
  globalThis.keyferryWeb = true;

  const Dom = globalThis.KeyferryDom;
  const Form = globalThis.KeyferryForm;
  const Keys = globalThis.KeyferryKeys;
  const Buttons = globalThis.KeyferryButtons;
  const panel = globalThis.keyferryPanel;

  const APPLE = 'https://appstoreconnect.apple.com';
  const UUID = /\b[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}\b/;
  const SHOWN = 4;
  const COUNTDOWN = 3;
  const SETTLE = 400;
  const LOAD_LIMIT = 6000;
  const TICK = 1000;
  const ASK_EVERY = 3; // Ticks between two looks at the request.
  const HOLD = 1200; // The human has the page for so long after a click or a key.
  const TOUCHED = 2500; // A change so soon after a click was the human's.
  const QUIET = 2000; // Nothing has changed for so long: this is as far as it gets.
  const SLEEPS = 8000; // Unseen and unfinished for so long: it needs to be in front.
  const STRAYED = 4000; // Then Keyferry goes back to where the key is made.
  const ANSWER = 7000; // How long a website may take to accept a form.
  const UNSEEN = 20_000; // The key should have been there by now.
  const UNDECIDED = 8000; // No answer to whether to cancel means no.
  const HUNT_AFTER = 1500;
  const HUNT_EVERY = 2500;

  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const send = async (message) => {
    try {
      return (await chrome.runtime.sendMessage(message)) ?? { ok: false };
    } catch {
      return { ok: false };
    }
  };
  const bare = (host) => host.replace(/^www\./, '');
  const current = () => send({ type: 'current', visible: !document.hidden });

  let session;
  async function start() {
    if (session && !session.over) return void session.follow();
    for (const pause of [0, 300, 1000, 2500]) {
      if (pause) await sleep(pause);
      const reply = await current();
      if (!reply.ok) continue;
      if (reply.request?.host && (!session || session.over)) session = open(reply.request);
      return;
    }
  }
  // Keyferry takes over a page that was open before the request.
  chrome.runtime.onMessage.addListener((message, sender) => {
    if (message?.type === 'wake' && sender.id === chrome.runtime.id) void start();
  });

  function open(request) {
    const onHost = () => bare(location.hostname) === bare(request.host);
    const form = new Form(onHost() ? request.fill : {});
    const keys = new Keys(request.pattern);
    let over = false;
    let busy = false; // A question or a result is on the panel.
    let loaded = false; // Before that, many websites do not notice what is entered.
    let stopped = false; // The human stopped full auto.
    let created = request.created === true; // On this page or the one before.
    let createdAt = Date.now();
    let opened = false; // A button was pressed that may show a key right away.
    let agreed = true; // Nothing to answer, or a question after the button was answered.
    let counting = false;
    let changes = true; // Since the last report.
    let reported;
    let last; // State of the last report.
    let shown; // What the panel says.
    let progress = Date.now();
    let several; // Labels of the values, if it is not clear which one is the key.
    let issuer;
    let place; // The path that was looked at last.
    let strayed = false;
    let arrived = false; // The form was on this page.
    let hiddenSince = document.hidden ? Date.now() : undefined;
    let huntedAt = 0;
    let taking; // Gets what a copy button of the page copies, instead of the clipboard.
    let ignored = new Set(); // Questions of the page that the agent knows about.
    const old = new Set(); // Keys that were there before.
    const seenCopies = new WeakSet();
    const tried = new Set(); // Buttons that Keyferry pressed on its own idea.

    // Without the human: full auto, or they clicked "Create key for me".
    const auto = () => !stopped && (request.auto === true || request.granted === true);
    const quiet = () => Date.now() - progress;

    // --- The human ---------------------------------------------------------------

    let touchedAt = 0;
    let touched;
    let interrupted = false;
    const idle = () => Date.now() - touchedAt;
    const touch = (event) => {
      if (!event.isTrusted || panel.contains(event.target)) return;
      touchedAt = Date.now();
      touched = event.composedPath()[0];
      interrupted = true;
    };
    const listeners = new AbortController();
    const listen = (target, type, action, capture = true) =>
      target.addEventListener(type, action, { capture, passive: true, signal: listeners.signal });
    for (const type of ['pointerdown', 'pointerup', 'keydown', 'wheel', 'touchstart']) listen(window, type, touch);
    // The menu of a select is no part of the page. Only the human's choice in there
    // counts: a checkbox that Keyferry clicks reports a real change, too.
    listen(window, 'change', (event) => { if (event.target.tagName === 'SELECT') touch(event); });

    listen(document, 'click', (event) => {
      if (over || created || !event.isTrusted || !onHost()) return;
      const button = Dom.closest(event.composedPath()[0], Buttons.REAL);
      if (!button || !Buttons.creators().includes(button)) return;
      remember();
      // A first "New key" often only opens the form.
      if (form.here || (request.prepared && form.empty)) void submitted();
      else opened = true;
      createdAt = Date.now();
    });

    // --- Looking at the page -------------------------------------------------------

    let waiting = false;
    const look = (pause = 150) => {
      changes = true;
      if (waiting || over) return;
      waiting = true;
      setTimeout(() => { waiting = false; if (!busy && !over) update(); }, pause);
    };
    const observer = new MutationObserver((records) => {
      if (records.some(({ addedNodes, target }) => !panel.contains(target) && ![...addedNodes].some(panel.contains))) look();
    });
    observer.observe(document, { subtree: true, childList: true, characterData: true, attributes: true });
    listen(document, 'input', () => look());
    listen(document, 'visibilitychange', () => {
      hiddenSince = document.hidden ? Date.now() : undefined;
      if (document.hidden || over) return;
      // Whatever did not work in the background gets another chance.
      form.retry();
      progress = Date.now();
      void follow();
      look();
    });
    const ready = () => setTimeout(() => { loaded = true; progress = Date.now(); look(); }, SETTLE);
    if (document.readyState === 'complete') ready();
    else {
      listen(window, 'load', ready);
      setTimeout(ready, LOAD_LIMIT);
    }
    let ticks = 0;
    const ticking = setInterval(() => {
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
    look();
    listenForCopies();

    // The request can change or end while its page is open.
    let following = false;
    async function follow() {
      if (following || over) return;
      following = true;
      const reply = await current();
      following = false;
      if (over || !reply.ok) return;
      const next = reply.request;
      if (next?.request_id !== request.request_id) {
        if (busy && !counting) return; // The human is about to save or was just told.
        return void end('This request has ended', 'If this page still shows the key, add it in the Keyferry app (⌘N).');
      }
      const corrected = next.revision !== request.revision;
      const granted = request.granted;
      request = next;
      request.granted ||= granted;
      if (!corrected) return;
      form.update(onHost() ? next.fill : {});
      ignored = new Set(unanswered());
      several = undefined;
      tried.clear();
      reported = undefined;
      last = undefined;
      created = next.created === true;
      progress = Date.now();
      shown = undefined;
      changes = true;
      if (!busy) update();
    }

    function update() {
      if (over || !document.body) return;
      Dom.refresh(document);
      const hold = idle() < HOLD;
      if (interrupted && !hold) {
        interrupted = false;
        form.retry();
      }
      const { changed, again } = loaded
        ? form.run(document, { touched: idle() < TOUCHED ? touched : undefined, hold, hidden: document.hidden })
        : { changed: false, again: false };
      if (hold) look(HOLD - idle() + 50);
      else if (again) look(300);
      if (changed || again || hold) progress = Date.now();
      if (location.origin === APPLE) void tellIssuer();
      if (loaded) void where();

      const found = keys.shaped(document);
      if (created || opened) {
        if (find(found)) return;
      } else {
        found.forEach((key) => old.add(key));
        Buttons.copies().forEach((button) => seenCopies.add(button));
      }
      if (auto() && loaded && !hold && !again && onHost()) {
        if (created) agree();
        else if (step()) return;
      }
      if (!counting) ask(found);
    }

    // What is on the page now is not the new key.
    function remember() {
      keys.shaped(document).forEach((key) => old.add(key));
      keys.values(document).forEach(({ value }) => old.add(value));
      Buttons.copies().forEach((button) => seenCopies.add(button));
    }

    // --- The way to the key ----------------------------------------------------------

    const creator = (fits) => Buttons.creator(form.scope, [...(request.press ?? [])].reverse(), fits);

    // What the agent named and what has not been pressed yet.
    function remaining() {
      const done = [...(request.pressed ?? [])];
      return (request.press ?? []).filter((name) => {
        const at = done.indexOf(name);
        if (at >= 0) done.splice(at, 1);
        return at < 0;
      });
    }

    function nextNamed() {
      const all = remaining();
      if (!all.length) return undefined;
      const steps = Buttons.steps(request.host);
      for (const name of all) {
        const hits = Buttons.named(steps, name);
        if (hits.length === 1) return { name, button: hits[0] };
        if (hits.length) return undefined;
      }
      return undefined;
    }

    // What the page wants to know and the agent has not answered: a choice between
    // cards, or a field that must not stay empty.
    // An agent that named no field at all has to see what there is first.
    const unanswered = () => (onHost() ? form.describe(document).other_fields.filter(({ open }) => open || form.empty).map(({ name }) => name) : []);
    const questions = () => (request.prepared ? [] : unanswered().filter((name) => !ignored.has(name)));

    // Whether the button for the key may be pressed: everything the agent asked for is
    // set. Without any field it must have named the button, or have filled in the form.
    function complete(button) {
      if (!button) return false;
      const byName = (request.press ?? []).some((name) => Buttons.named([button], name).length);
      if (form.empty ? !request.prepared && !opened : !form.ready) return false;
      return byName || request.prepared || questions().length === 0;
    }

    // Goes one step on, if it is clear which one. Says whether it did.
    function step() {
      const create = creator();
      const next = nextNamed();
      const turn = next && next.button !== create;
      if (!turn && complete(create)) {
        void createKey();
        return true;
      }
      if (signIn()) return false;
      if (turn || (next && !form.here)) {
        // A field that is on this page comes first.
        if (form.missingHere) return false;
        void press(next.name, next.button, true);
        return true;
      }
      // Without a hint: only what is obvious, and only once.
      if (form.empty || quiet() < 1200) return false;
      const button = !form.here && !form.ready ? create : form.missingHere || questions().length ? undefined : Buttons.onward(form.scope);
      const name = button && Buttons.label(button);
      if (!name || tried.has(name + location.pathname + form.rest.length)) return false;
      tried.add(name + location.pathname + form.rest.length);
      void press(name, button, false);
      return true;
    }

    async function press(name, button, asked) {
      busy = true;
      progress = Date.now();
      remember();
      const { ok } = await send({ type: 'pressed', request_id: request.request_id, label: asked ? name : '' });
      if (ok && auto() && !over && button.isConnected) {
        if (asked) request.pressed = [...(request.pressed ?? []), name];
        const label = Buttons.label(button);
        if (Buttons.KEY.test(label) && (Buttons.CREATE.test(label) || Buttons.ADD.test(label))) {
          opened = true;
          createdAt = Date.now();
        }
        form.goOn();
        Dom.press(button);
        await sleep(SETTLE);
      }
      progress = Date.now();
      busy = false;
      look();
    }

    // Remembered outside of this page, so a reload does not create a second key.
    async function submitted() {
      created = true;
      createdAt = Date.now();
      agreed = false;
      huntedAt = 0;
      return (await send({ type: 'created', request_id: request.request_id, revision: request.revision })).ok;
    }

    async function createKey(count = COUNTDOWN) {
      if (counting) return;
      counting = true;
      busy = true;
      shown = undefined;
      const { revision } = request;
      const halt = () => { stopped = true; };
      for (let left = count; left > 0 && !stopped && !over && revision === request.revision;) {
        // While the human does something on the page, it waits for them.
        const wait = idle() < HOLD;
        if (wait) left = count;
        panel.show({
          title: wait ? 'Waiting for you …' : `Creating the key in ${left} …`,
          lines: wait ? ['Keyferry goes on as soon as you are done on the page.'] : [],
          fields: form.list,
          buttons: [['Stop', halt]],
        });
        await sleep(wait ? 400 : 1000);
        if (!wait) left -= 1;
      }
      counting = false;
      busy = false;
      if (over) return;
      Dom.refresh(document);
      form.run(document, { hold: true });
      const button = creator();
      if (!stopped && revision === request.revision && complete(button)) {
        remember();
        if (await submitted()) button.click();
      }
      progress = Date.now();
      update();
    }

    // The one click of somebody who has not turned on full auto.
    async function grant() {
      stopped = false;
      request.granted = true;
      progress = 0;
      await send({ type: 'granted', request_id: request.request_id });
      if (complete(creator())) void createKey(0);
      else update();
    }

    // Some websites ask once more in a window of their own.
    function agree() {
      const window = Buttons.top();
      if (agreed || !window || signIn()) return;
      const found = window.querySelector('input:not([type=hidden]),textarea,select') ? [] : Buttons.creators(window);
      if (found.length !== 1) return;
      agreed = true;
      found[0].click();
    }

    // The human followed a link, or signing in led somewhere else.
    async function where() {
      if (!onHost() || created || opened) return;
      if (place !== location.pathname || (form.here && !arrived)) {
        place = location.pathname;
        arrived = form.here;
        const { strayed: away } = await send({ type: 'at', request_id: request.request_id, path: place, sign_in: signIn(), arrived });
        strayed = away === true;
        return;
      }
      const lost = strayed && !form.here && !form.empty && !signIn() && !nextNamed();
      if (!lost || busy || document.hidden || idle() < STRAYED || quiet() < STRAYED) return;
      strayed = false;
      const { ok } = await send({ type: 'returned', request_id: request.request_id });
      if (ok && !over) location.assign(request.url);
    }

    // --- What the agent learns ----------------------------------------------------

    const signIn = () => (created || form.empty || !form.found) &&
      Dom.all(document, 'input[type=password],input[autocomplete=one-time-code]').some(Dom.visible);

    function state() {
      if (!onHost()) return 'elsewhere';
      if (signIn()) return 'sign_in';
      if (several) return 'several_keys';
      if (created) {
        const since = Date.now() - createdAt;
        if (since > ANSWER && form.here && creator()) return 'not_accepted';
        return since > UNSEEN ? 'key_not_seen' : 'created';
      }
      if (hiddenSince && Date.now() - hiddenSince > SLEEPS && form.rest.length && !form.stuck) return 'background';
      if (!loaded || busy || idle() < QUIET || quiet() < QUIET) return undefined;
      if (form.rest.length) return !auto() && !form.here && (remaining().length || creator()) ? 'needs_click' : 'fields_not_set';
      if (questions().length) return 'unanswered';
      return auto() ? 'no_button' : 'ready';
    }

    // Names and options, so the agent can correct its request. Never what is in a
    // field, and nothing but the state once there can be a key on the page.
    async function report() {
      const now = state();
      if (!now || over || (!changes && now === last)) return;
      changes = false;
      last = now;
      const page = { state: now, address: location.origin + location.pathname };
      if (now === 'several_keys') page.values = several;
      if (['fields_not_set', 'unanswered', 'no_button', 'not_accepted', 'ready', 'needs_click'].includes(now)) {
        Object.assign(page, form.describe(document));
        page.title = (Buttons.top() ?? document).querySelector('h1,h2,h3,[role=heading]')?.textContent.trim() || document.title;
        page.buttons = [...new Set(Buttons.steps(request.host).map(Buttons.label))];
        page.disabled_buttons = [...new Set(Buttons.waiting().map(Buttons.label))];
        page.set_by_user = form.human;
        page.messages = messages(now === 'not_accepted' ? form.scope : document);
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
      const invalid = Dom.all(root, '[aria-invalid=true],input:invalid,select:invalid,textarea:invalid').filter((field) => !field.matches('fieldset,form'));
      const described = invalid.flatMap((field) => [...Form.byIds(field, 'aria-describedby'), ...Form.byIds(field, 'aria-errormessage')]);
      const alerts = Dom.all(root, '[role=alert],[aria-live=assertive]');
      return [...new Set([
        ...invalid.map((field) => [Form.names(field)[0], field.validationMessage].filter(Boolean).join(': ')),
        ...[...described, ...alerts].filter((node) => node.checkVisibility()).map((node) => node.innerText.trim()),
      ])].filter(Boolean).slice(0, 5);
    }

    // --- The key --------------------------------------------------------------------

    // After the button was pressed. Says whether there is something to save.
    function find(shaped) {
      const since = Date.now() - createdAt;
      const found = keys.values(document).filter(({ value }) => keys.known(value));
      const fresh = shaped.filter((value) => !old.has(value)).map((value) => ({ value, label: found.find((entry) => entry.value === value)?.label ?? '' }));
      if (fresh.length) return settle(fresh, since);
      if (since < HUNT_AFTER || Date.now() - huntedAt < HUNT_EVERY || idle() < HOLD || signIn()) return false;
      huntedAt = Date.now();
      void hunt(since);
      return true;
    }

    // Keys without a shape: what the copy buttons of the page copy, and what looks
    // random where a key would be.
    async function hunt(since) {
      busy = true;
      const found = [];
      for (const button of Buttons.copies().filter((entry) => !seenCopies.has(entry)).slice(0, 6)) {
        const value = (await copied(button))?.trim();
        if (value && keys.likely(value) && !old.has(value)) found.push({ value, label: Keys.label(button) });
      }
      for (const entry of keys.values(document)) if (!old.has(entry.value)) found.push(entry);
      busy = false;
      if (over) return;
      if (!found.length || !settle(found, since)) ask();
    }

    async function copied(button) {
      let value;
      taking = (text) => { value ??= text; };
      button.click();
      for (let round = 0; round < 8 && value === undefined; round += 1) await sleep(50);
      taking = undefined;
      return value;
    }

    // Says whether it is clear what to save.
    function settle(found, since) {
      const main = Keys.choose(found, request.take);
      const also = {};
      const missing = [];
      for (const [name, label] of Object.entries(request.also ?? {})) {
        const value = Keys.named(found, label)?.value ?? keys.labelled(document, label);
        if (value && value !== main?.value) also[name] = value;
        else missing.push(label);
      }
      if (main && !missing.length) {
        several = undefined;
        void save(main.value, { also });
        return true;
      }
      // The page may still be drawing the rest.
      if (since < 4000) return false;
      several = [...new Set([...found.map(({ label }) => label || '(no label)'), ...keys.values(document).map(({ label }) => label)])].filter(Boolean);
      return false;
    }

    // What the page or the human copies. The value never gets to the clipboard if
    // Keyferry pressed the button itself.
    function listenForCopies() {
      const name = `keyferry-${crypto.randomUUID()}`;
      const got = (text, event) => {
        if (taking) {
          taking(text);
          event.preventDefault();
          event.stopImmediatePropagation();
        } else if (idle() < HOLD) {
          void copiedByHuman(text.trim());
        }
      };
      window.addEventListener(name, (event) => got(String(event.detail ?? ''), event), { signal: listeners.signal });
      window.addEventListener('copy', (event) => {
        const field = event.composedPath()[0];
        const selected = typeof field?.selectionStart === 'number' ? field.value.slice(field.selectionStart, field.selectionEnd) : String(getSelection());
        got(selected, event);
      }, { capture: true, signal: listeners.signal });
      void send({ type: 'hook', request_id: request.request_id, name });
    }

    async function copiedByHuman(text) {
      if (over || busy || !text) return;
      await sleep(100); // The page finishes its own copying first.
      const fresh = !old.has(text);
      if (fresh && (created || opened) && keys.likely(text)) return void save(text, { copied: true });
      if (!keys.known(text) && !(created && keys.likely(text))) return;
      busy = true;
      show({
        title: `Is this the key for ${request.name}?`,
        lines: [`You just copied ${text.length} characters. Keyferry saves them and empties the clipboard. Your AI only gets the name.`],
        buttons: [['Save it', () => save(text, { copied: true }), true], ['No', back]],
      });
    }

    const back = () => { busy = false; shown = undefined; update(); };
    function show(content) {
      const text = JSON.stringify(content);
      if (shown?.text === text) return;
      shown = { text };
      panel.show(content);
    }

    function ask(found = keys.shaped(document)) {
      if (over || busy) return;
      const host = onHost();
      const button = host && !auto() && !created ? creator() : undefined;
      const working = auto() && !created && form.rest.length;
      const offered = created || opened ? found.filter((key) => !old.has(key)) : found;
      const lines = [];
      if (!host) lines.push('Sign in if you have to. Keyferry goes on by itself afterwards.');
      else if (signIn()) lines.push('Please sign in or enter the code. Keyferry goes on by itself afterwards.');
      else if (offered.length) lines.push('Is it one of these? Your AI only gets the name.');
      else if (created) lines.push('Keyferry saves the new key as soon as it appears. If nothing happens, copy the key on this page: that saves it, too.');
      else if (working) lines.push('Keyferry fills in the form. What it cannot answer, your AI is asked.');
      else if (auto()) lines.push('Your AI is told what this page shows, and Keyferry goes on by itself.');
      else if (button) lines.push('Check the form. One click, and Keyferry creates the key and saves it.');
      else lines.push('Create the key, then copy it on this page: that saves it. A key file you download here goes into the vault on its own.');
      const grantable = host && !auto() && !created && !signIn();
      show({
        title: `Your AI needs a key from ${request.host}`,
        lines,
        fields: host && !created ? form.list : [],
        keys: offered.slice(0, SHOWN).map((key) => [`${key.slice(0, 12)}…`, () => save(key)]),
        buttons: [
          ...(grantable ? [[button && complete(button) ? 'Create key' : 'Create key for me', () => void grant(), true]] : []),
          ['Save copied key', savePasted], ['Move aside', panel.move], ['Cancel request', cancel],
        ],
      });
    }

    function savePasted() {
      const text = panel.pasted().trim();
      if (!text) {
        busy = true;
        show({ title: 'Nothing copied yet', lines: ['Copy the key on this page first.'], buttons: [['Back', back]] });
      } else if (keys.likely(text) || /^\S{16,}$/.test(text)) {
        void save(text, { copied: true });
      } else {
        busy = true;
        show({
          title: 'Is this the key?',
          lines: [`What you copied last does not look like one: ${text.length} characters${/\s/.test(text) ? ' with spaces' : ''}.`],
          buttons: [['Save it', () => save(text, { copied: true })], ['Back', back]],
        });
      }
    }

    async function save(value, { also = {}, copied: fromClipboard = false } = {}) {
      busy = true;
      show({ title: 'Saving the key …' });
      const maskers = [value, ...Object.values(also)].map((text) => globalThis.KeyferryMasker.of(text));
      // Nobody needs to see it any more, and an AI may be looking at this page.
      const hide = () => maskers.forEach((masker) => Dom.roots(document).forEach((root) => masker.scan(root)));
      if (created || opened) hide();
      const reply = await send({ type: 'capture', request_id: request.request_id, value, also });
      if (over) return;
      if (reply.ok) {
        if (fromClipboard) panel.emptyClipboard();
        end(`Saved as ${[request.name, ...Object.keys(also)].join(' and ')}`, 'Your AI only knows the name. This page closes in a moment.');
        hide();
        // Many pages draw themselves again.
        new MutationObserver(hide).observe(document, { subtree: true, childList: true, characterData: true });
      } else {
        // Not again by itself for the same key.
        old.add(value);
        maskers.forEach((masker, i) => masker.restore([value, ...Object.values(also)][i]));
        show({
          title: 'Key not saved',
          lines: [reply.message || 'Keyferry does not answer. Try again in a moment, or add the key in the Keyferry app (⌘N).'],
          buttons: [['Try again', () => save(value, { also, copied: fromClipboard }), true], ['Back', back]],
        });
      }
    }

    // The panel lies on the page, so a click meant for something else can land here.
    function cancel() {
      busy = true;
      show({
        title: 'Cancel this request?',
        lines: ['Your AI then does not get the key.'],
        buttons: [['Keep going', back, true], ['Yes, cancel', cancelled]],
      });
      const asked = shown;
      setTimeout(() => { if (!over && shown === asked) back(); }, UNDECIDED);
    }

    async function cancelled() {
      show({ title: 'Cancelling …' });
      const reply = await send({ type: 'cancel', request_id: request.request_id });
      if (reply.ok) end('Request cancelled', 'You can close this page.');
      else show({ title: 'Could not cancel', lines: ['Just close this page.'] });
    }

    function stop() {
      over = true;
      observer.disconnect();
      listeners.abort();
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

    return { follow, get over() { return over; } };
  }

  void start();
})();
