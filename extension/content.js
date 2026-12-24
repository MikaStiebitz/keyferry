'use strict';

(() => {
  const FORM_PATH = '/settings/personal-access-tokens/new';
  const masker = new globalThis.KeyferryMasker();
  const panel = globalThis.keyferryPanel;
  const visible = new Set(); // tokens the human owns: never mask these again
  const handled = new Set(); // tokens already being processed
  let openRequest = null;
  let queriedPath = null;

  const inScope = () => location.pathname.startsWith('/settings/');
  const send = async (message) => {
    try {
      return (await chrome.runtime.sendMessage(message)) ?? { ok: false };
    } catch {
      return { ok: false, message: 'Keyferry was updated. Click “Show token”, copy it and add it in the Keyferry app (⌘N).' };
    }
  };

  // The daemon may still be busy starting Chrome. One failure must not decide.
  async function askCurrent() {
    let reply;
    for (const pause of [0, 300, 1000, 2500]) {
      if (pause) await new Promise((resolve) => setTimeout(resolve, pause));
      reply = await send({ type: 'current' });
      if (reply.ok) break;
    }
    // A request for another website is up to web.js.
    return reply.request?.host ? { ok: true, request: null } : reply;
  }

  function scan(root) {
    if (!inScope()) return;
    for (const token of masker.scan(root, visible)) {
      if (!handled.has(token)) {
        handled.add(token);
        void process(token);
      }
    }
  }

  async function process(token) {
    const reply = await askCurrent();
    if (reply.ok) openRequest = reply.request ?? null;
    if (openRequest) await capture(token, openRequest);
    else if (reply.ok) release(token);
    else refused(token, reply.message, () => process(token));
  }

  function refused(token, reason, retry) {
    panel.show({
      title: 'Token not saved',
      lines: [reason || 'Keyferry cannot be reached.', 'The token is hidden on this page.'],
      buttons: [
        ['Try again', retry],
        ['Show token', () => { release(token); panel.hide(); }],
      ],
    });
  }

  async function capture(token, request) {
    panel.show({ title: 'Saving the token …' });
    const reply = await send({ type: 'capture', request_id: request.request_id, value: token });
    if (reply.ok) {
      openRequest = null;
      masker.forget(token);
      panel.show({
        title: `Saved as ${request.name}`,
        lines: ['Your AI only knows the name. This page closes in a moment.'],
      });
      return;
    }
    refused(token, reply.message, () => capture(token, request));
  }

  function release(token) {
    visible.add(token);
    masker.restore(token);
  }

  async function announce() {
    const path = location.pathname;
    if (path === queriedPath || !path.startsWith(FORM_PATH)) return;
    queriedPath = path;
    const reply = await askCurrent();
    if (!reply.ok || !reply.request) return;
    openRequest = reply.request;
    offer(reply.request);
  }

  function offer(request) {
    const { name, permissions, expires_in_days: days } = request;
    const until = new Date(Date.now() + days * 864e5).toLocaleDateString('en-US', { dateStyle: 'long' });
    const rights = Object.entries(permissions).map(([key, level]) => `${key}: ${level}`);
    panel.show({
      title: 'Your AI is requesting a GitHub token',
      lines: [
        `Name: ${name}`,
        `Permissions: ${rights.join(', ')}`,
        `Valid until: ${until} (${days} ${days === 1 ? 'day' : 'days'})`,
        'Check the permissions, pick the repositories and click “Generate token”. ' +
          'Keyferry takes the value, your AI does not see it.',
      ],
      buttons: [['Cancel request', () => ask(request)]],
    });
  }

  // A click meant for the page can land on the panel.
  function ask(request) {
    panel.show({
      title: 'Cancel this request?',
      lines: ['Your AI then does not get the token.'],
      buttons: [['Keep going', () => offer(request), true], ['Yes, cancel', () => cancel(request)]],
    });
  }

  async function cancel(request) {
    const reply = await send({ type: 'cancel', request_id: request.request_id });
    if (!reply.ok) {
      panel.show({ title: 'Could not cancel', lines: ['Just close this page.'] });
      return;
    }
    openRequest = null;
    panel.show({ title: 'Request cancelled', lines: ['You can close this page.'] });
  }

  new MutationObserver((mutations) => {
    for (const { type, target, addedNodes } of mutations) {
      if (type === 'childList') addedNodes.forEach(scan);
      else scan(target);
    }
    void announce();
  }).observe(document, { subtree: true, childList: true, characterData: true, attributes: true });

  // Value properties change without a mutation.
  const rescan = () => { scan(document); void announce(); };
  document.addEventListener('input', rescan, true);
  document.addEventListener('DOMContentLoaded', rescan);
  addEventListener('load', rescan);
  document.addEventListener('turbo:load', rescan);
})();
