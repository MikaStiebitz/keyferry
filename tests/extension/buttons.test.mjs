// Which buttons Keyferry presses on the way to a key, in a real Chrome.
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { openChrome } from './chrome.mjs';

let chrome;
before(async () => { chrome = await openChrome(); });
after(() => chrome.close());

const open = async (html) => {
  const page = await chrome.page(html, ['dom.js', 'form.js', 'buttons.js']);
  await page.run('KeyferryDom.refresh(document);');
  return page;
};
const name = (page, call) => page.run(`const found = KeyferryButtons.${call}; return found && KeyferryButtons.label(found);`);

test('the button in the window on top, not the one behind it', async () => {
  const page = await open(`<h1>API keys</h1><button>Create secret key</button>
    <div role=dialog aria-modal=true><h2>Create a secret key</h2><input><button>Cancel</button><button>Create</button></div>`);
  assert.equal(await name(page, 'creator()'), 'Create');
  const first = await open(`<h1>API keys</h1><button>Create secret key</button>
    <div role=dialog aria-modal=true><h2>Choose how you will use this key</h2><button>Continue</button></div>`);
  assert.equal(await name(first, 'creator()'), undefined);
  assert.equal(await name(first, 'onward()'), 'Continue');
});

test('a cookie banner is no window on top', async () => {
  const page = await open('<h1>API keys</h1><button>Create token</button><div role=dialog>We use cookies <button>Accept</button></div>');
  assert.equal(await name(page, 'creator()'), 'Create token');
});

test('of several buttons only the one that is named', async () => {
  const page = await open('<h1>API keys</h1><button>Create live key</button><button>Create test key</button>');
  assert.equal(await name(page, 'creator()'), undefined);
  assert.equal(await name(page, `creator(undefined, ['Create test key'])`), 'Create test key');
});

test('never anything that costs, deletes or publishes', async () => {
  const bad = ['Delete key', 'Revoke token', 'Pay now', 'Upgrade to create keys', 'Reveal secret key', 'Roll key', 'Create key and publish'];
  const page = await open(`<h1>API keys</h1>${bad.map((label) => `<button>${label}</button>`).join('')}
    <form><input autocomplete="cc-number"><button>Create key</button></form><a href="https://other.example.org/api-keys">API keys</a>`);
  assert.equal(await name(page, 'creator()'), undefined);
  assert.deepEqual(await page.run(`return KeyferryButtons.steps('dash.example.com').map(KeyferryButtons.label);`), []);
});

test('never anything that changes the account, whatever the page is about', async () => {
  const bad = ['Leave team', 'Activate account', 'Enable live mode', 'Start free trial', 'Make public', 'Join workspace', 'Konto aktivieren', 'Something else'];
  const page = await open(`<h1>API keys</h1>${bad.map((label) => `<button>${label}</button>`).join('')}<a href="https://%zz/">API keys</a><a href="/%E0%A4%A">API keys</a>`);
  assert.deepEqual(await page.run('return KeyferryButtons.steps(location.hostname).map(KeyferryButtons.label);'), []);
  const cards = await open('<h1>API keys</h1><button><b>Your own integration</b><p>For a server.</p></button><button role=tab>Server side</button>');
  assert.deepEqual(await cards.run('return KeyferryButtons.steps(location.hostname).map(KeyferryButtons.label);'), ['Your own integration For a server.', 'Server side']);
});

test('"Create" alone means the key, "Create project" only if it is named', async () => {
  const page = await open('<h1>API keys</h1><button>Create project</button>');
  assert.equal(await name(page, 'creator()'), undefined);
  assert.equal(await name(page, `creator(undefined, ['Create project', 'Next'])`), 'Create project');
  assert.equal(await name(page, `creator(undefined, ['Next', 'Create project'])`), undefined);
  assert.equal(await name(await open('<h1>API keys</h1><button>Create project</button><button>Create</button>'), 'creator()'), 'Create');
});

test('buttons that do not react yet are told apart', async () => {
  const page = await open('<h1>API keys</h1><button disabled>Create key</button>');
  assert.equal(await name(page, 'creator()'), undefined);
  assert.deepEqual(await page.run('return KeyferryButtons.waiting().map(KeyferryButtons.label);'), ['Create key']);
});

test('copy buttons, also those that are only a picture', async () => {
  const page = await open(`<button>Copy</button><button aria-label="Copy key"></button><button><svg class="icon-copy"></svg></button>
    <button>Copyright</button><button>Copy template to project</button>`);
  assert.equal(await page.run('return KeyferryButtons.copies().length;'), 3);
});

test('a file only if it is clear that it is the key', async () => {
  const file = async (html) => {
    const page = await open(html);
    return page.run('const found = KeyferryButtons.file(location.hostname); return found && [KeyferryButtons.label(found.button), found.sure];');
  };
  // Like Apple: a link without an address.
  assert.deepEqual(await file('<h2>Download Your Key</h2><a tabindex=0>Download</a><button>Done</button><a href="/keys">All Keys</a>'), ['Download', true]);
  assert.deepEqual(await file('<h1>Certificates</h1><button>Download</button>'), ['Download', false]);
  assert.deepEqual(await file('<h1>Team</h1><button>Download private key</button><button>Download public key</button>'), ['Download private key', true]);
  assert.equal(await file('<h1>API keys</h1><button>Download</button><button>Download</button>'), undefined);
  assert.equal(await file('<h1>API keys</h1><button>Download app</button><a href="https://other.example.org/x">Download</a>'), undefined);
  const page = await open('<h2>Download Your Key</h2><a tabindex=0>Download</a><button>Done</button>');
  assert.deepEqual(await page.run('return KeyferryButtons.steps(location.hostname).map(KeyferryButtons.label);'), ['Download']);
});

test('"Register" makes a key, but not a passkey', async () => {
  assert.equal(await name(await open('<h2>Register a New Key</h2><button>Back</button><button>Register</button>'), 'creator()'), 'Register');
  assert.equal(await name(await open('<h1>API keys</h1><button>Register security key</button><button>Add passkey</button>'), 'creator()'), undefined);
  assert.equal(await name(await open('<h1>Join us</h1><button>Register</button>'), 'creator()'), undefined);
});
