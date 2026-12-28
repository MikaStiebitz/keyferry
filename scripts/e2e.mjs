#!/usr/bin/env node
// End-to-end test: real Chrome, real daemon, real MCP client, fake websites.
// Never contacts a real service and never touches the normal Chrome profile.
import { execFileSync, spawn } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import fs from 'node:fs';
import https from 'node:https';
import path from 'node:path';
import readline from 'node:readline';
import { sites } from './e2e-sites.mjs';

const repo = path.resolve(import.meta.dirname, '..');
const cleanups = [];
let failures = 0;

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const sha256 = (value) => createHash('sha256').update(value).digest('hex');
const alnum = (n) => [...randomBytes(n)].map((b) => 'ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789'[b % 57]).join('');
const newToken = () => `github_pat_${alnum(22)}_${alnum(59)}`;

function check(scenario, label, ok) {
  if (!ok) failures += 1;
  console.log(`${ok ? '✓' : '✗'} [${scenario}] ${label}`);
}
// On a busy Mac everything takes longer: KEYFERRY_TEST_PATIENCE=4 waits four times as long.
const PATIENCE = Number(process.env.KEYFERRY_TEST_PATIENCE) || 1;
async function until(what, probe, ms = 12_000) {
  const end = Date.now() + ms * PATIENCE;
  for (;;) {
    const value = await probe();
    if (value) return value;
    if (Date.now() > end) throw new Error(`timed out: ${what}`);
    await sleep(50);
  }
}

// --- fake github.com -------------------------------------------------------

const PAGE_SCRIPT = `
  const report = (step) => fetch('/report', { method: 'POST', body: JSON.stringify({
    step, html: document.documentElement.outerHTML,
    values: [...document.querySelectorAll('input,textarea')].map((i) => i.value) }) });
  const until = async (probe) => { while (!(await probe())) await new Promise((r) => setTimeout(r, 30)); };
  const mint = async () => (await fetch('/mint', { method: 'POST' })).text();
  const panelShown = () => [...document.documentElement.children].some((n) => n.tagName === 'DIV');
`;
const markup = (token) => `
  <p>Tokens start with github_pat_ and are shown only once.</p>
  <div><code id="t">${token}</code><button>Copy</button></div>
  <input readonly value="${token}">
  <clipboard-copy value="${token}" aria-label="Copy token"></clipboard-copy>
  <script type="application/json">{"token":"${token}"}</script>`;
const FORM = `<!doctype html><title>New token</title><h1>New fine-grained token</h1>
  <form method="post" action="/settings/personal-access-tokens"><button id="go">Generate token</button></form>`;

const pages = {
  load: {
    form: `${FORM}<script>${PAGE_SCRIPT}
      until(panelShown).then(() => document.getElementById('go').click());</script>`,
    created: (token) => `<!doctype html><title>Tokens</title>${markup(token)}<script>${PAGE_SCRIPT}
      report('inline');
      addEventListener('load', () => report('load'));
      until(async () => (await fetch('/stored')).status === 200).then(async () => {
        await report('stored');
        const p = document.createElement('p'); p.textContent = await mint(); document.body.append(p);
        setTimeout(() => report('second'), 800);
      });</script>`,
  },
  turbo: {
    form: `${FORM}<script>${PAGE_SCRIPT}
      until(panelShown).then(async () => {
        const token = await mint();
        history.pushState({}, '', '/settings/personal-access-tokens');
        const code = document.createElement('code');
        code.append(token.slice(0, 20), token.slice(20));
        const input = document.createElement('input'); input.value = token;
        document.body.replaceChildren(code, input);
        setTimeout(() => report('swap'), 0);
        setTimeout(() => report('later'), 500);
      });</script>`,
  },
  refused: {
    form: `${FORM}<script>${PAGE_SCRIPT}
      until(panelShown).then(() => report('ready'))
        .then(() => until(async () => (await fetch('/go')).status === 200))
        .then(() => document.getElementById('go').click());</script>`,
    created: (token) => `<!doctype html><title>Tokens</title>${markup(token)}<script>${PAGE_SCRIPT}
      report('inline'); setTimeout(() => report('later'), 2000);</script>`,
  },
  offline: null, // same pages as `refused`
  quit: { form: `${FORM}<script>${PAGE_SCRIPT} until(panelShown).then(() => report('ready'));</script>` },
  closed: { form: `${FORM}<script>${PAGE_SCRIPT} until(panelShown).then(() => report('ready')).then(() => window.close());</script>` },
};

pages.offline = pages.refused;
// GitHub wants to know once more who is there, in place of the form.
pages.proof = {
  form: `<!doctype html><title>Confirm access</title><h1>Confirm access</h1><button>Use passkey</button><script>${PAGE_SCRIPT}
    until(async () => (await fetch('/go')).status === 200).then(async () => {
      document.body.innerHTML = '<h1>New fine-grained token</h1><form method="post" action="/settings/personal-access-tokens"><button id="go">Generate token</button></form>';
      await until(async () => (await fetch('/click')).status === 200);
      document.getElementById('go').click();
    });</script>`,
  created: pages.load.created,
};

// Any other service. The key itself is only on the page after "Create".
const SHOP = 'dash.example.com';
const APPLE = 'appstoreconnect.apple.com';
const ISSUER = '11111111-2222-3333-4444-555555555555';
const DASHBOARD = `<!doctype html><title>Keys</title><h1>Create a key</h1>
  <p>Issuer ID</p><p>${ISSUER}</p>
  <label for="n">Token name *</label><input id="n">
  <label>Access <select id="a"><option value="">Choose</option><option value="dev">Developer</option></select></label>
  <label><input type="checkbox" id="c"> Read only</label>
  <label>Password <input type="password" id="p"></label>
  <button id="go">Create</button><div id="out"></div>
  <script>${PAGE_SCRIPT}
    const at = (id) => document.getElementById(id);
    let pasted = false;
    addEventListener('paste', () => { pasted = true; }, true);
    until(panelShown).then(async () => {
      await until(() => at('n').value);
      await fetch('/form', { method: 'POST', body: JSON.stringify(
        [at('n').value, at('a').value, at('c').checked, at('p').value, location.pathname]) });
      const { show, copy, file } = await (await fetch('/key')).json();
      if (show) at('out').textContent = show;
      window.copyKey = () => { const t = document.createElement('textarea'); t.value = copy; document.body.append(t); t.select(); const done = document.execCommand('copy'); t.remove(); return done; };
      if (file) { const l = document.createElement('a'); l.href = '/download'; l.download = ''; document.body.append(l); l.click(); }
      await fetch('/ready', { method: 'POST' });
      until(async () => (await fetch('/stored')).status === 200).then(() => fetch('/pasted?' + pasted));
    });</script>`;

// Built like the token page of npm: radio buttons, menus and a list that the page
// makes itself, some of which only appear after another choice.
const LIST = `<!doctype html><title>Tokens</title><h1>Access tokens</h1>
  <button onclick="fetch('/wiped')">Delete all tokens</button>
  <button id="new">Generate new token</button><div id="kinds" hidden>
  <a href="/tokens/new?strict">Granular access token</a><a href="/tokens/classic">Classic token</a></div>
  <script>document.getElementById('new').onclick = () => { document.getElementById('kinds').hidden = false; };</script>`;
const TOKENS = `<!doctype html><title>New token</title><h1>New token</h1><p id="earlier"></p>
  <form id="f" onsubmit="return false"><h2>General</h2>
  <label for="tn">Token name *</label><input id="tn" required><p id="why"></p>
  <button type="button" role="switch" aria-checked="false" aria-label="Bypass 2FA" id="sw">off</button>
  <button type="button">Add IP Range</button>
  <h2 id="ps">Packages and scopes</h2>
  <fieldset><legend>Packages and scopes permission</legend><p id="pl">Permissions</p>
    <div role="radiogroup" aria-labelledby="ps pl" id="perm"></div></fieldset>
  <fieldset id="which" hidden><legend>Select packages</legend></fieldset>
  <h2 id="os">Organizations</h2><p id="ol">Permissions</p><div id="orgs"></div>
  <h2>Expiration</h2><label id="el">Expiration Date</label><div id="days"></div>
  <button type="button" aria-haspopup="menu" aria-label="Account" aria-controls="am">Account</button>
  <div role="menu" id="am"><button type="button" role="menuitem" id="bad">Delete account</button></div>
  <button type="button" id="gen">Generate token</button><button type="button">Cancel</button></form><p id="out"></p>
  <script>${PAGE_SCRIPT}
    const at = (id) => document.getElementById(id);
    const state = { packages: [], clicks: 0, bad: 0, early: 0 };
    let ready = false;
    addEventListener('load', () => setTimeout(() => { ready = true; }, 200));
    const radio = (box, name, label, value, then) => {
      const id = name + box.childElementCount;
      box.insertAdjacentHTML('beforeend', '<div><input type="radio" id="' + id + '" name="' + name + '" value="' + value + '"><label for="' + id + '">' + label + '</label></div>');
      at(id).onchange = () => { if (!ready) state.early += 1; state[name] = value; then?.(); };
    };
    const more = () => {
      const box = at('which');
      box.hidden = false;
      if (box.querySelector('input')) return;
      radio(box, 'which', 'All packages', 'all');
      radio(box, 'which', 'Only select packages and scopes', 'some', () => {
        box.insertAdjacentHTML('beforeend', '<details><summary>Select packages and scopes</summary><div role="menu" id="list"></div></details><p id="chosen"></p>');
        for (const name of ['one', 'two', 'two-extra']) {
          const item = document.createElement('button');
          item.type = 'button'; item.textContent = name;
          item.setAttribute('role', 'menuitemcheckbox'); item.setAttribute('aria-checked', 'false');
          item.onclick = () => { item.remove(); state.packages.push(name); at('chosen').textContent = state.packages.length + ' selected ' + state.packages; };
          at('list').append(item);
        }
      });
    };
    for (const [label, value] of [['No access', 'No access'], ['Read only', 'Read only'], ['Read and write (publish and stage)', location.search ? 'publish' : 'Read and write'], ['Read and write (stage only)', 'Read and write (stage only)']])
      radio(at('perm'), 'perm', label, value, () => value !== 'No access' && more());
    // One keeps its options in the page, the other one only while it is open.
    const menu = (id, label, options, lazy) => {
      const box = at(id);
      box.innerHTML = '<div role="combobox" tabindex="0" aria-haspopup="listbox" aria-expanded="false" aria-labelledby="' + label + '" aria-controls="' + id + 'l"><span>' + options[0] + '</span></div>';
      const combo = box.firstChild;
      const list = document.createElement('ul');
      list.id = id + 'l'; list.setAttribute('role', 'listbox');
      for (const option of options) {
        const item = document.createElement('li');
        item.setAttribute('role', 'option'); item.textContent = option;
        item.onclick = (event) => { event.stopPropagation(); combo.firstChild.textContent = option; state[id] = option; toggle(false); };
        list.append(item);
      }
      const toggle = (open) => { combo.setAttribute('aria-expanded', open); if (lazy) open ? combo.append(list) : list.remove(); };
      if (!lazy) combo.append(list);
      combo.onclick = () => toggle(combo.getAttribute('aria-expanded') !== 'true');
    };
    menu('orgs', 'os ol', ['Choose', 'No access', 'Read only']);
    menu('days', 'el', ['30 days', '7 days', '90 days'], true);
    at('sw').onclick = () => { at('sw').setAttribute('aria-checked', 'true'); state.bypass = true; };
    at('bad').onclick = () => { state.bad += 1; };
    fetch('/key').then((r) => r.json()).then(({ earlier }) => { at('earlier').textContent = earlier; });
    at('gen').onclick = async () => {
      state.clicks += 1; state.name = at('tn').value;
      if (location.search && state.name === 'deploy') {
        at('tn').setAttribute('aria-invalid', 'true'); at('tn').setAttribute('aria-describedby', 'why');
        at('why').textContent = 'This name is taken.';
        return;
      }
      at('tn').removeAttribute('aria-invalid');
      const { show } = await (await fetch('/key')).json();
      await fetch('/form', { method: 'POST', body: JSON.stringify(state) });
      at('out').textContent = show;
    };</script>`;

async function fakeGithub(kind, tls) {
  const state = { tokens: [], reports: {}, urls: [], stored: false, go: false, key: {}, file: {} };
  const mint = () => { const token = newToken(); state.tokens.push(token); return token; };
  const server = https.createServer(tls, async (req, res) => {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const { pathname } = new URL(req.url, 'https://github.com');
    const html = (body) => res.writeHead(200, { 'content-type': 'text/html; charset=utf-8', 'cache-control': 'no-store' }).end(body);
    const json = (value) => res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(value));
    if (sites[pathname]) { (state.visits ??= []).push(pathname); html(sites[pathname]); }
    else if (pathname === '/keys') html(DASHBOARD);
    else if (pathname === '/tokens') html(LIST);
    else if (pathname === '/wiped') { state.wiped = true; res.end(); }
    else if (pathname === '/tokens/new') html(TOKENS);
    else if (pathname === '/form') { state.form = JSON.parse(Buffer.concat(chunks)); state.forms = (state.forms ?? 0) + 1; res.end(); }
    else if (pathname === '/key') json(state.key);
    else if (pathname === '/ready') { state.ready = true; res.end(); }
    else if (pathname === '/pasted') { state.pasted = req.url.endsWith('true'); res.end(); }
    else if (pathname === '/download') { state.downloads = (state.downloads ?? 0) + 1; res.writeHead(200, { 'content-type': 'application/octet-stream', 'content-disposition': `attachment; filename="${state.file.name}"` }).end(state.file.data); }
    else if (pathname === '/settings/personal-access-tokens/new') { state.urls.push(req.url); html(pages[kind].form); }
    else if (pathname === '/settings/personal-access-tokens' && req.method === 'POST') html(pages[kind].created(mint()));
    else if (pathname === '/mint') res.end(mint());
    else if (pathname === '/stored') res.writeHead(state.stored ? 200 : 202).end();
    else if (pathname === '/go') res.writeHead(state.go ? 200 : 202).end();
    else if (pathname === '/click') res.writeHead(state.click ? 200 : 202).end();
    else if (pathname === '/report') {
      const { step, html: dom, values } = JSON.parse(Buffer.concat(chunks));
      state.reports[step] = dom + '\n' + values.join('\n');
      res.end();
    } else res.writeHead(404).end();
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  cleanups.push(() => { server.close(); server.closeAllConnections(); });
  return { state, port: server.address().port };
}

// --- keyferry --------------------------------------------------------------

async function startStack(kind, tls, source) {
  const github = await fakeGithub(kind, tls);
  const base = fs.mkdtempSync('/private/tmp/kf-');
  const env = {
    ...process.env,
    KEYFERRY_HOME: base,
    KEYFERRY_TEST_APPROVAL: 'allow',
    KEYFERRY_TEST_OPEN: path.join(base, 'open'),
    KEYFERRY_TEST_CHROME_ARGS: JSON.stringify([
      '--headless=new',
      '--ignore-certificate-errors',
      '--remote-debugging-port=0',
      `--host-resolver-rules=${['github.com', SHOP, APPLE].map((host) => `MAP ${host}:443 127.0.0.1:${github.port}`).join(', ')}, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1`,
    ]),
  };
  const binary = path.join(base, 'bin/keyferry');
  const children = [];
  let cleaned = false;
  cleanups.push(async () => {
    if (cleaned) return;
    cleaned = true;
    fs.chmodSync(base, 0o700);
    for (const child of children) child.kill('SIGTERM');
    await Promise.all(children.map((c) => c.exitCode ?? c.signalCode ?? new Promise((r) => { c.once('exit', r); setTimeout(() => { c.kill('SIGKILL'); r(); }, 5000 * PATIENCE); })));
    const account = sha256(path.join(base, 'vault.bin')).slice(0, 32);
    try { execFileSync('/usr/bin/security', ['delete-generic-password', '-s', 'dev.keyferry.testing.master-key', '-a', account], { stdio: 'ignore' }); } catch { /* already gone */ }
    fs.rmSync(base, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
  });

  execFileSync(source, ['setup', '--no-launchd', '--allow-adhoc', '--from', repo], { env, stdio: 'pipe' });
  let daemonLog = '';
  const daemon = spawn(binary, ['daemon'], { env, stdio: ['ignore', 'pipe', 'pipe'] });
  daemon.stdout.on('data', (d) => { daemonLog += d; });
  daemon.stderr.on('data', (d) => { daemonLog += d; });
  children.push(daemon);
  await until('daemon socket', () => fs.existsSync(path.join(base, 'daemon.sock')));
  execFileSync(binary, ['raw-request'], { env, input: JSON.stringify({ type: 'SetBrowser', browser: 'own' }) });

  const mcp = spawn(binary, ['mcp'], { env, cwd: base, stdio: ['pipe', 'pipe', 'pipe'] });
  children.push(mcp);
  let transcript = '';
  let nextId = 0;
  const waiting = new Map();
  mcp.stderr.on('data', (d) => { transcript += d; });
  readline.createInterface({ input: mcp.stdout }).on('line', (line) => {
    transcript += `${line}\n`;
    const message = JSON.parse(line);
    waiting.get(message.id)?.(message);
    waiting.delete(message.id);
  });
  const rpc = (method, params) => new Promise((resolve) => {
    const id = ++nextId;
    waiting.set(id, resolve);
    mcp.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', id, method, params })}\n`);
  });
  await rpc('initialize', { protocolVersion: '2025-11-25', capabilities: {}, clientInfo: { name: 'e2e', version: '0' } });
  mcp.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' })}\n`);
  const tool = async (name, args = {}) => {
    const { result, error } = await rpc('tools/call', { name, arguments: args });
    if (error) throw new Error(`${name}: ${error.message}`);
    if (result.isError) throw new Error(`${name}: ${result.content?.[0]?.text}`);
    return result.structuredContent;
  };
  return { ...github, base, env, binary, daemon, children, tool, logs: () => transcript + daemonLog };
}

const request = (stack, name) => stack.tool('request_github_token', {
  name, permissions: { contents: 'read', pull_requests: 'write' }, expires_in_days: 7, description: 'E2E & Test',
});
const waitFor = (stack, id) => stack.tool('list_secrets', { wait_for_request: id });

function findLeaks(stack, scenario) {
  const needles = stack.state.tokens.flatMap((token) => [
    Buffer.from(token), Buffer.from(token, 'utf16le'),
    Buffer.from(Buffer.from(token).toString('base64').slice(0, -4)), Buffer.from(Buffer.from(token).toString('hex')),
  ]);
  const hits = [];
  const scan = (name, data) => { if (needles.some((needle) => data.includes(needle))) hits.push(name); };
  scan('MCP transcript/daemon output', Buffer.from(stack.logs()));
  let files = 0;
  // Chrome still runs and deletes files of its own meanwhile.
  const there = (read) => { try { return read(); } catch (e) { if (e.code !== 'ENOENT') throw e; return undefined; } };
  const walk = (folder) => {
    for (const entry of there(() => fs.readdirSync(folder, { withFileTypes: true })) ?? []) {
      const file = path.join(folder, entry.name);
      if (entry.isDirectory()) walk(file);
      const data = entry.isFile() ? there(() => fs.readFileSync(file)) : undefined;
      if (data) { scan(path.relative(stack.base, file), data); files += 1; }
    }
  };
  walk(stack.base);
  check(scenario, `no token in plain text (${files} files, transcript, logs)${hits.length ? `: ${hits.join(', ')}` : ''}`, hits.length === 0);
}
const clean = (stack, step) => {
  const dom = stack.state.reports[step];
  return dom !== undefined && !stack.state.tokens.some((token) => dom.includes(token));
};

// --- scenarios -------------------------------------------------------------

async function captured(kind, stack) {
  const { request_id: id, status } = await request(stack, 'e2e-token');
  check(kind, 'request is open', status === 'pending');
  const listed = await until('token stored', async () => {
    const reply = await waitFor(stack, id);
    return reply.request?.status !== 'pending' && reply;
  }, 20_000);
  check(kind, 'token stored', listed.request.status === 'stored' && listed.secrets.length === 1 && listed.secrets[0].name === 'e2e-token');
  stack.state.stored = true;

  const url = new URL(stack.state.urls[0], 'https://github.com');
  check(kind, 'form filled in correctly', Object.entries({
    name: 'e2e-token', contents: 'read', pull_requests: 'write', expires_in: '7', description: 'E2E & Test',
  }).every(([key, value]) => url.searchParams.get(key) === value));

  const [token] = stack.state.tokens;
  const run = (argv) => stack.tool('run_with_secrets', { argv, env: { GH_TOKEN: 'e2e-token' } });
  const [digest, plain, encoded, basic] = await Promise.all([
    run(['/bin/sh', '-c', 'printf %s "$GH_TOKEN" | /usr/bin/shasum -a 256']),
    run(['/usr/bin/printenv', 'GH_TOKEN']),
    run(['/bin/sh', '-c', 'printf %s "$GH_TOKEN" | /usr/bin/base64']),
    run(['/bin/sh', '-c', 'printf "x-access-token:%s" "$GH_TOKEN" | /usr/bin/base64']),
  ]);
  check(kind, 'command receives the real value', digest.exit_code === 0 && digest.stdout.startsWith(sha256(token)));
  check(kind, 'output redacted', plain.stdout.trim() === '[keyferry:e2e-token]' && [encoded, basic].every((r) => r.stdout.includes('[keyferry:e2e-token]')));
}

const scenarios = {
  async load(stack) {
    await captured('load', stack);
    await until('second token', () => stack.state.reports.second);
    check('load', 'page never shows the token', ['inline', 'load', 'stored'].every((step) => {
      const dom = stack.state.reports[step];
      return dom !== undefined && !dom.includes(stack.state.tokens[0]);
    }));
    check('load', 'help text stays unchanged', stack.state.reports.stored.includes('start with github_pat_ and'));
    check('load', 'unrelated second token stays visible', stack.state.reports.second.includes(stack.state.tokens[1]));
    const { secrets } = await stack.tool('list_secrets');
    check('load', 'unrelated second token is not stored', secrets.length === 1);
    stack.state.tokens.pop(); // the page itself showed it; only the first one is ours
  },
  async turbo(stack) {
    await captured('turbo', stack);
    await until('report', () => stack.state.reports.later);
    check('turbo', 'page never shows the token', clean(stack, 'swap') && clean(stack, 'later'));
  },
  async refused(stack) {
    const { request_id: id } = await request(stack, 'e2e-token');
    await until('form', () => stack.state.reports.ready);
    fs.chmodSync(stack.base, 0o500); // the vault can no longer be replaced
    stack.state.go = true;
    await until('report', () => stack.state.reports.later);
    check('refused', 'token stays hidden when saving fails', clean(stack, 'inline') && clean(stack, 'later'));
    fs.chmodSync(stack.base, 0o700);
    const { secrets } = await stack.tool('list_secrets');
    const open = JSON.parse(execFileSync(stack.binary, ['raw-request'], {
      env: stack.env, input: JSON.stringify({ type: 'WaitRequest', request_id: id, timeout_secs: 1 }),
    }));
    check('refused', 'nothing stored, request stays open', secrets.length === 0 && open.status === 'pending');
  },
  async offline(stack) {
    const { request_id: id } = await request(stack, 'e2e-token');
    await until('form', () => stack.state.reports.ready);
    const socket = path.join(stack.base, 'daemon.sock');
    fs.renameSync(socket, `${socket}.off`);
    stack.state.go = true;
    await until('report', () => stack.state.reports.later);
    check('offline', 'token stays hidden without the daemon', clean(stack, 'inline') && clean(stack, 'later'));
    fs.renameSync(`${socket}.off`, socket);
    const { request: ended } = await until('late saving', async () => {
      const reply = await waitFor(stack, id);
      return reply.request?.status !== 'pending' && reply;
    });
    check('offline', 'next attempt stores the token', ended.status === 'stored');
  },
  async quit(stack) {
    const { request_id: id } = await request(stack, 'e2e-token');
    await until('form', () => stack.state.reports.ready);
    // By mistake. Each button is only there if the click before did not cancel.
    for (const label of ['Cancel request', 'Keep going', 'Cancel request', 'Keep going']) await clickPanel(stack, label);
    const pids = execFileSync('/usr/bin/pgrep', ['-P', String(stack.daemon.pid)], { encoding: 'utf8' }).trim().split('\n');
    pids.forEach((pid) => process.kill(Number(pid), 'SIGTERM'));
    const { request: ended } = await waitFor(stack, id);
    check('quit', 'quitting Chrome cancels the request', ended.status === 'cancelled');
  },
};

// A tab of the test's Chrome, the way a human uses it: only real input events.
async function attach(stack, tab) {
  const [port] = fs.readFileSync(path.join(stack.profile ?? path.join(stack.base, 'chrome-profile'), 'DevToolsActivePort'), 'utf8').split('\n');
  const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
  const page = targets.find(({ id, type, url }) => type === 'page' && (!tab || id === tab) && url.startsWith('https://') && !url.endsWith('?mine'));
  const socket = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });
  const replies = new Map();
  let id = 0;
  socket.onmessage = ({ data }) => { const reply = JSON.parse(data); replies.get(reply.id)?.(reply.result); };
  const call = (method, params = {}) => new Promise((resolve, reject) => {
    setTimeout(() => reject(new Error(`no answer from the tab: ${method} ${params.expression ?? params.type ?? ''}`)), 10_000 * PATIENCE);
    replies.set(++id, resolve);
    socket.send(JSON.stringify({ id, method, params }));
  });
  const run = async (expression, userGesture = false) => (await call('Runtime.evaluate', { expression, userGesture, awaitPromise: true, returnByValue: true })).result.value;
  const point = async (x, y) => {
    const at = { x, y, button: 'left', clickCount: 1 };
    await call('Input.dispatchMouseEvent', { type: 'mousePressed', ...at });
    await call('Input.dispatchMouseEvent', { type: 'mouseReleased', ...at });
  };
  const text = (node) => (node.nodeValue ?? '') + (node.children ?? []).map(text).join('');
  const find = (node, fits, inside) => {
    if (inside && fits(node)) return node;
    for (const root of node.shadowRoots ?? []) { const hit = find(root, fits, inside || root.shadowRootType === 'closed'); if (hit) return hit; }
    for (const child of node.children ?? []) { const hit = find(child, fits, inside); if (hit) return hit; }
    return null;
  };
  const panel = async (fits) => find((await call('DOM.getDocument', { depth: -1, pierce: true })).root, fits, false);
  return {
    call, run, point,
    front: () => call('Page.bringToFront'),
    close: () => socket.close(),
    click: async (selector) => point(...await until(selector, () => run(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e) return null; e.scrollIntoView({ block: 'center' }); const r = e.getBoundingClientRect(); return r.width ? [r.x + r.width / 2, r.y + r.height / 2] : null; })()`))),
    panel: async () => text((await panel((node) => node.nodeName === 'SECTION' || node.nodeName === 'DIV')) ?? {}),
    // It may be in the document before it is drawn.
    press: async (label) => {
      const quad = await until(`button "${label}"`, async () => {
        const button = await panel((node) => node.nodeName === 'BUTTON' && text(node) === label);
        return button && (await call('DOM.getContentQuads', { nodeId: button.nodeId }))?.quads?.[0];
      });
      await point((quad[0] + quad[4]) / 2, (quad[1] + quad[5]) / 2);
    },
  };
}

// Clicks a button of the panel like a mouse does. Scripts cannot do that, not even ours.
async function clickPanel(stack, label, copyFirst, tab) {
  const page = await attach(stack, tab);
  try {
    if (tab) await page.front();
    if (copyFirst && !await page.run('copyKey()', true)) throw new Error('the page could not copy');
    await page.press(label);
  } finally { page.close(); }
}

async function website(kind, stack, { host = SHOP, key = {}, file = {}, value, click }) {
  stack.state.tokens.push(value);
  Object.assign(stack.state, { key, file });
  const { request_id: id } = await stack.tool('request_secret', {
    name: 'shop-key', url: `https://${host}/keys`, project: 'Shop', environment: 'test', description: 'Deploy',
    fill: { 'Token name': 'shop-deploy', Access: 'Developer', 'Read only': 'yes', Password: 'never' },
  });
  await until('key on the page', () => stack.state.ready);
  check(kind, 'form filled in, password left alone',
    JSON.stringify(stack.state.form) === JSON.stringify(['shop-deploy', 'dev', true, '', '/keys']));
  if (click) await clickPanel(stack, click, Boolean(key.copy));
  const listed = await until('key stored', async () => {
    const reply = await waitFor(stack, id);
    return reply.request?.status !== 'pending' && reply;
  }, 20_000);
  stack.state.stored = true;
  const [secret] = listed.secrets;
  check(kind, 'key stored', listed.request.status === 'stored' && listed.secrets.length === 1 && secret.project === 'Shop');
  const { stdout } = await stack.tool('run_with_secrets', {
    argv: ['/bin/sh', '-c', 'printf %s "$KEY" | /usr/bin/shasum -a 256'], env: { KEY: 'shop-key' },
  });
  check(kind, 'command receives the real value', stdout.startsWith(sha256(value)));
  return secret;
}

scenarios.shape = async (stack) => {
  const value = `sk_${'test'}_${alnum(40)}`;
  const secret = await website('shape', stack, { key: { show: `Your key: ${value} (copy it now)` }, value, click: 'Save' });
  check('shape', 'provider recognized', secret.provider === 'stripe-test');
};
scenarios.paste = async (stack) => {
  const value = alnum(40);
  await website('paste', stack, { key: { copy: value }, value, click: 'Save copied key' });
  await until('paste report', () => stack.state.pasted !== undefined);
  check('paste', 'page does not notice the paste', stack.state.pasted === false);
};
scenarios.file = async (stack) => {
  const value = `-----BEGIN ${'PRIVATE'} KEY-----\n${alnum(64)}\n${alnum(64)}\n-----END ${'PRIVATE'} KEY-----\n`;
  const secret = await website('file', stack, { host: APPLE, key: { file: true }, file: { name: 'AuthKey_ABC123DEF4.p8', data: value }, value });
  check('file', 'Apple key keeps its IDs', secret.provider === 'apple' && secret.note === `Deploy · Key ID: ABC123DEF4 · Issuer ID: ${ISSUER}`);
  check('file', 'downloaded file is gone', fs.readdirSync(path.join(stack.base, 'incoming')).length === 0
    && !fs.existsSync(path.join(stack.base, 'home/Downloads')));
};

scenarios.closed = async (stack) => {
  const { request_id: id } = await request(stack, 'e2e-token');
  await until('form', () => stack.state.reports.ready);
  const { request: ended } = await waitFor(stack, id);
  check('closed', 'closing the window cancels the request', ended.status === 'cancelled');
};

// The user's Chrome. Started again, it still has its extension.
function startChrome(stack) {
  const chrome = spawn('/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', [
    `--user-data-dir=${stack.profile}`, '--no-first-run', '--no-default-browser-check', '--remote-debugging-pipe',
    '--enable-unsafe-extension-debugging', ...JSON.parse(stack.env.KEYFERRY_TEST_CHROME_ARGS), 'about:blank',
  ], { env: stack.env, stdio: ['ignore', 'ignore', 'ignore', 'pipe', 'pipe'] });
  stack.children.push(chrome);
  const waiting = new Map();
  let buffer = '';
  let next = 0;
  chrome.stdio[4].on('data', (data) => {
    buffer += data;
    for (let end = buffer.indexOf('\0'); end >= 0; end = buffer.indexOf('\0')) {
      const message = JSON.parse(buffer.slice(0, end));
      buffer = buffer.slice(end + 1);
      waiting.get(message.id)?.(message);
    }
  });
  const call = (method, params = {}, sessionId = undefined) => new Promise((resolve, reject) => {
    const id = ++next;
    waiting.set(id, ({ result, error }) => (error ? reject(new Error(`${method}: ${error.message}`)) : resolve(result)));
    chrome.stdio[3].write(`${JSON.stringify({ id, method, params, sessionId })}\0`);
  });
  const pages = async () => (await call('Target.getTargets')).targetInfos.filter(({ type }) => type === 'page');
  const quit = async () => {
    await call('Browser.close').catch(() => {});
    await until('Chrome ends', () => chrome.exitCode !== null || chrome.signalCode !== null);
  };
  return { chrome, call, pages, quit };
}

// The Chrome that the user browses with. The test starts one of its own, in a
// home folder of its own, and adds the extension like the user does.
// `before` may change the extension in between.
async function everydayChrome(stack, before) {
  const bridge = (request) => JSON.parse(execFileSync(stack.binary, ['raw-request'], { env: stack.env, input: JSON.stringify(request) }));
  const profile = path.join(stack.base, 'home/Library/Application Support/Google/Chrome');
  const opener = path.join(stack.base, 'open');
  fs.writeFileSync(opener, `#!/bin/sh\nfor page; do :; done\nport=$(/usr/bin/head -1 '${profile}/DevToolsActivePort') || exit 1\nexec /usr/bin/curl -sf -o /dev/null -X PUT "http://127.0.0.1:$port/json/new?$page"\n`, { mode: 0o700 });
  stack.profile = profile;
  const on = bridge({ type: 'SetBrowser', browser: 'chrome' });
  check(stack.kind, 'waits for the extension', on.browser === 'chrome' && !on.connected && fs.existsSync(path.join(on.extension, 'manifest.json')));

  const { chrome, call, pages, quit } = startChrome(stack);
  // Nobody can add the extension without the developer mode, and Chrome turns the
  // extension off when it loads itself again without it.
  const { targetId: settings } = await call('Target.createTarget', { url: 'chrome://extensions' });
  const { sessionId } = await call('Target.attachToTarget', { targetId: settings, flatten: true });
  await until('developer mode', async () => (await call('Runtime.evaluate', {
    expression: `(async () => { const { developerPrivate: d } = chrome; if (!d) return false; await d.updateProfileConfiguration({ inDeveloperMode: true }); return (await d.getProfileConfiguration()).inDeveloperMode; })()`,
    awaitPromise: true, returnByValue: true,
  }, sessionId)).result.value === true);
  await call('Target.closeTarget', { targetId: settings });
  const downloads = path.join(stack.base, 'home/Downloads');
  fs.mkdirSync(downloads, { recursive: true });
  await call('Browser.setDownloadBehavior', { behavior: 'allow', downloadPath: downloads });
  const updated = before?.(fs.realpathSync(on.extension));
  await call('Extensions.loadUnpacked', { path: fs.realpathSync(on.extension) });
  await until('extension says hello', () => bridge({ type: 'Browser' }).connected);
  updated?.();
  return { chrome, call, pages, quit, downloads, bridge };
}

scenarios.everyday = async (stack) => {
  const kind = 'everyday';
  const { chrome, call, pages, bridge } = await everydayChrome(stack);
  // A page of the user, on the very website that the request is about.
  await call('Target.createTarget', { url: `https://${SHOP}/keys?mine` });
  const value = `sk_${'test'}_${alnum(40)}`;
  await website(kind, stack, { key: { show: `Your key: ${value}` }, value, click: 'Save' });
  check(kind, 'only one page was filled in', stack.state.forms === 1);
  check(kind, 'Keyferry started no Chrome of its own', !fs.existsSync(path.join(stack.base, 'chrome-profile/DevToolsActivePort')));
  await until('page closed', async () => (await pages()).length === 2);
  check(kind, 'only the page of the request is closed', (await pages()).some(({ url }) => url.endsWith('?mine')) && chrome.exitCode === null);

  const second = await stack.tool('request_secret', { name: 'second', url: `https://${SHOP}/keys`, project: 'Shop' });
  const tab = await until('page of the second request', async () => (await pages()).find(({ url }) => url.endsWith('/keys')));
  await call('Target.closeTarget', { targetId: tab.targetId });
  check(kind, 'closing the page cancels the request', (await waitFor(stack, second.request_id)).request.status === 'cancelled');

  await call('Browser.close').catch(() => {});
  await until('Chrome ends', () => chrome.exitCode !== null || chrome.signalCode !== null);
  fs.writeFileSync(path.join(stack.base, 'open'), '#!/bin/sh\necho "$@" >> "$0ed"\n');
  const third = await stack.tool('request_secret', { name: 'third', url: `https://${SHOP}/keys`, project: 'Shop' });
  const opened = () => fs.readFileSync(path.join(stack.base, 'opened'), 'utf8').trim().split('\n');
  await until('page without the extension', () => opened().length === 2, 20_000);
  check(kind, 'without the extension the page opens in Chrome all the same', opened()[1] === `-b com.google.Chrome https://${SHOP}/keys` && !bridge({ type: 'Browser' }).connected);
  bridge({ type: 'CancelRequest', request_id: third.request_id });
  check(kind, 'another choice removes the permission', bridge({ type: 'SetBrowser', browser: 'default' }).browser === 'default'
    && !fs.existsSync(path.join(stack.profile, 'NativeMessagingHosts/dev.keyferry.host.json')));
};
// The agent does not know the website: it finds the way and corrects itself.
scenarios.navigate = async (stack) => {
  const kind = 'navigate';
  const { bridge, pages } = await everydayChrome(stack);
  bridge({ type: 'SetFullAuto', on: true });
  const value = `sk_${'test'}_${alnum(40)}`;
  stack.state.tokens.push(value);
  stack.state.key = { show: `Your token: ${value}`, earlier: '' };
  const ask = (fill, press) => stack.tool('request_secret', { name: 'npm-key', url: `https://${SHOP}/tokens`, project: 'Shop', fill, press });
  const fill = { 'Token name': 'deploy', 'Packages and scopes': 'Read and write', 'Only select packages and scopes': 'yes', 'Select packages': 'two', Organizations: 'No access', Expiration: '90 days' };

  const { request_id: id } = await ask(fill, ['Delete all tokens']);
  const lost = (await waitFor(stack, id)).request;
  check(kind, 'the agent learns that the form is elsewhere', lost.page?.state === 'fields_not_set' && lost.page.address === `https://${SHOP}/tokens`
    && lost.page.buttons.includes('Generate new token') && !lost.page.buttons.some((name) => /delete/i.test(name)));
  await ask(fill, ['Generate new token', 'Granular access token']);
  const unclear = (await waitFor(stack, id)).request;
  const permission = unclear.page?.not_set.find(({ name }) => name === 'Packages and scopes');
  check(kind, `the agent learns the options ${JSON.stringify(unclear.page?.not_set)}`, unclear.page?.state === 'fields_not_set'
    && unclear.page.not_set.length === 3 && permission?.options.includes('read and write (publish and stage)'));
  check(kind, 'nothing is created yet', stack.state.forms === undefined);
  const again = await ask({ ...fill, 'Packages and scopes': 'Read and write (publish)' }, ['Generate new token', 'Granular access token']);
  check(kind, 'same request, same page', again.request_id === id && (await pages()).filter(({ url }) => url.startsWith('https:')).length === 1);
  const refused = await until('the website refuses the name', async () => {
    const { request } = await waitFor(stack, id);
    return request.page?.state === 'not_accepted' && request;
  }, 40_000);
  check(kind, 'the agent learns why the form was not accepted', refused.page.messages.some((text) => text.includes('taken')));
  await ask({ ...fill, 'Token name': 'deploy-2', 'Packages and scopes': 'Read and write (publish)' }, ['Generate new token', 'Granular access token']);
  const listed = await until('key stored', async () => {
    const reply = await waitFor(stack, id);
    return reply.request.status !== 'pending' && reply;
  }, 40_000);
  const form = stack.state.form;
  check(kind, `the corrected form creates the key ${JSON.stringify(form)}`, listed.request.status === 'stored' && form.name === 'deploy-2'
    && form.perm === 'publish' && form.packages.join() === 'two' && form.orgs === 'No access' && form.days === '90 days');
  check(kind, 'nothing else was pressed', form.bad === 0 && !stack.state.wiped && form.clicks === 2 && stack.state.forms === 1);
};
// The agent sends the same request again while the key is already on the page.
scenarios.again = async (stack) => {
  const kind = 'again';
  const { pages } = await everydayChrome(stack);
  const value = alnum(40);
  stack.state.tokens.push(value);
  stack.state.key = { copy: value };
  const ask = () => stack.tool('request_secret', { name: 'shop-key', url: `https://${SHOP}/keys`, project: 'Shop', fill: { 'Token name': 'deploy' } });
  const { request_id: id } = await ask();
  await until('key on the page', () => stack.state.ready);
  const first = await tabOf(pages, '/keys');
  const again = await ask();
  check(kind, 'it is still the same request', again.request_id === id);
  await sleep(4000);
  await clickPanel(stack, 'Save copied key', true, first.targetId);
  const listed = await waitFor(stack, id);
  check(kind, 'the page with the key can still save it', listed.request.status === 'stored');
};
// Chrome loads the extension again, for example after an update of Keyferry.
scenarios.reload = async (stack) => {
  const kind = 'reload';
  const { call, pages } = await everydayChrome(stack);
  const value = alnum(40);
  stack.state.tokens.push(value);
  stack.state.key = { copy: value };
  const { request_id: id } = await stack.tool('request_secret', { name: 'shop-key', url: `https://${SHOP}/keys`, project: 'Shop', fill: { 'Token name': 'deploy' } });
  await until('key on the page', () => stack.state.ready);
  const page = await tabOf(pages, '/keys');
  await call('Extensions.loadUnpacked', { path: fs.realpathSync(path.join(stack.base, 'extension')) });
  await sleep(4000);
  await clickPanel(stack, 'Save copied key', true, page.targetId);
  const listed = await waitFor(stack, id);
  check(kind, 'the open page can still save the key', listed.request.status === 'stored');
};
// Puts an older extension in place of this one, and returns what installs the update.
// KEYFERRY_TEST_OLD can name the folder of a real old version.
function older(stack, extension) {
  const now = path.join(stack.base, 'extension-now');
  fs.cpSync(extension, now, { recursive: true });
  if (process.env.KEYFERRY_TEST_OLD) fs.cpSync(process.env.KEYFERRY_TEST_OLD, extension, { recursive: true });
  else {
    const change = (name, from, to) => {
      const file = path.join(extension, name);
      const text = fs.readFileSync(file, 'utf8');
      if (!text.includes(from)) throw new Error(`${name} has changed`);
      fs.writeFileSync(file, text.replace(from, to));
    };
    const { version } = JSON.parse(fs.readFileSync(path.join(extension, 'manifest.json'), 'utf8'));
    change('manifest.json', `"${version}"`, '"0.1.0"');
    change('background.js', ', version: VERSION }', ' }');
    change('background.js', "if (message?.type === 'version') return { version: VERSION };", '');
    change('background.js', 'chrome.runtime.reload();', '');
  }
  return () => { fs.cpSync(now, extension, { recursive: true }); };
}
async function takenByTheNewOne(kind, stack, bridge) {
  bridge({ type: 'SetFullAuto', on: true });
  const value = alnum(40);
  stack.state.tokens.push(value);
  stack.state.key = { copy: value };
  const { request_id: id } = await stack.tool('request_secret', {
    name: 'edge-key', url: `https://${SHOP}/profile/api-tokens`, fill: { 'Token name': 'shop', Access: 'Read' },
  });
  check(kind, 'the new version takes the request and stores the key', await ended(stack, id, 40_000) === 'stored' && await digest(stack, 'edge-key') === sha256(value));
  check(kind, 'created once', stack.state.forms === 1);
}
// Keyferry was updated while Chrome runs. The first request makes the extension load the
// new version, which then takes the request.
scenarios.updated = async (stack) => {
  const kind = 'updated';
  const { bridge, pages } = await everydayChrome(stack, (extension) => older(stack, extension));
  await takenByTheNewOne(kind, stack, bridge);
  await until('page closed', async () => !(await pages()).some(({ url }) => url.startsWith('https:') || url.startsWith('chrome-extension:')));
};
// The same, but Chrome was started again after the update. It reads the new manifest and
// still runs the old service worker, from its own store.
scenarios.restarted = async (stack) => {
  const kind = 'restarted';
  let folder;
  let update;
  const { bridge, quit } = await everydayChrome(stack, (extension) => {
    folder = extension;
    update = older(stack, extension);
  });
  await quit();
  update();
  const { call, pages } = startChrome(stack);
  await until('Chrome is back', async () => (await pages()).length);
  // Chrome forgets an extension that a test has added, but not its service worker.
  await call('Extensions.loadUnpacked', { path: folder });
  // The page of the extension is the only one.
  const [blank] = await pages();
  const alone = until('its page', async () => (await pages()).length > 1).then(() => call('Target.closeTarget', { targetId: blank.targetId }));
  await takenByTheNewOne(kind, stack, bridge);
  await alone;
  await until('page closed', async () => !(await pages()).some(({ url }) => url.startsWith('https:') || url.startsWith('chrome-extension:')));
};
scenarios.everydayfile = async (stack) => {
  const kind = 'everydayfile';
  const { downloads } = await everydayChrome(stack);
  const own = path.join(downloads, 'mine.pem');
  const pem = () => `-----BEGIN ${'PRIVATE'} KEY-----\n${alnum(64)}\n${alnum(64)}\n-----END ${'PRIVATE'} KEY-----\n`;
  fs.writeFileSync(own, pem());
  const value = pem();
  const secret = await website(kind, stack, { host: APPLE, key: { file: true }, file: { name: 'AuthKey_ABC123DEF4.p8', data: value }, value });
  check(kind, 'Apple key keeps its IDs', secret.provider === 'apple' && secret.note === `Deploy · Key ID: ABC123DEF4 · Issuer ID: ${ISSUER}`);
  check(kind, 'Keyferry started no Chrome of its own', !fs.existsSync(path.join(stack.base, 'chrome-profile/DevToolsActivePort')));
  await until('file deleted', () => fs.readdirSync(downloads).length === 1);
  check(kind, 'only the downloaded key is gone', fs.existsSync(own));
};

scenarios.fullauto = async (stack) => {
  const kind = 'fullauto';
  const bridge = (message) => JSON.parse(execFileSync(stack.binary, ['raw-request'], { env: stack.env, input: JSON.stringify(message) }));
  check(kind, 'off at first', bridge({ type: 'Browser' }).full_auto === false);
  check(kind, 'can be turned on', bridge({ type: 'SetFullAuto', on: true }).full_auto === true);
  const value = `sk_${'test'}_${alnum(40)}`;
  stack.state.tokens.push(value);
  stack.state.key = { show: `Your token: ${value}`, earlier: `Example: sk_${'test'}_${alnum(40)}` };
  const ask = (name, fill) => stack.tool('request_secret', { name, url: `https://${SHOP}/tokens/new`, project: 'Shop', fill });

  const first = await ask('unclear', { 'Token name': 'deploy', Permissions: 'No access', Account: 'Delete account' });
  const { request: unclear } = await waitFor(stack, first.request_id);
  await sleep(3000);
  check(kind, 'creates nothing while a field is unclear', stack.state.forms === undefined);
  check(kind, 'the agent learns which field is unclear', unclear.page?.state === 'fields_not_set'
    && unclear.page.not_set.some(({ name }) => name === 'organizations'));
  bridge({ type: 'CancelRequest', request_id: first.request_id });

  const second = await ask('npm-key', {
    'Token name': 'deploy', 'Bypass 2FA': 'yes', 'Packages and scopes': 'Read and write', 'Select packages': 'two',
    Organizations: 'No access', Expiration: '90 days',
  });
  check(kind, 'the agent learns that it runs by itself', second.next_step.includes('full auto'));
  const listed = await until('key stored', async () => {
    const reply = await waitFor(stack, second.request_id);
    return reply.request?.status !== 'pending' && reply;
  }, 20_000);
  const form = stack.state.form;
  check(kind, `whole form filled in ${JSON.stringify(form)}`, form.name === 'deploy' && form.bypass === true && form.perm === 'Read and write'
    && form.which === 'some' && form.packages.join() === 'two' && form.orgs === 'No access' && form.days === '90 days' && form.early === 0);
  check(kind, 'only the button for the key was pressed, once', form.clicks === 1 && form.bad === 0 && stack.state.forms === 1);
  const { stdout } = await stack.tool('run_with_secrets', { argv: ['/bin/sh', '-c', 'printf %s "$KEY" | /usr/bin/shasum -a 256'], env: { KEY: 'npm-key' } });
  check(kind, 'the new key is stored, not the one from before', listed.request.status === 'stored' && stdout.startsWith(sha256(value)));
};

// --- the user, the agent and Keyferry on the same page -----------------------

const digest = async (stack, name) => (await stack.tool('run_with_secrets', {
  argv: ['/bin/sh', '-c', 'printf %s "$KEY" | /usr/bin/shasum -a 256'], env: { KEY: name },
})).stdout.slice(0, 64);
const ended = async (stack, id, ms = 30_000) => {
  let last;
  try {
    return await until('request ends', async () => {
      ({ request: last } = await waitFor(stack, id));
      return last.status !== 'pending' && last.status;
    }, ms);
  } catch (error) {
    throw new Error(`${error.message}: ${JSON.stringify(last.page)}`);
  }
};
const tabOf = (pages, part) => until(`tab ${part}`, async () => (await pages()).find(({ url }) => url.includes(part)));

// The website asks something in between. The agent must hear about it at once.
async function choice(stack, auto) {
  const { kind } = stack;
  const { bridge, pages } = await everydayChrome(stack);
  if (auto) bridge({ type: 'SetFullAuto', on: true });
  const value = `sk_${'test'}_${alnum(40)}`;
  stack.state.tokens.push(value);
  stack.state.key = { show: value };
  const ask = (fill) => stack.tool('request_secret', { name: 'pay-key', url: `https://${SHOP}/apikeys`, fill });
  const { request_id: id } = await ask({ 'Key name': 'shop' });
  const tab = await tabOf(pages, '/apikeys');
  if (!auto) await clickPanel(stack, 'Create key for me', false, tab.targetId);
  const begin = Date.now();
  const { request: open } = await until('question', async () => {
    const reply = await waitFor(stack, id);
    return reply.request.page?.other_fields?.length && reply;
  }, 20_000);
  const [question] = open.page.other_fields;
  check(kind, `the agent hears about the question after ${Math.round((Date.now() - begin) / 1000)} s`, Date.now() - begin < 15_000 * PATIENCE
    && question.name === 'choose how you will use this key' && question.open && question.options.length === 3);
  check(kind, 'nothing is chosen without the agent', stack.state.forms === undefined);
  await ask({ 'Key name': 'shop', 'Choose how you will use this key': 'Building your own integration' });
  check(kind, 'key stored', await ended(stack, id) === 'stored' && await digest(stack, 'pay-key') === sha256(value));
  const { form } = stack.state;
  check(kind, `the right card and one key ${JSON.stringify(form)}`, form.use === 'Building your own integration' && form.name === 'shop' && form.clicks === 1 && form.opened === 1);
}
scenarios.choice = (stack) => choice(stack, true);
scenarios.choiceclick = (stack) => choice(stack, false);

// The user scrolls, clicks around, opens another tab, follows a link and reloads.
scenarios.disturbed = async (stack) => {
  const kind = 'disturbed';
  const { bridge, call, pages } = await everydayChrome(stack);
  bridge({ type: 'SetFullAuto', on: true });
  const value = alnum(40);
  stack.state.tokens.push(value);
  stack.state.key = { copy: value };
  const { request_id: id } = await stack.tool('request_secret', {
    name: 'edge-key', url: `https://${SHOP}/profile/api-tokens`, fill: { 'Token name': 'shop', Access: 'Read' },
  });
  const { targetId } = await tabOf(pages, '/profile/api-tokens');
  // Input gets lost in a tab that is just changing from one website to another.
  await until('the page', () => stack.state.visits);
  await sleep(1000);
  const page = await attach(stack, targetId);
  await page.front();
  for (let round = 0; round < 4; round += 1) {
    await page.point(20, 440); // Not on Keyferry's panel.
    await sleep(250);
  }
  // Right onto "Cancel request", by mistake.
  await page.press('Cancel request');
  await page.press('Keep going');
  await page.click('a[href="/elsewhere"]');
  await until('the other page', () => stack.state.visits.includes('/elsewhere'));
  const other = await call('Target.createTarget', { url: 'about:blank' });
  await sleep(1500);
  await call('Target.closeTarget', other);
  await page.front();
  await until('Keyferry goes back', () => stack.state.visits.filter((visit) => visit === '/profile/api-tokens').length > 1, 25_000);
  await page.call('Page.reload');
  check(kind, 'key stored all the same', await ended(stack, id) === 'stored' && await digest(stack, 'edge-key') === sha256(value));
  const { form } = stack.state;
  check(kind, `one key with the right access ${JSON.stringify(form)}`, form.name === 'shop' && form.access === 'Read' && form.clicks === 1 && stack.state.forms === 1);
  check(kind, 'nothing got to the clipboard', await page.run('leaked') === 0);
  page.close();
};

// The user has to sign in first and ends up on another page.
scenarios.signin = async (stack) => {
  const kind = 'signin';
  const { bridge, pages } = await everydayChrome(stack);
  bridge({ type: 'SetFullAuto', on: true });
  const value = `sk_${'test'}_${alnum(40)}`;
  stack.state.tokens.push(value);
  stack.state.key = { show: value };
  const { request_id: id } = await stack.tool('request_secret', { name: 'home-key', url: `https://${SHOP}/account/keys`, fill: { Name: 'shop' } });
  const { targetId } = await tabOf(pages, '/login');
  const { request: open } = await until('the agent hears about it', async () => {
    const reply = await waitFor(stack, id);
    return reply.request.page?.state === 'sign_in' && reply;
  });
  check(kind, 'the agent learns that the user has to sign in', open.next_step.includes('sign in') && !open.page.buttons);
  const page = await attach(stack, targetId);
  await page.front();
  await page.click('#in');
  check(kind, 'key stored', await ended(stack, id) === 'stored' && await digest(stack, 'home-key') === sha256(value));
  check(kind, 'nothing pressed on the way', stack.state.forms === 1 && stack.state.form.name === 'shop' && stack.state.visits.includes('/home'));
  page.close();
};

const notesOf = (stack) => { try { return fs.readFileSync(path.join(stack.base, 'test-notes.log'), 'utf8'); } catch { return ''; } };
const pemFile = () => `-----BEGIN ${'PRIVATE'} KEY-----\n${alnum(64)}\n${alnum(64)}\n-----END ${'PRIVATE'} KEY-----\n`;

scenarios.proof = async (stack) => {
  const kind = 'proof';
  const { request_id: id } = await request(stack, 'proof-token');
  const { request: open } = await until('the agent hears about it', async () => {
    const reply = await waitFor(stack, id);
    return reply.request.page?.state === 'sign_in' && reply;
  });
  check(kind, 'the agent learns that the user has to sign in', open.next_step.includes('sign in'));
  await until('a note for the user', () => notesOf(stack).includes('Please sign in to github.com | Your agent needs “proof-token”.'));
  stack.state.go = true;
  // Keyferry's own window is in the background here, so the next click has its note, too.
  await until('a note for the click', () => notesOf(stack).includes('One click for “proof-token”'));
  stack.state.click = true;
  check(kind, 'token stored', await ended(stack, id) === 'stored');
  stack.state.stored = true;
  await until('no note any more', () => notesOf(stack).trim().endsWith('\n-'));
};

// The key comes as a file, after a button that nobody mentioned.
scenarios.download = async (stack) => {
  const kind = 'download';
  const { bridge, downloads } = await everydayChrome(stack);
  bridge({ type: 'SetFullAuto', on: true });
  const value = pemFile();
  stack.state.file = { name: 'AuthKey_ABC123DEF4.p8', data: value };
  const { request_id: id } = await stack.tool('request_secret', {
    name: 'push-key', url: `https://${SHOP}/authkeys/add`, fill: { 'Key Name': 'shop', 'Push notifications': 'yes' },
  });
  check(kind, 'key stored', await ended(stack, id) === 'stored' && await digest(stack, 'push-key') === sha256(value));
  const { form, downloads: count } = stack.state;
  check(kind, `one key, downloaded once ${JSON.stringify(form)}`, form.name === 'shop' && form.push && form.clicks === 1 && stack.state.forms === 1 && count === 1);
  await until('file deleted', () => fs.readdirSync(downloads).length === 0);
  const { secrets } = await stack.tool('list_secrets', {});
  check(kind, 'its number is kept', secrets[0].note === 'Key ID: ABC123DEF4');
};

// The agent did everything but the last click, and the user has not turned on full auto.
scenarios.downloadclick = async (stack) => {
  const kind = 'downloadclick';
  const { pages } = await everydayChrome(stack);
  const value = pemFile();
  stack.state.file = { name: 'AuthKey_ABC123DEF4.p8', data: value };
  const { request_id: id } = await stack.tool('request_secret', { name: 'push-key', url: `https://${SHOP}/authkeys/review/ABC123DEF4`, press: ['Download'] });
  const { targetId } = await tabOf(pages, '/authkeys/review');
  await until('the agent hears about it', async () => (await waitFor(stack, id)).request.page?.state === 'ready');
  check(kind, 'nothing without the click', stack.state.downloads === undefined);
  const page = await attach(stack, targetId);
  await page.front();
  await page.press('Download key');
  check(kind, 'key stored', await ended(stack, id) === 'stored' && await digest(stack, 'push-key') === sha256(value) && stack.state.downloads === 1);
  page.close();
};

// The website asks once more who is there, without a field for a password.
scenarios.confirm = async (stack) => {
  const kind = 'confirm';
  const { bridge, pages } = await everydayChrome(stack);
  bridge({ type: 'SetFullAuto', on: true });
  const value = `sk_${'test'}_${alnum(40)}`;
  stack.state.tokens.push(value);
  stack.state.key = { show: value };
  const { request_id: id } = await stack.tool('request_secret', { name: 'app-key', url: `https://${SHOP}/apps/secret`, fill: { Name: 'shop' } });
  const { targetId } = await tabOf(pages, '/apps/secret');
  await until('the agent hears about it', async () => (await waitFor(stack, id)).request.page?.state === 'sign_in');
  await until('a note for the user', () => notesOf(stack).includes(`Please sign in to ${SHOP} | Your agent needs “app-key”.`));
  const page = await attach(stack, targetId);
  await page.front();
  await page.click('#in');
  check(kind, 'key stored', await ended(stack, id) === 'stored' && await digest(stack, 'app-key') === sha256(value) && stack.state.forms === 1);
  await until('the note is gone', () => notesOf(stack).trim().endsWith('\n-'));
  page.close();
};

// The agent fills in the form, Keyferry only does the last step.
scenarios.handoff = async (stack) => {
  const kind = 'handoff';
  const { call, pages } = await everydayChrome(stack);
  const value = alnum(40);
  stack.state.tokens.push(value);
  stack.state.key = { copy: value };
  // The agent does the form by itself, with its own browser tools.
  await call('Target.createTarget', { url: `https://${SHOP}/elsewhere` });
  const { targetId } = await call('Target.createTarget', { url: `https://${SHOP}/profile/api-tokens` });
  const page = await attach(stack, targetId);
  await page.click('#n');
  await page.call('Input.insertText', { text: 'by-agent' });
  await page.click('[value=Edit]');
  await page.click('#next');
  await until('last page', () => page.run(`Boolean(document.getElementById('go'))`));
  await call('Target.createTarget', { url: 'about:blank' });
  const { request_id: id, next_step: next } = await stack.tool('request_secret', { name: 'edge-key', url: `https://${SHOP}/profile/api-tokens`, prepared: true });
  check(kind, 'the agent learns who presses the button', next.includes('Create key'));
  await page.press('Create key');
  check(kind, 'key stored', await ended(stack, id) === 'stored' && await digest(stack, 'edge-key') === sha256(value));
  const { form, visits } = stack.state;
  check(kind, `the form of the agent, sent once ${JSON.stringify(form)}`, form.name === 'by-agent' && form.access === 'Edit' && form.clicks === 1
    && visits.filter((visit) => visit === '/profile/api-tokens').length === 1);
  await until('tab closed', async () => !(await pages()).some(({ url }) => url.includes('/profile/api-tokens')));
  check(kind, 'other tabs stay open', (await pages()).some(({ url }) => url.includes('/elsewhere')));
};

// Nobody uses Keyferry's panel: the user creates and copies the key as always.
scenarios.usercopy = async (stack) => {
  const kind = 'usercopy';
  const { pages } = await everydayChrome(stack);
  const value = alnum(40);
  stack.state.tokens.push(value);
  stack.state.key = { copy: value };
  const { request_id: id } = await stack.tool('request_secret', {
    name: 'edge-key', url: `https://${SHOP}/profile/api-tokens`, fill: { 'Token name': 'shop', Access: 'Read' },
  });
  const { targetId } = await tabOf(pages, '/profile/api-tokens');
  const page = await attach(stack, targetId);
  await until('form filled in', () => page.run(`document.querySelector('[value=Read]')?.checked && at('n').value === 'shop'`));
  await page.click('#next');
  await page.click('#go');
  await page.click('#c');
  check(kind, 'key stored', await ended(stack, id) === 'stored' && await digest(stack, 'edge-key') === sha256(value));
  check(kind, 'created once', stack.state.forms === 1);
  page.close();
};

// A key that is useless without the value next to it.
scenarios.pair = async (stack) => {
  const kind = 'pair';
  const { bridge } = await everydayChrome(stack);
  bridge({ type: 'SetFullAuto', on: true });
  const [accessId, secret] = [alnum(32), alnum(48)].map((text) => `a1${text}`);
  stack.state.tokens.push(accessId, secret);
  stack.state.key = { id: accessId, secret };
  const ask = (more) => stack.tool('request_secret', { name: 'r2-secret', url: `https://${SHOP}/r2/tokens`, fill: { 'Token name': 'shop' }, ...more });
  const { request_id: id } = await ask();
  const { request: open } = await until('labels', async () => {
    const reply = await waitFor(stack, id);
    return reply.request.page?.state === 'several_keys' && reply;
  }, 30_000);
  check(kind, `the agent learns the labels ${JSON.stringify(open.page.values)}`, ['access key id', 'secret access key'].every((label) => open.page.values.includes(label)));
  await ask({ take: 'Secret Access Key', also: { 'r2-id': 'Access Key ID' } });
  check(kind, 'both values stored', await ended(stack, id) === 'stored'
    && await digest(stack, 'r2-secret') === sha256(secret) && await digest(stack, 'r2-id') === sha256(accessId));
  check(kind, 'no second key was created', stack.state.forms === 1);
};

// The website shows only one of the two values at first.
scenarios.partly = async (stack) => {
  const kind = 'partly';
  const { bridge, pages } = await everydayChrome(stack);
  bridge({ type: 'SetFullAuto', on: true });
  const [accessId, secret] = [alnum(32), alnum(48)].map((text) => `a1${text}`);
  stack.state.tokens.push(accessId, secret);
  stack.state.key = { id: accessId, secret, later: true };
  const { request_id: id } = await stack.tool('request_secret', {
    name: 'r2-secret', url: `https://${SHOP}/r2/tokens`, fill: { 'Token name': 'shop' }, take: 'Secret Access Key', also: { 'r2-id': 'Access Key ID' },
  });
  const open = await until('the first value', async () => {
    const reply = await waitFor(stack, id);
    return reply.secrets.some(({ name }) => name === 'r2-secret') && reply;
  }, 30_000);
  check(kind, 'the key does not wait for the rest', open.request.status === 'pending' && await digest(stack, 'r2-secret') === sha256(secret)
    && !open.secrets.some(({ name }) => name === 'r2-id'));
  const page = await attach(stack, (await tabOf(pages, '/r2/tokens')).targetId);
  await page.front();
  await page.click('#more');
  check(kind, 'the rest follows under its own name', await ended(stack, id) === 'stored' && await digest(stack, 'r2-id') === sha256(accessId));
  check(kind, 'no second key was created', stack.state.forms === 1);
  page.close();
};

// The user closes the window with the form, and later loads the page again.
scenarios.reopened = async (stack) => {
  const kind = 'reopened';
  const { bridge, pages } = await everydayChrome(stack);
  bridge({ type: 'SetFullAuto', on: true });
  const value = `sk_${'test'}_${alnum(40)}`;
  stack.state.tokens.push(value);
  stack.state.key = { show: value };
  const ask = (fill) => stack.tool('request_secret', { name: 'pay-key', url: `https://${SHOP}/apikeys`, fill });
  const { request_id: id } = await ask({ 'Key name': 'shop' });
  const page = await attach(stack, (await tabOf(pages, '/apikeys')).targetId);
  await until('question', async () => (await waitFor(stack, id)).request.page?.other_fields?.length, 20_000);
  await page.front();
  await page.click('#close');
  await ask({ 'Key name': 'shop', 'Choose how you will use this key': 'Building your own integration' });
  await until('the form is open again', () => page.run('state.opened === 2 && Boolean(state.use)'), 25_000);
  await page.call('Page.reload');
  check(kind, 'key stored', await ended(stack, id, 40_000) === 'stored' && await digest(stack, 'pay-key') === sha256(value));
  const { form, visits } = stack.state;
  check(kind, `one key ${JSON.stringify(form)}`, stack.state.forms === 1 && form.clicks === 1 && form.name === 'shop' && visits.filter((visit) => visit === '/apikeys').length === 2);
  page.close();
};

// The page with the form of the agent is loaded again, so the form is empty.
scenarios.unprepared = async (stack) => {
  const kind = 'unprepared';
  const { call, pages } = await everydayChrome(stack);
  const value = alnum(40);
  stack.state.tokens.push(value);
  stack.state.key = { copy: value };
  const { targetId } = await call('Target.createTarget', { url: `https://${SHOP}/profile/api-tokens` });
  const page = await attach(stack, targetId);
  const prepare = async () => {
    await page.click('#n');
    await page.call('Input.insertText', { text: 'by-agent' });
    await page.click('[value=Edit]');
    await page.click('#next');
    await until('last page', () => page.run(`Boolean(document.getElementById('go'))`));
  };
  const ask = () => stack.tool('request_secret', { name: 'edge-key', url: `https://${SHOP}/profile/api-tokens`, prepared: true });
  await prepare();
  const { request_id: id } = await ask();
  await until('the tab is taken over', async () => (await page.panel()).includes('Create key'));
  await page.call('Page.reload');
  const { request: open } = await until('the agent hears about it', async () => {
    const reply = await waitFor(stack, id);
    return reply.request.page?.state === 'not_prepared' && reply;
  }, 30_000);
  check(kind, 'the agent learns that the form is empty', open.next_step.includes('loaded again') && stack.state.forms === undefined);
  await prepare();
  await ask();
  await page.press('Create key');
  check(kind, 'key stored', await ended(stack, id) === 'stored' && await digest(stack, 'edge-key') === sha256(value));
  check(kind, 'one key, with the form of the agent', stack.state.forms === 1 && stack.state.form.name === 'by-agent' && stack.state.form.access === 'Edit');
  await until('tab closed', async () => !(await pages()).some(({ url }) => url.includes('/profile/api-tokens')));
};

// "Stop" counts until the user says something else.
scenarios.stop = async (stack) => {
  const kind = 'stop';
  const { bridge, pages } = await everydayChrome(stack);
  bridge({ type: 'SetFullAuto', on: true });
  const value = alnum(40);
  stack.state.tokens.push(value);
  stack.state.key = { copy: value };
  const { request_id: id } = await stack.tool('request_secret', {
    name: 'edge-key', url: `https://${SHOP}/profile/api-tokens`, fill: { 'Token name': 'shop', Access: 'Read' },
  });
  const page = await attach(stack, (await tabOf(pages, '/profile/api-tokens')).targetId);
  await page.front();
  await page.press('Stop');
  await sleep(1000);
  await page.call('Page.reload');
  await sleep(7000);
  check(kind, 'nothing is created, also after a reload', stack.state.forms === undefined && (await page.panel()).includes('Create key for me'));
  await page.press('Create key for me');
  check(kind, 'one click and it goes on', await ended(stack, id) === 'stored' && await digest(stack, 'edge-key') === sha256(value) && stack.state.forms === 1);
  page.close();
};

// Cancelling takes two clicks, and then really cancels.
scenarios.cancel = async (stack) => {
  const kind = 'cancel';
  const { pages } = await everydayChrome(stack);
  const { request_id: id } = await stack.tool('request_secret', { name: 'edge-key', url: `https://${SHOP}/profile/api-tokens`, fill: { 'Token name': 'shop' } });
  const { targetId } = await tabOf(pages, '/profile/api-tokens');
  await until('the page', () => stack.state.visits);
  await sleep(1000);
  const page = await attach(stack, targetId);
  await page.front();
  await page.press('Cancel request');
  await sleep(1000);
  check(kind, 'one click is not enough', (await pages()).some(({ url }) => url.includes('/profile/api-tokens')));
  await page.press('Yes, cancel');
  check(kind, 'cancelled', await ended(stack, id, 10_000) === 'cancelled' && stack.state.forms === undefined);
  page.close();
};

// Everything that needs no website.
scenarios.local = async (stack) => {
  const kind = 'local';
  const values = { STRIPE_SECRET_KEY: `sk_${'test'}_${alnum(40)}`, DB_PASSWORD: alnum(24) };
  const work = fs.mkdtempSync('/private/tmp/kf-env-');
  cleanups.push(() => fs.rmSync(work, { recursive: true, force: true }));
  const env = path.join(work, '.env');
  fs.writeFileSync(env, `PORT=3000\nSTRIPE_SECRET_KEY=${values.STRIPE_SECRET_KEY}\nexport DB_PASSWORD="${values.DB_PASSWORD}"\n`);
  stack.state.tokens.push(...Object.values(values));
  const imported = await stack.tool('import_env_file', { path: env, prefix: 'shop', project: 'Shop' });
  check(kind, '.env imported, only names returned', imported.stored.STRIPE_SECRET_KEY === 'shop-stripe-secret-key'
    && imported.stored.DB_PASSWORD === 'shop-db-password' && imported.left_out.join() === 'PORT' && fs.existsSync(env));
  check(kind, 'the values are right', await digest(stack, 'shop-stripe-secret-key') === sha256(values.STRIPE_SECRET_KEY) && await digest(stack, 'shop-db-password') === sha256(values.DB_PASSWORD));

  const again = await stack.tool('import_env_file', { path: env, prefix: 'shop' });
  check(kind, 'a second time changes nothing', Object.keys(again.stored).length === 0 && Object.keys(again.failed).length === 2);

  await stack.tool('generate_secret', { name: 'jwt', kind: 'base64url', length: 48 });
  const { stdout: size } = await stack.tool('run_with_secrets', { argv: ['/bin/sh', '-c', 'printf %s "$KEY" | /usr/bin/wc -c'], env: { KEY: 'jwt' } });
  check(kind, 'random value created', Number(size) === 64);

  // A command that creates a key.
  const made = path.join(work, 'answer.json');
  const [first, second] = [alnum(40), alnum(40)];
  stack.state.tokens.push(first, second);
  fs.writeFileSync(made, JSON.stringify({ id: 7, credentials: [{ secret: first }], other: second }));
  const kept = await stack.tool('run_with_secrets', { argv: ['/bin/cat', made], store_output: { secrets: { 'new-key': 'credentials.0.secret', 'new-other': 'other' }, project: 'Shop' } });
  check(kind, 'output goes into the vault, not to the agent', kept.stdout === '' && kept.stored.join() === 'new-key,new-other'
    && await digest(stack, 'new-key') === sha256(first) && await digest(stack, 'new-other') === sha256(second));
  const whole = await stack.tool('run_with_secrets', { argv: ['/bin/cat', made], store_output: { secrets: { whole: 'wrong.place' } } });
  check(kind, 'nothing is lost if the place is wrong', whole.stored.join() === 'whole' && whole.fields.includes('credentials.0.secret'));
  const part = await stack.tool('run_with_secrets', { argv: ['/bin/sh', '-c', 'cat "$OUTPUT"'], env: { OUTPUT: 'whole' }, as_files: ['OUTPUT'], store_output: { secrets: { part: 'credentials.0.secret' } } });
  check(kind, 'and can be taken apart later', part.stored.join() === 'part' && await digest(stack, 'part') === sha256(first));
  const failed = await stack.tool('run_with_secrets', { argv: ['/bin/sh', '-c', `cat ${made}; exit 3`], store_output: { secrets: { never: '' } } });
  check(kind, 'a failed command stores and shows nothing', failed.exit_code === 3 && failed.stdout === '' && failed.stored.length === 0);

  // The user downloaded the key in a browser that Keyferry cannot see.
  fs.writeFileSync(stack.env.KEYFERRY_TEST_OPEN, '#!/bin/sh\nexit 0\n', { mode: 0o700 });
  execFileSync(stack.binary, ['raw-request'], { env: stack.env, input: JSON.stringify({ type: 'SetBrowser', browser: 'default' }) });
  const { request_id: id } = await stack.tool('request_secret', { name: 'apple', url: `https://${APPLE}/keys`, project: 'Shop' });
  const pem = `-----BEGIN ${'PRIVATE'} KEY-----\n${alnum(64)}\n-----END ${'PRIVATE'} KEY-----\n`;
  stack.state.tokens.push(pem.split('\n')[1]);
  const download = path.join(work, 'AuthKey_ABC123DEF4.p8');
  fs.writeFileSync(download, pem);
  await stack.tool('store_secret_file', { name: 'apple', path: download });
  const { secrets, request } = await waitFor(stack, id);
  const apple = secrets.find(({ name }) => name === 'apple');
  check(kind, 'a file finishes the open request', request.status === 'stored' && apple.project === 'Shop' && apple.note === 'Key ID: ABC123DEF4' && !fs.existsSync(download));
};

async function runScenario(name, tls, source) {
  try {
    const stack = await startStack(name, tls, source);
    stack.kind = name;
    let timer;
    const late = new Promise((_, reject) => { timer = setTimeout(() => reject(new Error('took too long')), 100_000 * PATIENCE); });
    await Promise.race([scenarios[name](stack), late]).finally(() => clearTimeout(timer));
    findLeaks(stack, name);
    if (name === 'turbo') {
      const exited = new Promise((resolve) => stack.daemon.once('exit', resolve));
      stack.daemon.kill('SIGTERM');
      await exited;
      execFileSync(stack.binary, ['uninstall', '--delete-data', '--no-launchd'], { env: stack.env, stdio: 'pipe' });
      check(name, 'uninstall deletes the vault and the program', !fs.existsSync(path.join(stack.base, 'vault.bin')) && !fs.existsSync(stack.binary));
    }
  } catch (error) {
    check(name, `aborted: ${error.message.trim().replaceAll('\n', ' | ')}`, false);
  }
}

let cleaning;
const cleanup = () => (cleaning ??= Promise.allSettled(cleanups.reverse().map(async (run) => run())));
for (const signal of ['SIGINT', 'SIGTERM']) process.on(signal, () => cleanup().then(() => process.exit(130)));

const work = fs.mkdtempSync('/private/tmp/kf-tls-');
cleanups.push(() => fs.rmSync(work, { recursive: true, force: true }));
try {
  const target = path.join(repo, 'target');
  execFileSync('cargo', ['build', '--quiet', '--features', 'testing', '--target-dir', target], { cwd: repo, stdio: 'inherit' });
  execFileSync('/usr/bin/openssl', ['req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '1', '-subj', '/CN=github.com',
    '-keyout', `${work}/key.pem`, '-out', `${work}/cert.pem`], { stdio: 'ignore' });
  const tls = { key: fs.readFileSync(`${work}/key.pem`), cert: fs.readFileSync(`${work}/cert.pem`) };
  const source = path.join(target, 'debug/keyferry');
  const only = process.argv.slice(2);
  const queue = Object.keys(scenarios).filter((name) => only.length === 0 || only.includes(name));
  await Promise.all(Array.from({ length: 5 }, async () => {
    for (let name = queue.shift(); name; name = queue.shift()) await runScenario(name, tls, source);
  }));
} catch (error) {
  failures += 1;
  console.error(`✗ ${error.message}`);
} finally {
  await cleanup();
}
console.log(failures ? `${failures} check(s) failed` : 'Everything is in order');
process.exit(failures ? 1 : 0);
