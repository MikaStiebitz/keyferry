'use strict';

const HOST = 'dev.keyferry.host';
// Of this very code. Started again after an update, Chrome reads the new manifest and may
// still run an old copy of this file, so the manifest does not tell.
const VERSION = '0.2.3';
const UNAVAILABLE = { ok: false, message: 'Keyferry does not answer. Open the Keyferry app, then try again.' };
const ENDED = { ok: false, message: 'This request has ended. Ask your AI to request the key again, or add it in the Keyferry app (⌘N).' };
const REFUSED = { ok: false, message: 'Invalid message.' };
const REQUEST_ID = /^[0-9a-f]{32}$/;
const OPEN_PAGE = chrome.runtime.getURL('open.html');
const CLOSE_DELAY = 3000;
const SCRIPTS = ['dom.js', 'form.js', 'buttons.js', 'keys.js', 'masker.js', 'panel.js', 'web.js'];

const once = (message) => new Promise((resolve) => {
  chrome.runtime.sendNativeMessage(HOST, message, (reply) => {
    resolve(chrome.runtime.lastError || !reply ? null : reply);
  });
});

// While Keyferry is being updated, its program is not there for a moment.
async function native(message) {
  for (const pause of [0, 400, 1200, 3000]) {
    if (pause) await new Promise((resolve) => setTimeout(resolve, pause));
    const reply = await once(message);
    if (reply) return reply;
  }
  return UNAVAILABLE;
}

const texts = (list) => (Array.isArray(list) ? list : []).filter((text) => typeof text === 'string').slice(0, 60).map((text) => text.slice(0, 300));
const fields = (list) => (Array.isArray(list) ? list : []).slice(0, 60).map((field) => ({
  name: String(field?.name ?? '').slice(0, 300), options: texts(field?.options), required: field?.required === true,
  open: field?.open === true, problem: ['not_here', 'no_such_option', 'resets', 'unclear'].includes(field?.problem) ? field.problem : null,
}));
const isKey = (value) => typeof value === 'string' && value.length <= 65536;
// Further values from the same page: name of the secret → value.
function more(also) {
  const entries = Object.entries(also ?? {});
  return entries.length <= 5 && entries.every(([name, value]) => name.length <= 40 && isKey(value)) ? Object.fromEntries(entries) : null;
}

// Rebuild every message from checked fields, so nothing else a compromised
// page process might send reaches the native host.
function toHostMessage(message, origin) {
  switch (message?.type) {
    case 'current':
      return { type: 'current', origin, visible: message.visible === true };
    case 'report':
      return REQUEST_ID.test(message.request_id) && message.page
        ? {
          type: 'report', request_id: message.request_id, origin,
          page: {
            state: String(message.page.state), address: String(message.page.address).slice(0, 2000),
            not_set: fields(message.page.not_set), other_fields: fields(message.page.other_fields),
            buttons: texts(message.page.buttons), messages: texts(message.page.messages),
            disabled_buttons: texts(message.page.disabled_buttons), set_by_user: texts(message.page.set_by_user),
            values: texts(message.page.values), title: String(message.page.title ?? '').slice(0, 300),
          },
        }
        : null;
    case 'cancel':
      return REQUEST_ID.test(message.request_id)
        ? { type: 'cancel', request_id: message.request_id }
        : null;
    case 'capture':
      return REQUEST_ID.test(message.request_id) && isKey(message.value) && more(message.also)
        ? { type: 'capture', request_id: message.request_id, origin, value: message.value, also: more(message.also) }
        : null;
    case 'issuer':
      return REQUEST_ID.test(message.request_id) &&
        typeof message.issuer === 'string' &&
        message.issuer.length === 36
        ? { type: 'issuer', request_id: message.request_id, origin, issuer: message.issuer }
        : null;
    default:
      return null;
  }
}

// Chrome fills in the sender, a page cannot forge it. The daemon decides which
// origin may answer which request.
function trustedOrigin(sender) {
  const trusted =
    sender.id === chrome.runtime.id &&
    sender.frameId === 0 &&
    typeof sender.url === 'string' &&
    sender.origin?.startsWith('https://') &&
    new URL(sender.url).origin === sender.origin;
  return trusted ? sender.origin : null;
}

chrome.runtime.onMessage.addListener((message, sender, sendResponse) => {
  answer(message, sender).then(sendResponse, () => sendResponse(UNAVAILABLE));
  return true;
});

async function answer(message, sender) {
  if (sender.id === chrome.runtime.id && sender.url === OPEN_PAGE) {
    if (message?.type === 'version') return { version: VERSION };
    return message?.type === 'claim' && sender.tab ? claim(sender.tab.id) : REFUSED;
  }
  const origin = trustedOrigin(sender);
  if (origin && Object.hasOwn(notes, message?.type)) return notes[message.type](message, sender);
  const hostMessage = origin ? toHostMessage(message, origin) : null;
  if (!hostMessage) return REFUSED;
  if (!(await isEveryday())) return withState(hostMessage, await native(hostMessage));
  // The user's own tabs are none of our business. Only ours ever learned the ID of
  // the request, so whoever has it may answer. Keyferry checks it once more.
  const mine = await ours(sender.tab, origin);
  if (hostMessage.type === 'current' && !mine) return { ok: true, request: null };
  const reply = await withState(hostMessage, await native(hostMessage));
  if (hostMessage.type === 'current' && reply.ok) {
    const open = await openRequest();
    if (reply.request?.request_id !== open?.id) return { ok: true, request: null };
  }
  if (!reply.ok && /request is not open/i.test(reply.message ?? '')) return ENDED;
  // Some requests ask for more than one value.
  if (reply.ok && hostMessage.type === 'capture' && !reply.next?.length) await finish(sender.tab.id, CLOSE_DELAY);
  if (reply.ok && hostMessage.type === 'cancel') await finish(sender.tab.id, 0, true);
  return reply;
}

// What was done for a request: which buttons were pressed, and for which version of
// the request the key was asked for. Survives new pages and an update.
const PRESSES = 24;
const CREATIONS = 3;
const OPENINGS = 6;
const RETURNS = 3;
const FILES = 6;
const ARRIVES = 10_000; // A page so soon after Keyferry pressed something is its doing.
const FRESH = {
  pressed: [], presses: 0, created: [], openings: [], opened: null, seen: [], granted: null, stopped: false, partly: false,
  prepared: 0, returns: 0, paths: [], until: 0, files: [],
};
let noting = Promise.resolve();
const note = (id, change) => (noting = noting.catch(() => {}).then(async () => {
  if (!REQUEST_ID.test(id)) return false;
  const { progress } = await chrome.storage.local.get('progress');
  const next = change(progress?.id === id ? { ...FRESH, ...progress } : { ...FRESH, id });
  if (next) await chrome.storage.local.set({ progress: next });
  return next;
}));
const noted = async (id, change) => ({ ok: Boolean(await note(id, change)) });
const prints = (list) => (Array.isArray(list) ? list : []).filter(Number.isInteger).slice(-300);

const notes = {
  // Once for each version of a request, or a page that loads again makes a second key.
  created: ({ request_id: id, revision, seen }) => noted(id, (now) => Number.isInteger(revision) && !now.created.includes(revision) &&
    now.created.length < CREATIONS && { ...now, created: [...now.created, revision], opened: null, seen: prints(seen) }),
  // `name` is what the agent calls the button. Without it, it was Keyferry's own idea.
  // A button that may create a key right away gets only one press, unless it turned out
  // that it just opens the form: `opening` says which button it is.
  pressed: async ({ request_id: id, revision, name, opening, path, load, url, seen }) => {
    const at = Date.now();
    const now = await note(id, (now) => {
      if (now.presses >= PRESSES || typeof path !== 'string') return false;
      const next = { ...now, presses: now.presses + 1, until: at + ARRIVES };
      if (typeof opening === 'string') {
        const key = `${revision} ${opening}`.slice(0, 400);
        const before = now.openings.filter((entry) => entry.key === key);
        if (now.openings.length >= OPENINGS || before.some(({ form }) => !form)) return false;
        // The form is opened once more, and what was pressed in there begins again.
        if (before.length) next.pressed = now.pressed.filter((entry) => entry.path !== path || entry.at <= before[0].at);
        Object.assign(next, { openings: [...now.openings, { key, at, form: false }], opened: revision, seen: prints(seen) });
      }
      if (typeof name === 'string') next.pressed = [...next.pressed, { name: name.slice(0, 300), path, load, url, at }];
      return next;
    });
    return { ok: Boolean(now), refused: !now, pressed: now ? now.pressed : undefined };
  },
  // The button that gives the key as a file. Some services do that only once, so each one
  // is pressed once for each version of a request.
  file: async ({ request_id: id, revision, key, name, path, load, url, seen }) => {
    const at = Date.now();
    const now = await note(id, (now) => {
      const entry = `${revision} ${key}`.slice(0, 400);
      if (!Number.isInteger(revision) || typeof path !== 'string' || now.files.includes(entry) || now.files.length >= FILES) return false;
      return {
        ...now, files: [...now.files, entry], opened: null,
        created: [...new Set([...now.created, revision])],
        seen: now.created.includes(revision) ? now.seen : prints(seen),
        pressed: typeof name === 'string' ? [...now.pressed, { name: name.slice(0, 300), path, load, url, at }] : now.pressed,
      };
    });
    return { ok: Boolean(now), pressed: now ? now.pressed : undefined };
  },
  // The button was gone before it could be pressed.
  missed: ({ request_id: id, name, opening }) => noted(id, (now) => ({
    ...now,
    pressed: typeof name === 'string' ? now.pressed.slice(0, -1) : now.pressed,
    ...(typeof opening === 'string' && { openings: now.openings.slice(0, -1), opened: null }),
  })),
  // The human pressed a button that may show a key right away.
  opened: ({ request_id: id, revision, seen }) => noted(id, (now) => ({ ...now, opened: revision, seen: prints(seen) })),
  // Some of the values are saved, and the request goes on for the rest.
  kept: ({ request_id: id, seen }) => noted(id, (now) => ({ ...now, partly: true, seen: prints(seen) })),
  // It opened the form instead.
  formed: ({ request_id: id }) => noted(id, (now) => ({
    ...now, opened: null, openings: now.openings.map((entry, at, all) => (at === all.length - 1 ? { ...entry, form: true } : entry)),
  })),
  // The human wants Keyferry to do the rest of this one request, on this website.
  granted: ({ request_id: id, revision, host }) => noted(id, (now) => ({ ...now, granted: { revision, host }, stopped: false })),
  // Counts in every tab, and after a reload.
  stopped: ({ request_id: id }) => noted(id, (now) => ({ ...now, granted: null, stopped: true })),
  // Where the page is now. Did Keyferry lead there, or the human?
  at: async ({ request_id: id, path, sign_in: signIn, arrived }) => {
    let strayed = false;
    const { ok } = await noted(id, (now) => {
      if (typeof path !== 'string') return false;
      // Signing in may lead anywhere afterwards.
      if (signIn === true) return { ...now, until: 0 };
      const known = now.paths.includes(path);
      strayed = arrived !== true && !known && Date.now() > now.until;
      if (strayed) return now;
      // From the form on, only what Keyferry presses leads anywhere.
      return { ...now, paths: known ? now.paths : [...now.paths, path].slice(-20), until: arrived === true ? 0 : now.until };
    });
    return { ok, strayed };
  },
  // Back to the start, so the way there begins again.
  returned: async ({ request_id: id }) => ({
    ok: Boolean(await note(id, (now) => now.returns < RETURNS &&
      { ...now, returns: now.returns + 1, pressed: [], opened: null, until: Date.now() + ARRIVES })),
  }),
  // The copy buttons of the page. Only on a page of the open request.
  hook: async ({ request_id: id, name }, sender) => {
    if (!REQUEST_ID.test(id) || !/^keyferry-[0-9a-f-]{36}$/.test(name) || !sender.tab) return REFUSED;
    await chrome.scripting.executeScript({
      target: { tabId: sender.tab.id, frameIds: [0] }, world: 'MAIN', injectImmediately: true, func: hookCopies, args: [name],
    });
    return { ok: true };
  },
};

// Runs in the page itself. Tells Keyferry what the page wants to copy. If Keyferry
// takes it, it never gets to the clipboard. A page learns nothing from this: it has
// the key anyway.
function hookCopies(name) {
  const taken = (text) => !window.dispatchEvent(new CustomEvent(name, { detail: String(text), cancelable: true }));
  const proto = globalThis.Clipboard?.prototype;
  if (proto) {
    const { writeText, write } = proto;
    proto.writeText = function (text) {
      return taken(text) ? Promise.resolve() : writeText.call(this, text);
    };
    proto.write = async function (items) {
      for (const item of items) {
        if (item.types.includes('text/plain') && taken(await (await item.getType('text/plain')).text())) return undefined;
      }
      return write.call(this, items);
    };
  }
  // Without a real click, Chrome does not even begin with this one.
  const { execCommand } = Document.prototype;
  Document.prototype.execCommand = function (command, ...rest) {
    if (/^copy$/i.test(command) && !navigator.userActivation?.isActive) {
      const field = this.activeElement;
      const text = typeof field?.selectionStart === 'number' ? field.value.slice(field.selectionStart, field.selectionEnd) : String(this.getSelection());
      if (text && taken(text)) return true;
    }
    return execCommand.call(this, command, ...rest);
  };
}

async function withState(message, reply) {
  if (message.type === 'current' && reply.request) {
    const { progress } = await chrome.storage.local.get('progress');
    const mine = { ...FRESH, ...(progress?.id === reply.request.request_id && progress) };
    Object.assign(reply.request, {
      created: mine.created.includes(reply.request.revision),
      pressed: mine.pressed, opened: mine.opened === reply.request.revision, seen: mine.seen, stopped: mine.stopped, partly: mine.partly,
      file: mine.files.some((entry) => entry.startsWith(`${reply.request.revision} `)),
      granted: mine.granted?.host === reply.request.host,
      // The agent changed the request after the human said yes.
      changed: mine.granted?.revision !== reply.request.revision,
      prepared: reply.request.prepared === true, prepared_load: mine.prepared,
    });
  }
  return reply;
}

// --- The Chrome that the user browses with ----------------------------------

// Never changes for a Chrome profile, so one answer is enough.
async function isEveryday() {
  const { everyday } = await chrome.storage.local.get('everyday');
  return everyday ?? (await hello()).everyday ?? false;
}

async function hello() {
  const reply = await native({ type: 'hello', version: VERSION });
  if (reply.ok) await chrome.storage.local.set({ everyday: reply.everyday });
  return reply;
}

// Tells Keyferry that this Chrome can take requests, and takes the one that waits, for
// example because this extension was just updated. Usually Keyferry opens the page.
async function begin() {
  const { refreshed } = await chrome.storage.local.get('refreshed');
  if (refreshed?.spare) {
    const { spare, ...rest } = refreshed;
    await chrome.storage.local.set({ refreshed: rest });
    if (await chrome.tabs.update(spare, { url: OPEN_PAGE }).catch(() => null)) return;
  }
  if (!(await hello()).waiting) return;
  await new Promise((resolve) => setTimeout(resolve, 2500));
  const open = await chrome.runtime.getContexts({ contextTypes: ['TAB'], documentUrls: [OPEN_PAGE] });
  if (!open.length && (await hello()).waiting) await chrome.tabs.create({ url: OPEN_PAGE });
}

// After an update of Keyferry, Chrome keeps running the old extension until it is
// loaded again. Tried once per version, and never while a request is open.
async function renew(version) {
  if (!version || version === VERSION || (await openRequest())) return;
  const { renewed } = await chrome.storage.local.get('renewed');
  if (renewed === version) return;
  await chrome.storage.local.set({ renewed: version });
  chrome.runtime.reload();
}

const HELLO_EVERY = 10 * 60 * 1000;
async function look() {
  const { looked = 0 } = await chrome.storage.session.get('looked');
  if (Date.now() - looked < HELLO_EVERY) return;
  await chrome.storage.session.set({ looked: Date.now() });
  const { everyday } = await chrome.storage.local.get('everyday');
  if (everyday) await renew((await hello()).version);
}

// Kept outside of the session, which ends when the extension is loaded again.
const FORGET = 6 * 60 * 60 * 1000;
async function openRequest() {
  const { open } = await chrome.storage.local.get('open');
  return open && Date.now() - open.at < FORGET ? open : undefined;
}

async function claim(tab) {
  const state = await hello();
  if (!state.ok) return state;
  if (!state.waiting) {
    setTimeout(() => void renew(state.version), 1000);
    return { ok: true, idle: true };
  }
  const reply = await native({ type: 'claim' });
  if (!reply.ok) return reply;
  const before = await openRequest();
  const same = before?.id === reply.request_id ? before : undefined;
  const open = (first, taken = same?.taken) => chrome.storage.local.set({
    open: {
      id: reply.request_id, url: reply.url, at: Date.now(), first, taken,
      tabs: [...new Set([...(same?.tabs ?? []), first])], origins: same?.origins ?? [],
    },
  });
  const close = () => setTimeout(() => chrome.tabs.remove(tab).catch(() => {}), 100);
  await note(reply.request_id, (now) => ({ ...now, until: Date.now() + 2 * ARRIVES, prepared: 0 }));
  // The agent has filled in the form in a tab of its own.
  const prepared = reply.prepared ? await preparedTab(reply.url, tab, same) : undefined;
  if (prepared) {
    await open(prepared.id, prepared.id);
    // Loaded again, the page has lost what the agent filled in.
    const load = await chrome.scripting.executeScript({ target: { tabId: prepared.id }, func: () => performance.timeOrigin }).catch(() => []);
    await note(reply.request_id, (now) => ({ ...now, paths: [...now.paths, new URL(prepared.url).pathname], prepared: load[0]?.result ?? 0 }));
    await front(prepared.id);
    await wake(prepared.id);
    close();
    return { ok: true, wait: true };
  }
  if (same) {
    // The page is still there, perhaps with the key on it. No second one next to it.
    if (same.url === reply.url && (await bringBack(same))) {
      close();
      return { ok: true, wait: true };
    }
    // The agent corrected the address, and no key was made yet.
    const { progress } = await chrome.storage.local.get('progress');
    if (same.url !== reply.url && !progress?.created?.length && (await bringBack(same, reply.url))) {
      await chrome.storage.local.set({ open: { ...same, url: reply.url, at: Date.now() } });
      close();
      return { ok: true, wait: true };
    }
  }
  await open(tab);
  await chrome.tabs.update(tab, { url: reply.url });
  return { ok: true, wait: true };
}

// The tab that is most likely the one with the form: same website, the closest
// address, used last. One of the agent's own comes before one that Keyferry opened.
async function preparedTab(address, not, same) {
  const wanted = new URL(address);
  const bare = (host) => host.replace(/^www\./, '');
  const alike = (url) => {
    const [one, two] = [url.pathname, wanted.pathname].map((path) => path.split('/').filter(Boolean));
    let equal = 0;
    while (equal < one.length && one[equal] === two[equal]) equal += 1;
    return equal * 2 + (one.length === two.length && equal === one.length ? 1 : 0);
  };
  return (await chrome.tabs.query({ url: 'https://*/*' }))
    .filter((tab) => tab.id !== not && bare(new URL(tab.url).hostname) === bare(wanted.hostname))
    .map((tab) => ({ tab, rank: alike(new URL(tab.url)), own: same?.tabs.includes(tab.id) ? 1 : 0 }))
    // Any other page of the website is not the one with the form.
    .filter(({ rank }) => rank > 0 || !wanted.pathname.replaceAll('/', ''))
    .sort((one, two) => two.rank - one.rank || one.own - two.own || (two.tab.lastAccessed ?? 0) - (one.tab.lastAccessed ?? 0))[0]?.tab;
}

async function front(id, url) {
  const tab = await chrome.tabs.update(id, { active: true, ...(url && { url }) });
  await chrome.windows.update(tab.windowId, { focused: true });
}

// Its scripts found no request when the page was loaded, or were never there.
async function wake(tabId) {
  await chrome.scripting.executeScript({ target: { tabId }, files: SCRIPTS }).catch(() => {});
  await chrome.tabs.sendMessage(tabId, { type: 'wake' }).catch(() => {});
}

async function bringBack(open, url) {
  for (const id of new Set([open.first, ...open.tabs])) {
    try {
      await front(id, url);
      return true;
    } catch {
      // Closed.
    }
  }
  return false;
}

// Chrome cuts off the scripts in open pages when it loads the extension again.
// Without new ones, a page with a key on it could no longer hand it over.
async function reconnect() {
  const { connected } = await chrome.storage.session.get('connected');
  if (connected) return;
  await chrome.storage.session.set({ connected: true });
  const open = await openRequest();
  for (const tabId of open?.tabs ?? []) {
    chrome.scripting.executeScript({ target: { tabId }, files: SCRIPTS }).catch(() => {});
  }
}

// Pages may ask at the same time. One after the other, or notes get lost.
let turn = Promise.resolve();
const ours = (tab, origin) => (turn = turn.then(() => belongs(tab, origin), () => belongs(tab, origin)));

// The tab that Keyferry opened, and tabs opened from there.
async function belongs(tab, origin) {
  const open = await openRequest();
  if (!open || !tab) return false;
  const known = open.tabs.includes(tab.id);
  if (!known && !open.tabs.includes(tab.openerTabId)) return false;
  if (!known || !open.origins.includes(origin)) {
    open.tabs = [...new Set([...open.tabs, tab.id])];
    open.origins = [...new Set([...open.origins, origin])];
    await chrome.storage.local.set({ open });
  }
  return true;
}

// The page may still show the key, so it does not stay open. A tab that was there before
// the request stays if there is no key.
async function finish(tab, delay, cancelled = false) {
  const open = await openRequest();
  await chrome.storage.local.remove(['open', 'progress']);
  const tabs = new Set([tab, open?.first].filter((id) => id && !(cancelled && id === open?.taken)));
  setTimeout(() => { for (const id of tabs) chrome.tabs.remove(id).catch(() => {}); }, delay);
}

chrome.tabs.onRemoved.addListener(async (tab) => {
  const open = await openRequest();
  if (!open?.tabs.includes(tab)) return;
  open.tabs = open.tabs.filter((id) => id !== tab);
  if (open.tabs.length) {
    await chrome.storage.local.set({ open });
  } else {
    await chrome.storage.local.remove(['open', 'progress']);
    await native({ type: 'cancel', request_id: open.id });
  }
});

// Chrome gives a page that it drew ahead, or took out of memory, a new number.
chrome.tabs.onReplaced.addListener(async (added, removed) => {
  const open = await openRequest();
  if (!open?.tabs.includes(removed)) return;
  const swap = (id) => (id === removed ? added : id);
  await chrome.storage.local.set({ open: { ...open, first: swap(open.first), taken: swap(open.taken), tabs: open.tabs.map(swap) } });
});

function originOf(url) {
  try {
    return new URL(url.replace(/^blob:/, '')).origin;
  } catch {
    return null;
  }
}

// Some services hand out a key only as a file. In its own Chrome, Keyferry looks
// after downloads itself.
chrome.downloads.onChanged.addListener(async ({ id, state }) => {
  if (state?.current !== 'complete') return;
  const open = await openRequest();
  if (!open) return;
  const [item] = await chrome.downloads.search({ id });
  const origin = [item?.referrer, item?.url, item?.finalUrl]
    .map((url) => originOf(url ?? ''))
    .find((from) => open.origins.includes(from));
  if (!origin) return;
  const reply = await native({ type: 'file', request_id: open.id, origin, path: item.filename });
  if (!reply.ok) return;
  if (!reply.next?.length) await finish(open.first, CLOSE_DELAY);
  await chrome.downloads.erase({ id });
});

chrome.runtime.onStartup.addListener(begin);
chrome.runtime.onInstalled.addListener(begin);
// Runs whenever Chrome wakes this worker up.
void reconnect();
void look();
