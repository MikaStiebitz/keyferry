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
  const NO_KEY = 6000; // The page shows no key, so the file it offers is meant.
  const CHANGED = 10; // More time to look if the request is no longer what the human saw.
  const SETTLE = 400;
  const LOAD_LIMIT = 6000;
  const TICK = 1000;
  const ASK_EVERY = 3; // Ticks between two looks at the request.
  const HOLD = 1200; // The human has the page for so long after a click or a key.
  const QUIET = 2000; // Nothing has changed for so long: this is as far as it gets.
  const SLEEPS = 8000; // Unseen and unfinished for so long: it needs to be in front.
  const STRAYED = 4000; // Then Keyferry goes back to where the key is made.
  const ANSWER = 7000; // How long a website may take to accept a form.
  const UNSEEN = 20_000; // The key should have been there by now.
  const UNDECIDED = 8000; // No answer to whether to cancel means no.
  const HUNT_AFTER = 1500;
  const HUNT_EVERY = 2500;
  const STEADY = 600; // A page that is still being drawn shows other values.
  const ARRIVES = 10_000; // As in background.js.
  const COPIES = 1500; // How long a copy button may take, usually.
  const COPIES_LATE = 15_000; // A website may ask its server first.
  const COPY_PRESSES = 24;
  // What a browser says about a field, without the value that it may quote.
  const PROBLEMS = {
    valueMissing: 'must be filled in', typeMismatch: 'has the wrong format', patternMismatch: 'has the wrong format',
    tooLong: 'is too long', tooShort: 'is too short', rangeUnderflow: 'is too small', rangeOverflow: 'is too large',
  };

  // Titles of pages that want to know who is there, once more or at all.
  const PROVE = /^(please )?(confirm (access|your (password|identity)|it.?s you)|verify (your identity|it.?s you|that it.?s you)|re-?authenticate|enter (your|the) (password|code|verification code|authentication code)|two-factor authentication required|zugriff bestätigen|identität bestätigen|bestätige deine identität|passwort bestätigen)\b/i;
  const LOG_IN = /^(please )?(sign|log) ?in\b|^(bitte )?(anmelden|einloggen)\b/i;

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
    let stopped = request.stopped === true; // The human wants to do the rest.
    let created = request.created === true; // On this page or the one before.
    let createdAt = Date.now();
    let opened = request.opened === true; // A button was pressed that may show a key right away.
    let file = request.file === true ? {} : undefined; // The button for a key file was pressed: { window }.
    let wantsFile = false; // The human clicked "Download key".
    const fetched = new Set(); // Such buttons that were pressed or refused.
    let olderFiles = new WeakSet(); // Such buttons that were there before the key.
    let asked; // { window, button } that the key was asked for with, until a last question is answered.
    let counting = false;
    let changes = true; // Since the last report.
    let reported;
    let last; // State of the last report.
    let shown; // What the panel says.
    let progress = Date.now();
    let partly = request.partly === true; // Some of the values are saved, and the request goes on.
    let several; // Labels of the values, if it is not clear which one is the key.
    let issuer;
    let place; // The path that was looked at last.
    let strayed = false;
    let arrived = false; // The form was on this page.
    let hiddenSince = document.hidden ? Date.now() : undefined;
    let huntedAt = 0;
    let steady = { of: '', at: 0 }; // The new values, and since when they are the same.
    let outstanding = []; // Copy buttons that Keyferry pressed and that have not copied yet.
    const copies = new Map(); // What came from them, with its label.
    let ignored = new Set(); // Questions of the page that the agent knows about.
    const old = new Set(); // Keys that were there before.
    const before = new Set(request.seen); // The same for the page where the button was.
    const isOld = (value) => old.has(value) || before.has(Keys.print(value));
    const seen = () => [...new Set([...before, ...[...old].map(Keys.print)])];
    const copyPresses = new WeakMap();
    let copiesLeft = COPY_PRESSES;
    const tried = new Set(); // Buttons that Keyferry pressed on its own idea, or may not press.

    // Without the human: full auto, or they clicked "Create key for me".
    const auto = () => !stopped && (request.auto === true || request.granted === true);
    const quiet = () => Date.now() - progress;
    // The page is still the one that the agent has filled in.
    const prepared = () => request.prepared && request.prepared_load === performance.timeOrigin;

    // --- The human ---------------------------------------------------------------

    let touchedAt = 0;
    let interrupted = false;
    const idle = () => Date.now() - touchedAt;
    const touch = (event) => {
      if (!event.isTrusted || panel.contains(event.target)) return;
      touchedAt = Date.now();
      interrupted = true;
      // Who scrolls has not changed anything.
      if (event.type !== 'wheel') form.touch(event.composedPath()[0]);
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
      if (form.here || (prepared() && form.empty)) void submitted(button);
      else {
        opened = true;
        createdAt = Date.now();
        void send({ type: 'opened', request_id: request.request_id, revision: request.revision, seen: seen() });
      }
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
      const values = JSON.stringify([request.name, request.take, request.also]) !== JSON.stringify([next.name, next.take, next.also]);
      if (deciding) Object.assign(next, { granted: request.granted, changed: request.changed, stopped });
      request = next;
      stopped = next.stopped;
      if (corrected || values) {
        several = undefined;
        reported = undefined;
        last = undefined;
        shown = undefined;
        changes = true;
        huntedAt = 0;
      }
      if (!corrected) return;
      form.update(onHost() ? next.fill : {});
      ignored = new Set(unanswered());
      tried.clear();
      created = next.created;
      opened = next.opened;
      file = next.file ? {} : undefined;
      wantsFile = false;
      fetched.clear();
      asked = undefined;
      progress = Date.now();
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
        ? form.run(document, { hold, hidden: document.hidden })
        : { changed: false, again: false };
      if (hold) look(HOLD - idle() + 50);
      else if (again) look(300);
      if (changed || again || hold) progress = Date.now();
      if (location.origin === APPLE) void tellIssuer();
      if (loaded) void where();

      if (opened && form.here) {
        // It did not create a key, it only opened the form.
        opened = false;
        tried.clear();
        void send({ type: 'formed', request_id: request.request_id });
      }
      const found = keys.shaped(document);
      // Nothing appears before the human has confirmed who they are.
      if (created && signIn()) createdAt = Date.now();
      if (created || opened) {
        if (!hold && fileAppears(found)) return;
        if (find(found)) return;
      } else {
        remember(found);
      }
      if (auto() && loaded && !hold && !again && onHost()) {
        if (created) void agree();
        else if (step()) return;
      }
      if (!counting) ask(found);
    }

    // What is on the page now is not the new key.
    function remember(found = keys.shaped(document)) {
      found.forEach((key) => old.add(key));
      keys.values(document).forEach(({ value }) => old.add(value));
      Buttons.copies().forEach((button) => copyPresses.set(button, 2));
      olderFiles = new WeakSet(Buttons.downloads(request.host));
    }

    // --- The way to the key ----------------------------------------------------------

    const creator = (fits) => Buttons.creator(form.scope, [...(request.press ?? [])].reverse(), fits);

    // What the agent named and what has not been pressed yet. Somebody who loads the page
    // again is back at its start. A page that came right after the press belongs to it.
    function remaining() {
      const start = performance.timeOrigin;
      const done = request.pressed.filter(({ path, load, url, at }) => url === request.url &&
        (path !== location.pathname || load === start || start - at < ARRIVES)).map(({ name }) => name);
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
    const questions = () => (prepared() ? [] : unanswered().filter((name) => !ignored.has(name)));

    // Whether the button for the key may be pressed: everything the agent asked for is
    // set. Without any field it must have named the button, or have filled in the form.
    function complete(button) {
      if (!button) return false;
      const byName = (request.press ?? []).some((name) => Buttons.named([button], name).length);
      if (form.empty ? !prepared() && !opened : !form.ready) return false;
      return byName || prepared() || questions().length === 0;
    }

    // The agent says that it filled in the form, but not on this page.
    const unprepared = () => request.prepared && form.empty && !prepared();

    // Goes one step on, if it is clear which one. Says whether it did.
    function step() {
      if (unprepared()) return false;
      const create = creator();
      const next = nextNamed();
      const turn = next && next.button !== create;
      if (!turn && complete(create)) {
        void createKey();
        return true;
      }
      if (signIn()) return false;
      if (next && Buttons.downloads(request.host).includes(next.button)) {
        if (form.missingHere || fetched.has(fileMark(next.button))) return false;
        void download(next.button, next.name);
        return true;
      }
      const offered = fileHere();
      if (offered && !next && (wantsFile || quiet() > 1200)) {
        void download(offered);
        return true;
      }
      if (turn || (next && !form.here)) {
        // A field that is on this page comes first.
        if (form.missingHere || tried.has(mark(next.button))) return false;
        void press(next.name, next.button);
        return true;
      }
      // Without a hint: only what is obvious, and only once.
      if (form.empty || quiet() < 1200) return false;
      const button = !form.here && !form.ready ? create : form.missingHere || questions().length ? undefined : Buttons.onward(form.scope);
      if (!button || tried.has(mark(button))) return false;
      if (!Buttons.creates(button)) tried.add(mark(button));
      void press(undefined, button);
      return true;
    }

    // The page has nothing but a file to give, or says itself that it is the key.
    function fileHere() {
      if (created || form.here || creator()) return undefined;
      const { button, sure } = Buttons.file(request.host) ?? {};
      return button && (sure || wantsFile) && !fetched.has(fileMark(button)) ? button : undefined;
    }

    const fileMark = (button) => [Buttons.label(button), location.pathname, Boolean(Buttons.top())].join('|');

    // The key was made and may come as a file. Says whether it was asked for.
    function fileAppears(found) {
      const since = Date.now() - createdAt;
      if (stopped || !loaded || !onHost() || since < HUNT_AFTER || signIn() || found.some((value) => !isOld(value))) return false;
      const { button, sure } = Buttons.file(request.host, (one) => !olderFiles.has(one)) ?? {};
      if (!button || fetched.has(fileMark(button))) return false;
      // After the first click, only a question on top of the page is meant.
      if (file && (!Buttons.top() || Buttons.top() === file.window)) return false;
      if (!sure && !file && !remaining().some((name) => Buttons.named([button], name).length) && (opened || since < NO_KEY)) return false;
      void download(button);
      return true;
    }

    async function download(button, name) {
      busy = true;
      progress = Date.now();
      wantsFile = false;
      const key = fileMark(button);
      fetched.add(key);
      if (!created) remember();
      const window = Buttons.top();
      const { request_id, revision, url } = request;
      const { ok, pressed } = await send({
        type: 'file', request_id, revision, url, key, name, path: location.pathname, load: performance.timeOrigin, seen: seen(),
      });
      if (ok && !over && !stopped && revision === request.revision) {
        if (!button.isConnected) {
          Dom.refresh(document);
          button = Buttons.file(request.host)?.button;
        }
        if (button) {
          Object.assign(request, { pressed });
          created = true;
          opened = false;
          createdAt = Date.now();
          file = { window };
          shown = undefined;
          Dom.press(button);
          await sleep(SETTLE);
        }
      }
      progress = Date.now();
      busy = false;
      look();
    }

    const mark = (button) => [Buttons.label(button), location.pathname, form.rest.length].join('|');

    // `name` is what the agent calls the button.
    async function press(name, button) {
      busy = true;
      progress = Date.now();
      remember();
      const { request_id, revision, url } = request;
      // This may create a key at once, or only open the form.
      const opening = Buttons.creates(button) ? [Buttons.label(button), location.pathname, Boolean(Buttons.top())].join('|') : undefined;
      const { ok, refused, pressed } = await send({
        type: 'pressed', request_id, revision, url, name, opening, path: location.pathname, load: performance.timeOrigin, seen: seen(),
      });
      if (refused) tried.add(mark(button));
      if (ok) {
        if (!button.isConnected) {
          // The page has drawn it again in the meantime.
          Dom.refresh(document);
          const again = Buttons.named(Buttons.steps(request.host), Buttons.label(button) || name);
          button = again.length === 1 ? again[0] : undefined;
        }
        if (button && auto() && !over && revision === request.revision) {
          request.pressed = pressed;
          if (opening) {
            opened = true;
            createdAt = Date.now();
          }
          form.goOn();
          Dom.press(button);
          await sleep(SETTLE);
        } else {
          await send({ type: 'missed', request_id, name, opening });
        }
      }
      progress = Date.now();
      busy = false;
      look();
    }

    // Remembered outside of this page, so a reload does not create a second key.
    async function submitted(button) {
      created = true;
      opened = false;
      createdAt = Date.now();
      asked = { window: Buttons.top(), button };
      huntedAt = 0;
      return (await send({ type: 'created', request_id: request.request_id, revision: request.revision, seen: seen() })).ok;
    }

    // What the human decided counts at once, and in every tab as soon as it is noted.
    let deciding = 0;
    async function decide(message) {
      deciding += 1;
      await send({ request_id: request.request_id, ...message });
      deciding -= 1;
    }
    function halt() {
      stopped = true;
      request.granted = false;
      void decide({ type: 'stopped' });
    }

    async function createKey(count = COUNTDOWN) {
      if (counting) return;
      counting = true;
      busy = true;
      shown = undefined;
      const { revision } = request;
      const changed = !request.auto && request.changed === true;
      if (changed) count = CHANGED;
      for (let left = count; left > 0 && !stopped && !over && revision === request.revision;) {
        // While the human does something on the page, it waits for them.
        const wait = idle() < HOLD;
        if (wait) left = count;
        // What the human changes now stays that way.
        Dom.refresh(document);
        form.run(document, { hold: true });
        panel.show({
          title: wait ? 'Waiting for you …' : `Creating the key in ${left} …`,
          lines: wait ? ['Keyferry goes on as soon as you are done on the page.']
            : changed ? ['Your AI has changed its request since you clicked. Check the form.'] : [],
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
        if (await submitted(button)) button.click();
      }
      progress = Date.now();
      update();
    }

    // The one click of somebody who has not turned on full auto.
    async function grant() {
      stopped = false;
      Object.assign(request, { granted: true, changed: false });
      progress = 0;
      await decide({ type: 'granted', revision: request.revision, host: request.host });
      wantsFile = !creator();
      if (complete(creator())) void createKey(0);
      else update();
    }

    // Some websites ask once more in a window of their own. A window that shows
    // something, or that has a button for another key, is not that question.
    function agree() {
      const window = Buttons.top();
      if (!asked || !window || window === asked.window || Date.now() - createdAt < SETTLE || signIn()) return;
      if (Dom.all(window, 'input:not([type=hidden]),textarea,select').length || keys.values(window).length ||
        Buttons.copies().some((button) => Dom.holds(window, button))) return;
      const found = Buttons.creators(window);
      if (found.length !== 1 || found[0] === asked.button || /\b(another|add|new|more|neue[rsn]?|weitere[rsn]?)\b/i.test(Buttons.label(found[0]))) return;
      asked = undefined;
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

    // Not a field that shows the new key as dots.
    const signIn = () => ((created || form.empty || !form.found) &&
      Dom.all(document, 'input[type=password],input[autocomplete=one-time-code]').some((field) =>
        Dom.visible(field) && !field.readOnly && !field.disabled && !copyable(field))) || (!form.here && signInTitle());

    // Some pages ask for a passkey or an app and have no field at all.
    function signInTitle() {
      const heads = Dom.all(document, 'h1,h2,[role=heading]').filter(Dom.visible).map((node) => node.textContent.trim());
      if (!heads.some((text) => PROVE.test(text) || LOG_IN.test(text)) && !(heads.length === 0 && LOG_IN.test(document.title.trim()))) return false;
      return heads.some((text) => PROVE.test(text)) || (!created && !creator());
    }
    const copyable = (field) => {
      const around = Dom.parent(Dom.parent(field) ?? field);
      return Boolean(around) && Buttons.copies().some((button) => Dom.holds(around, button));
    };

    function state() {
      if (!onHost()) return 'elsewhere';
      if (signIn()) return 'sign_in';
      if (several) return 'several_keys';
      if (!created && !opened && unprepared()) return loaded ? 'not_prepared' : undefined;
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
      const text = JSON.stringify(scrubbed(page));
      if (text === reported) return;
      reported = text;
      const reply = await send({ type: 'report', request_id: request.request_id, page: JSON.parse(text) });
      if (!reply.ok) {
        reported = undefined;
        changes = true;
      }
    }

    // Whatever a website puts into its labels: nothing that could be a key gets out.
    function scrubbed(page) {
      const values = [...new Set([...keys.shaped(document), ...keys.values(document).map(({ value }) => value), ...copies.keys()])];
      const clean = (part) => {
        if (typeof part === 'string') return values.reduce((text, value) => text.replaceAll(value, '…'), part);
        if (Array.isArray(part)) return part.map(clean);
        return part && typeof part === 'object' ? Object.fromEntries(Object.entries(part).map(([key, entry]) => [key, clean(entry)])) : part;
      };
      return clean(page);
    }

    function messages(root) {
      if (!root) return [];
      const invalid = Dom.all(root, '[aria-invalid=true],input:invalid,select:invalid,textarea:invalid').filter((field) => !field.matches('fieldset,form,[type=password]'));
      const described = invalid.flatMap((field) => [...Form.byIds(field, 'aria-describedby'), ...Form.byIds(field, 'aria-errormessage')]);
      const alerts = Dom.all(root, '[role=alert],[aria-live=assertive]');
      // A website may quote what somebody typed. The agent knows only its own values.
      const known = Object.values(request.fill ?? {});
      const typed = Dom.all(document, 'input,textarea').map((field) => field.value.trim()).filter((value) => value.length > 2 && !known.includes(value));
      const clean = (text) => typed.reduce((rest, value) => rest.replaceAll(value, '…'), text.trim());
      const problem = (field) => PROBLEMS[Object.keys(PROBLEMS).find((name) => field.validity?.[name])] ??
        ((field.validity?.customError && clean(field.validationMessage)) || 'is not accepted');
      const said = [...described, ...alerts].filter((node) => node.checkVisibility()).map((node) => clean(node.innerText));
      return [...new Set([...invalid.map((field) => [Form.names(field)[0], problem(field)].filter(Boolean).join(': ')), ...said])].filter(Boolean).slice(0, 5);
    }

    // --- The key --------------------------------------------------------------------

    // After the button was pressed. Says whether there is something to save. On another
    // website, the human has to say so.
    function find(shaped) {
      if (!loaded || !onHost()) return false;
      const since = Date.now() - createdAt;
      const found = keys.values(document);
      const fresh = shaped.filter((value) => !isOld(value))
        .map((value) => ({ value, sure: true, label: found.find((entry) => entry.value === value)?.label ?? '' }));
      if (fresh.length) {
        const of = fresh.map(({ value }) => value).join('\n');
        if (steady.of !== of) steady = { of, at: Date.now() };
        if (Date.now() - steady.at >= STEADY) return settle(fresh, since);
        look(STEADY);
        return true;
      }
      // Next to a file there is only its number and the like.
      if (file) return false;
      if (since < HUNT_AFTER || Date.now() - huntedAt < HUNT_EVERY || idle() < HOLD || signIn()) return false;
      huntedAt = Date.now();
      void hunt(since);
      return true;
    }

    // Keys without a shape: what the copy buttons of the page copy, and what looks
    // random where a key would be.
    async function hunt(since) {
      busy = true;
      const buttons = Buttons.copies().filter((button) => (copyPresses.get(button) ?? 0) < 2 && !outstanding.some((entry) => entry.button === button));
      for (const button of buttons.slice(0, 6)) {
        Dom.refresh(document);
        // The page shows the key by now.
        if (copiesLeft <= 0 || idle() < HOLD || over || keys.shaped(document).some((value) => !isOld(value))) break;
        copiesLeft -= 1;
        await copied(button);
      }
      const found = [...copies].map(([value, label]) => ({ value, label }));
      for (const entry of keys.values(document)) found.push(entry);
      const fresh = found.filter(({ value }) => !isOld(value)).map((entry) => ({ ...entry, sure: keys.known(entry.value) }));
      busy = false;
      if (over) return;
      if ((!fresh.length && !partly) || !settle(fresh, since)) ask();
    }

    // Presses a copy button. What it copies may come late, so it is waited for longer
    // than this takes, and does not get to the clipboard then either.
    async function copied(button) {
      const entry = { button, label: Keys.label(button), until: Date.now() + COPIES_LATE };
      outstanding.push(entry);
      copyPresses.set(button, (copyPresses.get(button) ?? 0) + 1);
      button.click();
      for (const end = Date.now() + COPIES; Date.now() < end && outstanding.includes(entry);) await sleep(50);
    }

    // Whether this was copied by a button that Keyferry pressed.
    function intercepted(text) {
      outstanding = outstanding.filter(({ until }) => Date.now() < until);
      if (!outstanding.length) return false;
      // Of several buttons, it is not clear which one this was, and so which ones are left.
      if (outstanding.length > 1) outstanding.forEach((entry) => { entry.label = ''; });
      const { button, label } = outstanding.shift();
      copyPresses.set(button, 2);
      const value = text.trim();
      if (value && keys.likely(value) && !isOld(value)) {
        copies.set(value, label);
        huntedAt = 0;
        look();
      }
      return true;
    }

    // Says whether it is clear what to save.
    function settle(found, since) {
      // What is still missing has a label. No other value will do.
      const rest = partly && request.take ? Keys.named(found, request.take)?.value ?? keys.labelled(document, request.take) : undefined;
      const main = partly && request.take ? rest && { value: rest } : Keys.choose(found, request.take);
      const also = {};
      const missing = [];
      for (const [name, label] of Object.entries(request.also ?? {})) {
        const value = Keys.named(found, label)?.value ?? keys.labelled(document, label);
        if (value && value !== main?.value) also[name] = value;
        else missing.push(label);
      }
      // The page may still be drawing the rest. The key itself does not wait for ever: the
      // request then goes on for what is missing.
      if (main && (!missing.length || since > 4000)) {
        several = undefined;
        void save(main.value, { also });
        return true;
      }
      if (since < 4000) return false;
      several = [...new Set([...found.map(({ label }) => label || '(no label)'), ...keys.values(document).map(({ label }) => label)])].filter(Boolean);
      return false;
    }

    // What the page or the human copies. The value never gets to the clipboard if
    // Keyferry pressed the button itself.
    function listenForCopies() {
      const name = `keyferry-${crypto.randomUUID()}`;
      const got = (text, event) => {
        if (idle() >= HOLD && intercepted(text)) {
          event.preventDefault();
          event.stopImmediatePropagation();
        } else if (idle() < HOLD) {
          void copiedByHuman(text.trim());
        }
      };
      window.addEventListener(name, (event) => got(String(event.detail ?? ''), event), { signal: listeners.signal });
      window.addEventListener('copy', (event) => {
        if (!event.isTrusted) return; // The page made it up.
        const field = event.composedPath()[0];
        const selected = typeof field?.selectionStart === 'number' ? field.value.slice(field.selectionStart, field.selectionEnd) : String(getSelection());
        got(selected, event);
      }, { capture: true, signal: listeners.signal });
      void send({ type: 'hook', request_id: request.request_id, name });
    }

    async function copiedByHuman(text) {
      if (over || busy || !text) return;
      await sleep(100); // The page finishes its own copying first.
      const fresh = !isOld(text);
      if (fresh && (created || opened) && onHost() && keys.likely(text)) return void save(text, { copied: true });
      if (!keys.known(text) && !(created && keys.likely(text))) return;
      busy = true;
      show({
        title: `Is this the key for ${request.name}?`,
        lines: [`You just copied ${text.length} characters. Keyferry saves them and empties the clipboard. Your AI only gets the name.`],
        buttons: [['Save it', () => save(text, { copied: true }), true], ['No', back]],
      });
    }

    const wantedLabels = () => [request.take, ...Object.values(request.also ?? {})].filter(Boolean);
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
      const offered = created || opened ? found.filter((key) => !isOld(key)) : found;
      const lines = [];
      const away = !host || signIn();
      const offersFile = host && !button && Boolean(nextFile());
      if (away) lines.push(`Your AI needs “${request.name}”. Sign in or confirm that it is you, and Keyferry goes on by itself.`);
      else if (offered.length) lines.push('Is it one of these? Your AI only gets the name.');
      else if (partly) lines.push(`Still missing: ${wantedLabels().map((label) => `“${label}”`).join(' and ')}. Copy it on this page, or let the page show it: Keyferry saves it, too.`);
      else if (file) lines.push('If Chrome asks where to save it, just click “Save”. Keyferry takes the file from there into the vault.');
      else if (created) lines.push('Keyferry saves the new key as soon as it appears. If nothing happens, copy the key on this page: that saves it, too.');
      else if (working) lines.push('Keyferry fills in the form. What it cannot answer, your AI is asked.');
      else if (auto()) lines.push('Your AI is told what this page shows, and Keyferry goes on by itself.');
      else if (button) lines.push('Check the form. One click, and Keyferry creates the key and saves it.');
      else if (offersFile) lines.push('One click, and Keyferry downloads the key and saves it.');
      else lines.push('Create the key, then copy it on this page: that saves it. A key file you download here goes into the vault on its own.');
      const grantable = host && !auto() && !created && !signIn();
      show({
        title: away ? `Please sign in to ${request.host}` : file ? 'Waiting for the key file …' : `Your AI needs a key from ${request.host}`,
        lines,
        fields: host && !created ? form.list : [],
        keys: offered.slice(0, SHOWN).map((key) => [`${key.slice(0, 12)}…`, () => save(key)]),
        buttons: [
          ...(grantable ? [[offersFile ? 'Download key' : button && complete(button) ? 'Create key' : 'Create key for me', () => void grant(), true]] : []),
          ['Save copied key', savePasted], ['Move aside', panel.move], ['Cancel request', cancel],
        ],
      });
    }

    // A button for a file is what comes next.
    function nextFile() {
      if (auto() || created || form.here) return undefined;
      const next = nextNamed()?.button;
      return next ? Buttons.downloads(request.host).includes(next) : !creator() && Buttons.file(request.host)?.button;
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
        const names = (reply.stored ?? [request.name, ...Object.keys(also)]).join(' and ');
        if (reply.next?.length) {
          // The request goes on for the rest, and asks for it under its own name.
          hide();
          [value, ...Object.values(also)].forEach((one) => { old.add(one); copies.delete(one); });
          partly = true;
          created = true;
          createdAt = Date.now();
          await send({ type: 'kept', request_id: request.request_id, seen: seen() });
          busy = false;
          await follow();
          return void look();
        }
        end(`Saved as ${names}`, 'Your AI only knows the name. This page closes in a moment.');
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
