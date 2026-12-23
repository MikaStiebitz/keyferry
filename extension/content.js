'use strict';

(() => {
  const FORM_PATH = '/settings/personal-access-tokens/new';
  const masker = new globalThis.KeyferryMasker();
  const visible = new Set(); // tokens the human owns: never mask these again
  const handled = new Set(); // tokens already being processed
  let openRequest = null;
  let queriedPath = null;

  const inScope = () => location.pathname.startsWith('/settings/');
  const send = async (message) => {
    try {
      return (await chrome.runtime.sendMessage(message)) ?? { ok: false };
    } catch {
      return { ok: false };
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
    return reply;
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
        lines: ['Your AI only knows the name. This window will close in a moment.'],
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
    const { name, permissions, expires_in_days: days } = reply.request;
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
      buttons: [['Cancel request', () => cancel(reply.request)]],
    });
  }

  async function cancel(request) {
    const reply = await send({ type: 'cancel', request_id: request.request_id });
    if (!reply.ok) {
      panel.show({ title: 'Could not cancel', lines: ['Just close this window.'] });
      return;
    }
    openRequest = null;
    panel.show({ title: 'Request cancelled', lines: ['You can close this window.'] });
  }

  const panel = (() => {
    let host;
    let box;
    const element = (tag, text) => {
      const node = document.createElement(tag);
      node.textContent = text;
      return node;
    };
    function mount() {
      if (host?.isConnected) return;
      if (!host) {
        host = document.createElement('div');
        const root = host.attachShadow({ mode: 'closed' });
        const sheet = new CSSStyleSheet();
        sheet.replaceSync(`
          :host { all: initial; position: fixed; top: 76px; right: 16px; z-index: 2147483647; }
          section {
            box-sizing: border-box; width: 280px; padding: 16px; border-radius: 10px;
            color-scheme: light dark; font: 14px/1.45 -apple-system, system-ui, sans-serif;
            color: light-dark(#1f2328, #f0f6fc); background: light-dark(#fff, #151b23);
            border: 1px solid light-dark(#d1d9e0, #3d444d);
            box-shadow: 0 8px 24px rgb(0 0 0 / 0.18);
          }
          h2 { margin: 0; font-size: 15px; line-height: 1.3; }
          p { margin: 8px 0 0; overflow-wrap: anywhere; }
          button {
            margin: 12px 8px 0 0; padding: 6px 12px; font: inherit; color: inherit;
            background: light-dark(#f6f8fa, #212830); cursor: pointer;
            border: 1px solid light-dark(#d1d9e0, #3d444d); border-radius: 6px;
          }
          button:focus-visible { outline: 2px solid light-dark(#0969da, #4493f8); outline-offset: 2px; }
        `);
        root.adoptedStyleSheets = [sheet];
        box = document.createElement('section');
        box.setAttribute('role', 'status');
        box.setAttribute('aria-live', 'polite');
        root.append(box);
      }
      document.documentElement.append(host);
    }
    return {
      show({ title, lines = [], buttons = [] }) {
        mount();
        box.replaceChildren(
          element('h2', title),
          ...lines.map((line) => element('p', line)),
          ...buttons.map(([label, action]) => {
            const button = element('button', label);
            button.type = 'button';
            // The page can dispatch clicks too; only real ones count.
            button.addEventListener('click', (event) => { if (event.isTrusted) action(); });
            return button;
          }),
        );
      },
      hide() { host?.remove(); },
    };
  })();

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
