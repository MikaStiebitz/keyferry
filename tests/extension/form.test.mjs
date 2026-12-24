import assert from 'node:assert/strict';
import test, { after, before } from 'node:test';
import { openChrome } from './chrome.mjs';

let chrome;
before(async () => { chrome = await openChrome(); });
after(() => chrome.close());

// Works on a form like the page script does: again and again until nothing moves.
const WORK = `
  globalThis.pass = (more = {}) => form.run(document, more);
  globalThis.work = async (ms = 9000) => {
    const end = Date.now() + ms;
    for (;;) {
      KeyferryDom.refresh(document);
      pass();
      if (form.ready || form.stuck || Date.now() > end) return;
      await new Promise((resolve) => setTimeout(resolve, 60));
    }
  };`;
async function open(html, fill) {
  const page = await chrome.page(html);
  await page.run(`${WORK} globalThis.form = new KeyferryForm(${JSON.stringify(fill)});`);
  return page;
}
const result = `return { ready: form.ready, complete: form.complete, rest: form.rest.map(([name]) => name), human: form.human };`;

test('sets inputs, selects, switches and dates', async () => {
  const page = await open(`<label for=n>Key name *</label><input id=n>
    <label>Access <select id=a><option value="">Choose</option><option value=dev>Developer</option></select></label>
    <label><input type=checkbox id=c> Read only</label>
    <button role=switch aria-checked=false aria-label="Bypass" id=s onclick="this.setAttribute('aria-checked', this.getAttribute('aria-checked') !== 'true')">x</button>
    <label>Expires <input type=date id=d></label>`,
  { 'Key name': 'shop', Access: 'developer', 'Read only': 'yes', Bypass: 'yes', Expires: '90 days' });
  await page.run('await work();');
  assert.equal((await page.run(result)).complete, true);
  const [name, access, only, bypass, date] = await page.run(`const at = (id) => document.getElementById(id);
    return [at('n').value, at('a').value, at('c').checked, at('s').getAttribute('aria-checked'), at('d').value];`);
  assert.deepEqual([name, access, only, bypass], ['shop', 'dev', true, 'true']);
  assert.match(date, /^\d{4}-\d{2}-\d{2}$/);
});

test('a form that is drawn again is filled in again', async () => {
  const page = await open('<div id=root></div>', { Name: 'shop' });
  await page.run(`globalThis.draw = () => { document.getElementById('root').innerHTML = '<label>Name <input></label>'; }; draw(); await work();`);
  assert.equal((await page.run(result)).complete, true);
  await page.run('draw(); await work();');
  assert.equal(await page.run(`return document.querySelector('input').value;`), 'shop');
});

test('a value that the website writes its own way counts', async () => {
  const page = await open(`<label>Name <input oninput="this.value = this.value.toLowerCase().replaceAll(' ', '-')"></label>`, { Name: 'My Shop' });
  await page.run('await work();');
  assert.equal((await page.run(result)).complete, true);
});

// Menus as Radix and others build them: no entries while closed, and closed again
// by a click anywhere else.
const MENU = `<label id=l>Expiration</label>
  <button id=m role=combobox aria-haspopup=listbox aria-expanded=false aria-labelledby=l>30 days</button><p id=else>else</p>
  <script>
    const m = document.getElementById('m');
    let list;
    globalThis.opened = 0; globalThis.ignore = 0;
    const close = () => { list?.remove(); list = undefined; m.setAttribute('aria-expanded', 'false'); };
    m.addEventListener('pointerdown', () => {
      if (list) return close();
      if (ignore-- > 0) return;
      opened += 1;
      m.setAttribute('aria-expanded', 'true');
      list = document.createElement('div'); list.setAttribute('role', 'listbox');
      for (const text of ['30 days', '60 days', '90 days']) {
        const entry = document.createElement('div'); entry.setAttribute('role', 'option'); entry.textContent = text;
        entry.addEventListener('pointerup', () => { m.textContent = text; close(); });
        list.append(entry);
      }
      document.body.append(list);
    });
    document.addEventListener('pointerdown', (event) => { if (list && !m.contains(event.target) && !list.contains(event.target)) close(); }, true);
  </script>`;

test('opens a menu and chooses, also when it closes in between', async () => {
  const page = await open(MENU, { Expiration: '90 days' });
  await page.run('pass(); await new Promise((r) => setTimeout(r, 50));');
  await page.click('#else');
  assert.equal(await page.run(`return document.querySelector('[role=listbox]') === null;`), true);
  await page.run('await work();');
  assert.equal(await page.run(`return document.getElementById('m').textContent;`), '90 days');
  assert.equal((await page.run(result)).complete, true);
});

test('a page that does not react at once gets more time', async () => {
  const page = await open(MENU, { Expiration: '90 days' });
  await page.run('globalThis.ignore = 1; await work();');
  assert.equal((await page.run(result)).complete, true);
});

test('what the human chooses stays', async () => {
  const page = await open(`<label>Access <select id=a><option>Read</option><option>Write</option></select></label><label>Name <input id=n></label>`, { Access: 'Write', Name: 'shop' });
  await page.run('await work();');
  await page.run(`const a = document.getElementById('a'); a.value = 'Read'; KeyferryDom.refresh(document); form.touch(a); pass(); await new Promise((r) => setTimeout(r, 500)); pass();`);
  assert.deepEqual(await page.run(result), { ready: true, complete: false, rest: [], human: ['Access'] });
  assert.equal(await page.run(`return document.getElementById('a').value;`), 'Read');
});

test('only the field that the human used becomes theirs', async () => {
  const page = await open(`<form><label id=la>Access <select id=a><option>Read</option><option>Write</option></select></label>
    <label>Name <input id=n></label><p id=text>Some text</p><div id=box><div><input id=other placeholder=Else></div></div></form>`, { Access: 'Write', Name: 'shop' });
  await page.run('await work();');
  // The page sets a field back while the human clicks somewhere else.
  await page.run(`for (const id of ['text', 'n', 'box']) form.touch(document.getElementById(id));
    form.touch(document.querySelector('form'));
    document.getElementById('a').value = 'Read'; await work();`);
  assert.deepEqual(await page.run(result), { ready: true, complete: true, rest: [], human: [] });
  await page.run(`form.touch(document.getElementById('la')); document.getElementById('a').value = 'Read'; await work();`);
  assert.deepEqual((await page.run(result)).human, ['Access']);
});

test('a button that says "Read" is not set to "Read and write"', async () => {
  const menu = (text) => `<label id=l>Permissions</label><button role=combobox aria-haspopup=listbox aria-expanded=false aria-labelledby=l aria-controls=o>${text}</button>
    <div id=o role=listbox hidden><div role=option>Read</div><div role=option>Read and write</div><div role=option>Everything on this list</div></div>`;
  for (const [shown, wanted, done] of [['Read', 'Read and write', false], ['Read and write', 'Read and write', true], ['Everything', 'Everything on this list', true]]) {
    const page = await open(menu(shown), { Permissions: wanted });
    await page.run('KeyferryDom.refresh(document); pass({ hold: true });');
    assert.equal((await page.run(result)).ready, done, `${shown} / ${wanted}`);
  }
});

test('a menu that the human has open is theirs', async () => {
  const page = await open(MENU, { Expiration: '90 days' });
  await page.run('pass({ hold: true });');
  assert.equal(await page.run('return opened;'), 0);
});

test('looks into web components and frames of the same website', async () => {
  const page = await open(`<my-field id=f></my-field><iframe srcdoc="<label>Region <input id=r></label>"></iframe>`, { 'Key name': 'shop', Region: 'eu' });
  await page.run(`document.getElementById('f').attachShadow({ mode: 'open' }).innerHTML = '<label>Key name <input></label>';
    await new Promise((r) => setTimeout(r, 200)); await work();`);
  assert.equal((await page.run(result)).complete, true);
  assert.equal(await page.run(`return document.getElementById('f').shadowRoot.querySelector('input').value + document.querySelector('iframe').contentDocument.getElementById('r').value;`), 'shopeu');
});

test('the second step of a form needs no field of the first one', async () => {
  const page = await open('<div id=root><label>Name <input></label></div>', { Name: 'shop', Scope: 'read' });
  await page.run('KeyferryDom.refresh(document); pass(); await new Promise((r) => setTimeout(r, 500)); pass();');
  assert.equal(await page.run('return form.missingHere;'), false);
  await page.run(`form.goOn(); document.getElementById('root').innerHTML = '<label>Scope <input></label>'; await work();`);
  assert.equal((await page.run(result)).complete, true);
});

// Like the page that Stripe shows before the form of a new key.
const CARDS = `<h1>How will you use this key?</h1><h2>Choose how you will use this key</h2><div id=cards></div>
  <script>
    for (const [name, more] of [['Building your own integration', 'You write the code that talks to us'], ['Providing this key to another website', 'A tool asks for it'], ['Providing this key to an AI agent', 'Let it act for you']]) {
      const KIND;
    }
  </script>`;
for (const [kind, make] of Object.entries({
  'radio buttons': `card = document.createElement('label'); card.innerHTML = '<input type=radio name=use value=' + name.length + '><span>' + name + '</span><p>' + more + '</p>'; card.firstChild.onchange = () => { globalThis.use = name; };`,
  buttons: `card = document.createElement('button'); card.innerHTML = '<div>' + name + '</div><p>' + more + '</p>'; card.setAttribute('aria-pressed', 'false'); card.onclick = () => { document.querySelectorAll('button').forEach((b) => b.setAttribute('aria-pressed', b === card)); globalThis.use = name; };`,
  'role radio': `card = document.createElement('div'); card.setAttribute('role', 'radio'); card.setAttribute('aria-checked', 'false'); card.innerHTML = '<div>' + name + '</div><p>' + more + '</p>'; card.onclick = () => { document.querySelectorAll('[role=radio]').forEach((b) => b.setAttribute('aria-checked', b === card)); globalThis.use = name; };`,
})) {
  test(`cards to choose from: ${kind}`, async () => {
    const html = CARDS.replace('const KIND;', `let ${make} document.getElementById('cards').append(card);`);
    const page = await open(html, { Name: 'shop' });
    await page.run('await work(3000);');
    const { not_set: missing, other_fields: others } = await page.run('KeyferryDom.refresh(document); return form.describe(document);');
    assert.equal(missing[0].name, 'Name');
    const [choice] = others;
    assert.equal(choice.name, 'choose how you will use this key');
    assert.ok(choice.options[0].startsWith('building your own integration'), choice.options[0]);
    assert.equal(choice.open, true);
    await page.run(`form.update({ 'Choose how you will use this key': 'Building your own integration' }); await work();`);
    assert.equal((await page.run(result)).complete, true);
    assert.equal(await page.run('return use;'), 'Building your own integration');
  });
}

test('a wrong right is never chosen', async () => {
  const page = await open(`<fieldset><legend>Access</legend><label><input type=radio name=x>Read and write</label><label><input type=radio name=x>No access</label></fieldset>`, { Access: 'Read' });
  await page.run('await work(2500);');
  assert.equal((await page.run(result)).complete, false);
  assert.equal(await page.run(`return document.querySelectorAll(':checked').length;`), 0);
  assert.deepEqual(await page.run('return form.describe(document).not_set;'), [{ name: 'Access', options: ['read and write', 'no access'], problem: 'no_such_option' }]);
});
