// Finding the new key on a page, in a real Chrome.
import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';
import { openChrome } from './chrome.mjs';

let chrome;
before(async () => { chrome = await openChrome(); });
after(() => chrome.close());

// Split, so that no scanner takes them for real ones.
const KEY = `sk_${'test'}_aB3dE5gH7jK9mN2pQ4`;
const PLAIN = 'aB3dE5gH7jK9mN2pQ4rS6tU8vW0xY1zA';
const PATTERN = `\\\\b(?:[sr]k_${'test'}_[A-Za-z0-9]{10,})`;
const open = async (html) => {
  const page = await chrome.page(html, ['dom.js', 'form.js', 'buttons.js', 'keys.js']);
  await page.run(`KeyferryDom.refresh(document); globalThis.keys = new KeyferryKeys('${PATTERN}');`);
  return page;
};
const shaped = (page) => page.run('return keys.shaped(document);');

test('a key does not melt into what stands next to it', async () => {
  for (const html of [
    `<div><span>${KEY}</span><button>Copy</button></div>`,
    `<code>${KEY}</code><button>Copy</button>`,
    `<p>Your key:${KEY} keep it</p>`,
    `<input readonly value="${KEY}">`,
    `<code><span>${KEY.slice(0, 20)}</span><span>${KEY.slice(20)}</span></code><button>Copy</button>`,
  ]) assert.deepEqual(await shaped(await open(html)), [KEY], html);
});

test('nothing hidden and no code counts', async () => {
  const page = await open(`<script>"${KEY}"</script><p hidden>${KEY}</p><style>/*${KEY}*/</style>`);
  assert.deepEqual(await shaped(page), []);
});

test('values without a shape are found where websites show keys', async () => {
  const page = await open(`<div><h3>Access Key ID</h3><code>${PLAIN}</code></div>
    <label>Client secret <input readonly value="x${PLAIN}"></label><input value="typed${PLAIN}">
    <code>npm install something</code><code>11111111-2222-3333-4444-555555555555</code><p>${PLAIN}y</p>`);
  assert.deepEqual(await page.run('return keys.values(document);'), [
    { value: PLAIN, label: 'access key id' }, { value: `x${PLAIN}`, label: 'client secret' },
  ]);
  const pick = (take) => page.run(`return KeyferryKeys.choose(keys.values(document), ${JSON.stringify(take)})?.label;`);
  assert.equal(await pick(), 'client secret');
  assert.equal(await pick('Access Key ID'), 'access key id');
});

test('a lone value that is called something else is not the key', async () => {
  const choose = (html, take) => open(html).then((page) => page.run(`return KeyferryKeys.choose(keys.values(document).map((entry) => ({ ...entry, sure: keys.known(entry.value) })), ${JSON.stringify(take)})?.value;`));
  const at = (label, value = PLAIN) => `<div><h3>${label}</h3><code>${value}</code></div>`;
  assert.equal(await choose(at('Access Key ID')), undefined);
  assert.equal(await choose(at('Webhook token'), 'Secret'), undefined);
  assert.equal(await choose(at('Your secret'), 'Secret'), PLAIN);
  assert.equal(await choose(at('')), PLAIN);
  assert.equal(await choose(at('Account', KEY)), KEY);
});

test('a label never contains a value', async () => {
  const page = await open(`<section><h3>Client secret</h3><div><span>${PLAIN}</span><code>x${PLAIN}</code></div></section>`);
  assert.deepEqual((await page.run('return keys.values(document);')).map(({ label }) => label), ['client secret']);
  assert.deepEqual(await page.run(`return ['access key id', 'client secret', 'personal access token'].map(KeyferryKeys.like);`), [false, false, false]);
  assert.equal(await page.run(`return KeyferryKeys.like('4f2a-9b1c-77de-0a3f');`), true);
});

test('a key that is shown as dots is found', async () => {
  const page = await open(`<label>Secret <input type=password readonly value="${PLAIN}"></label><input type=password value="x${PLAIN}">`);
  assert.deepEqual((await page.run('return keys.values(document);')).map(({ value }) => value), [PLAIN]);
});

test('two secrets without a hint are not clear', async () => {
  const page = await open(`<div><h3>Secret one</h3><code>${PLAIN}</code></div><div><h3>Secret two</h3><code>x${PLAIN}</code></div>`);
  assert.equal(await page.run('return KeyferryKeys.choose(keys.values(document)) === undefined;'), true);
});

test('copied text must look like a key', async () => {
  const page = await open('');
  const likely = (text) => page.run(`return keys.likely(${JSON.stringify(text)});`);
  for (const text of [KEY, PLAIN]) assert.equal(await likely(text), true, text);
  for (const text of ['curl https://api.example.com/verify', 'https://example.com/a1b2c3d4e5f6', 'short1', 'onlyletterswithoutdigits', 'me1234567890@example.com'])
    assert.equal(await likely(text), false, text);
});
