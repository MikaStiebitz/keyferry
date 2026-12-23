'use strict';

const HOST = 'dev.keyferry.host';
const UNAVAILABLE = { ok: false, message: 'Keyferry cannot be reached.' };
const REQUEST_ID = /^[0-9a-f]{32}$/;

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
  const origin = trustedOrigin(sender);
  const hostMessage = origin ? toHostMessage(message, origin) : null;
  if (!hostMessage) {
    sendResponse(UNAVAILABLE);
    return false;
  }
  chrome.runtime.sendNativeMessage(HOST, hostMessage, (reply) => {
    sendResponse(chrome.runtime.lastError || !reply ? UNAVAILABLE : reply);
  });
  return true;
});
