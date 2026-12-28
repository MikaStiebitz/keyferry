'use strict';

// Keyferry opens this page. It turns into the page that the request is about.
(async () => {
  const say = (title, line) => {
    document.querySelector('h1').textContent = title;
    document.querySelector('p').textContent = line;
  };
  // This page always comes from the folder, the rest of the extension possibly from an older
  // copy that Chrome has kept. That one cannot take the request. So the
  // extension loads itself again, but not in a circle, if that should not help.
  const { version } = await (await fetch('manifest.json', { cache: 'no-store' })).json();
  const running = await chrome.runtime.sendMessage({ type: 'version' }).catch(() => null);
  if (running?.version !== version) {
    const { refreshed } = await chrome.storage.local.get('refreshed');
    if (refreshed?.version !== version || Date.now() - refreshed.at > 120_000) {
      // Chrome closes this tab. The new version goes on in the other one, which also keeps
      // the window open.
      const { id: spare } = await chrome.tabs.create({ url: 'about:blank' });
      await chrome.storage.local.set({ refreshed: { version, at: Date.now(), spare } });
      chrome.runtime.reload();
      return;
    }
  }
  const reply = await chrome.runtime.sendMessage({ type: 'claim' }).catch(() => null);
  if (reply?.wait) return;
  if (reply?.idle) say('Keyferry is connected', 'Your agents can now request keys in this Chrome, with your sign-ins. You can close this tab.');
  else say('Keyferry cannot be reached', reply?.message ?? 'Open the Keyferry app and check its settings.');
})();
