'use strict';

// Keyferry opens this page. It turns into the page that the request is about.
(async () => {
  const say = (title, line) => {
    document.querySelector('h1').textContent = title;
    document.querySelector('p').textContent = line;
  };
  const reply = await chrome.runtime.sendMessage({ type: 'claim' }).catch(() => null);
  if (reply?.wait) return;
  if (reply?.idle) say('Keyferry is connected', 'Your agents can now request keys in this Chrome, with your sign-ins. You can close this tab.');
  else say('Keyferry cannot be reached', reply?.message ?? 'Open the Keyferry app and check its settings.');
})();
