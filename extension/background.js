'use strict';

const HOST = 'dev.keyferry.host';
const UNAVAILABLE = { ok: false, message: 'Keyferry ist nicht erreichbar.' };
const REQUEST_ID = /^[0-9a-f]{32}$/;

// Rebuild every message from checked fields, so nothing else a compromised
// page process might send reaches the native host.
function toHostMessage(message) {
  switch (message?.type) {
    case 'current':
      return { type: 'current' };
    case 'cancel':
      return REQUEST_ID.test(message.request_id)
        ? { type: 'cancel', request_id: message.request_id }
        : null;
    case 'capture':
      return REQUEST_ID.test(message.request_id) &&
        typeof message.value === 'string' &&
        message.value.length <= 512
        ? { type: 'capture', request_id: message.request_id, value: message.value }
        : null;
    default:
      return null;
  }
}

function isTrustedSender(sender) {
  return (
    sender.id === chrome.runtime.id &&
    sender.frameId === 0 &&
    sender.origin === 'https://github.com' &&
    typeof sender.url === 'string' &&
    new URL(sender.url).origin === 'https://github.com'
  );
}

chrome.runtime.onMessage.addListener((message, sender, sendResponse) => {
  const hostMessage = isTrustedSender(sender) ? toHostMessage(message) : null;
  if (!hostMessage) {
    sendResponse(UNAVAILABLE);
    return false;
  }
  chrome.runtime.sendNativeMessage(HOST, hostMessage, (reply) => {
    sendResponse(chrome.runtime.lastError || !reply ? UNAVAILABLE : reply);
  });
  return true;
});
