'use strict';

const HOST = 'dev.keyferry.host';
const UNAVAILABLE = { ok: false, message: 'Keyferry cannot be reached.' };
const REQUEST_ID = /^[0-9a-f]{32}$/;
const OPEN_PAGE = chrome.runtime.getURL('open.html');
const CLOSE_DELAY = 3000;

const native = (message) => new Promise((resolve) => {
  chrome.runtime.sendNativeMessage(HOST, message, (reply) => {
    resolve(chrome.runtime.lastError || !reply ? UNAVAILABLE : reply);
  });
});

// Rebuild every message from checked fields, so nothing else a compromised
// page process might send reaches the native host.
function toHostMessage(message, origin) {
  switch (message?.type) {
    case 'current':
      return { type: 'current', origin };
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
    return message?.type === 'claim' && sender.tab ? claim(sender.tab.id) : UNAVAILABLE;
  }
  const origin = trustedOrigin(sender);
  if (origin && message?.type === 'created') return { ok: await once(message.request_id) };
  const hostMessage = origin ? toHostMessage(message, origin) : null;
  if (!hostMessage) return UNAVAILABLE;
  if (!(await isEveryday())) return withState(hostMessage, await native(hostMessage));
  // The user's own tabs are none of our business.
  if (!(await ours(sender.tab, origin))) {
    return hostMessage.type === 'current' ? { ok: true, request: null } : UNAVAILABLE;
  }
  const reply = await withState(hostMessage, await native(hostMessage));
  if (reply.ok && hostMessage.type === 'capture') await finish(sender.tab.id, CLOSE_DELAY);
  if (reply.ok && hostMessage.type === 'cancel') await finish(sender.tab.id, 0);
  return reply;
}

// Full auto presses the button for a new key only once per request.
let asked = Promise.resolve();
const once = (id) => (asked = asked.then(async () => {
  const { created } = await chrome.storage.session.get('created');
  if (!REQUEST_ID.test(id) || created === id) return false;
  await chrome.storage.session.set({ created: id });
  return true;
}));

async function withState(message, reply) {
  if (message.type === 'current' && reply.request) {
    const { created } = await chrome.storage.session.get('created');
    reply.request.created = created === reply.request.request_id;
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

const openRequest = async () => (await chrome.storage.session.get('open')).open;

async function claim(tab) {
  const state = await hello();
  if (!state.ok) return state;
  if (!state.waiting) {
    setTimeout(() => void renew(state.version), 1000);
    return { ok: true, idle: true };
  }
  const reply = await native({ type: 'claim' });
  if (!reply.ok) return reply;
  await chrome.storage.session.set({ open: { id: reply.request_id, first: tab, tabs: [tab], origins: [] } });
  await chrome.tabs.update(tab, { url: reply.url });
  return { ok: true, wait: true };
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
    await chrome.storage.session.set({ open });
  }
  return true;
}

// The page may still show the key, so it does not stay open.
async function finish(tab, delay) {
  const open = await openRequest();
  await chrome.storage.session.remove('open');
  const tabs = new Set([tab, open?.first].filter(Boolean));
  setTimeout(() => { for (const id of tabs) chrome.tabs.remove(id).catch(() => {}); }, delay);
}

chrome.tabs.onRemoved.addListener(async (tab) => {
  const open = await openRequest();
  if (!open?.tabs.includes(tab)) return;
  open.tabs = open.tabs.filter((id) => id !== tab);
  if (open.tabs.length) {
    await chrome.storage.session.set({ open });
  } else {
    await chrome.storage.session.remove('open');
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
void look();
