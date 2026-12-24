'use strict';

// The only thing Keyferry adds to a page. A closed shadow root keeps the page's
// scripts and styles out.
globalThis.keyferryPanel ??= (() => {
  let host;
  let box;
  const element = (tag, text) => {
    const node = document.createElement(tag);
    node.textContent = text;
    return node;
  };
  function press(label, action, primary = false) {
    const button = element('button', label);
    button.type = 'button';
    button.classList.toggle('primary', primary);
    // The page can dispatch clicks too; only real ones count.
    button.addEventListener('click', (event) => { if (event.isTrusted) action(); });
    return button;
  }
  function list(fields) {
    const all = document.createElement('ul');
    all.append(...fields.map(({ label, value, state }) => {
      const row = document.createElement('li');
      row.className = state;
      row.append(element('span', { done: '✓', human: '✎' }[state] ?? '…'), element('span', state === 'human' ? `${label}: changed by you` : `${label}: ${value}`));
      return row;
    }));
    return all;
  }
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
        div { display: flex; align-items: center; gap: 8px; margin-top: 12px; }
        div button { margin: 0; }
        code { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font: 12px ui-monospace, monospace; }
        .primary { color: #fff; background: light-dark(#1f6feb, #1f6feb); border-color: transparent; font-weight: 600; }
        ul { margin: 10px 0 0; padding: 0; list-style: none; max-height: 132px; overflow: auto; font-size: 13px; }
        li { display: flex; gap: 8px; align-items: baseline; padding: 2px 0; }
        li span:first-child { flex: none; width: 1em; text-align: center; color: light-dark(#59636e, #9198a1); }
        li.done span:first-child { color: light-dark(#1a7f37, #3fb950); }
        li span:last-child { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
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
  // Registered before any script of the page runs, so the page never gets to see
  // the events that Keyferry causes itself.
  let taking = null;
  for (const command of ['copy', 'paste']) {
    addEventListener(command, (event) => {
      if (!taking) return;
      event.stopImmediatePropagation();
      event.preventDefault();
      taking(event.clipboardData);
    }, true);
  }
  function clipboard(command, use) {
    const field = document.createElement('textarea');
    field.style.cssText = 'position:absolute;opacity:0;width:1px;height:1px';
    field.value = '-';
    box.append(field);
    field.select();
    taking = use;
    document.execCommand(command);
    taking = null;
    field.remove();
  }
  return {
    // `fields` shows how far the form is: done, open, or changed by the human.
    show({ title, lines = [], fields = [], keys = [], buttons = [] }) {
      mount();
      box.replaceChildren(
        element('h2', title),
        ...lines.map((line) => element('p', line)),
        ...(fields.length ? [list(fields)] : []),
        ...keys.map(([text, action]) => {
          const row = element('div', '');
          row.append(element('code', text), press('Save', action));
          return row;
        }),
        ...buttons.map(([label, action, primary]) => press(label, action, primary)),
      );
    },
    hide() { host?.remove(); host = undefined; },
    // It may lie on top of the very button the human needs.
    move() {
      const left = host.style.left === '16px';
      host.style.cssText = left ? '' : 'left: 16px; right: auto';
    },
    contains: (node) => node === host,
    // What the human copied last. Runs only inside a real click.
    pasted() {
      let text = '';
      clipboard('paste', (data) => { text = data.getData('text/plain'); });
      return text;
    },
    emptyClipboard() {
      clipboard('copy', (data) => data.setData('text/plain', ''));
    },
  };
})();
