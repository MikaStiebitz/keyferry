'use strict';

const HOST = 'dev.keyferry.host';
const UNAVAILABLE = { ok: false, message: 'Keyferry does not answer. Open the Keyferry app, then try again.' };
const ENDED = { ok: false, message: 'This request has ended. Ask your AI to request the key again, or add it in the Keyferry app (⌘N).' };
const REFUSED = { ok: false, message: 'Invalid message.' };
const REQUEST_ID = /^[0-9a-f]{32}$/;
const OPEN_PAGE = chrome.runtime.getURL('open.html');
const CLOSE_DELAY = 3000;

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
}));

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
          },
        }
        : null;
    case 'cancel':
      return REQUEST_ID.test(message.request_id)
        ? { type: 'cancel', request_id: message.request_id }
        : null;
    case 'capture':
      return REQUEST_ID.test(message.request_id) &&
        typeof message.value === 'string' &&
        message.value.length <= 65536
        ? { type: 'capture', request_id: message.request_id, origin, value: message.value }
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
    return message?.type === 'claim' && sender.tab ? claim(sender.tab.id) : REFUSED;
  }
  const origin = trustedOrigin(sender);
  if (origin && message?.type === 'created') return { ok: await created(message) };
  if (origin && message?.type === 'pressed') return { ok: await pressed(message) };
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
  if (reply.ok && hostMessage.type === 'capture') await finish(sender.tab.id, CLOSE_DELAY);
  if (reply.ok && hostMessage.type === 'cancel') await finish(sender.tab.id, 0);
  return reply;
}

// What full auto has done for a request: which buttons it pressed, and for which
// version of the request it asked for the key. Survives new pages and an update.
const PRESSES = 12;
const CREATIONS = 3;
let noting = Promise.resolve();
const note = (id, change) => (noting = noting.catch(() => {}).then(async () => {
  if (!REQUEST_ID.test(id)) return false;
  const { progress } = await chrome.storage.local.get('progress');
  const next = change(progress?.id === id ? progress : { id, pressed: [], created: [] });
  if (next) await chrome.storage.local.set({ progress: next });
  return Boolean(next);
}));

// Once for each version of a request, or a page that loads again makes a second key.
const created = ({ request_id: id, revision }) => note(id, (now) =>
  Number.isInteger(revision) && !now.created.includes(revision) && now.created.length < CREATIONS &&
  { ...now, created: [...now.created, revision] });

const pressed = ({ request_id: id, label }) => note(id, (now) =>
  typeof label === 'string' && now.pressed.length < PRESSES && { ...now, pressed: [...now.pressed, label] });

async function withState(message, reply) {
  if (message.type === 'current' && reply.request) {
    const { progress } = await chrome.storage.local.get('progress');
    const mine = progress?.id === reply.request.request_id ? progress : undefined;
    reply.request.created = mine?.created.includes(reply.request.revision) ?? false;
    reply.request.pressed = mine?.pressed ?? [];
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
  const reply = await native({ type: 'hello' });
  if (reply.ok) await chrome.storage.local.set({ everyday: reply.everyday });
  return reply;
}

// After an update of Keyferry, Chrome keeps running the old extension until it is
// loaded again. Tried once per version, and never while a request is open.
async function renew(version) {
  if (!version || version === chrome.runtime.getManifest().version || (await openRequest())) return;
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
  // The page is still there, perhaps with the key on it. No second one next to it.
  if (same?.url === reply.url && (await bringBack(same))) {
    setTimeout(() => chrome.tabs.remove(tab).catch(() => {}), 100);
    return { ok: true, wait: true };
  }
  await chrome.storage.local.set({
    open: {
      id: reply.request_id, url: reply.url, at: Date.now(), first: tab,
      tabs: [...(same?.tabs ?? []), tab], origins: same?.origins ?? [],
    },
  });
  await chrome.tabs.update(tab, { url: reply.url });
  return { ok: true, wait: true };
}

async function bringBack(open) {
  for (const id of new Set([open.first, ...open.tabs])) {
    try {
      const tab = await chrome.tabs.update(id, { active: true });
      await chrome.windows.update(tab.windowId, { focused: true });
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
    chrome.scripting.executeScript({ target: { tabId }, files: ['form.js', 'panel.js', 'web.js'] }).catch(() => {});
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

// The page may still show the key, so it does not stay open.
async function finish(tab, delay) {
  const open = await openRequest();
  await chrome.storage.local.remove('open');
  const tabs = new Set([tab, open?.first].filter(Boolean));
  setTimeout(() => { for (const id of tabs) chrome.tabs.remove(id).catch(() => {}); }, delay);
}

chrome.tabs.onRemoved.addListener(async (tab) => {
  const open = await openRequest();
  if (!open?.tabs.includes(tab)) return;
  open.tabs = open.tabs.filter((id) => id !== tab);
  if (open.tabs.length) {
    await chrome.storage.local.set({ open });
  } else {
    await chrome.storage.local.remove('open');
    await native({ type: 'cancel', request_id: open.id });
  }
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
  await finish(open.first, CLOSE_DELAY);
  await chrome.downloads.erase({ id });
});

// Tells Keyferry that this Chrome can take requests.
chrome.runtime.onStartup.addListener(hello);
chrome.runtime.onInstalled.addListener(hello);
// Runs whenever Chrome wakes this worker up.
void reconnect();
void look();
