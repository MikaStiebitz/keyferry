#!/usr/bin/env node
// End-to-end test: real Chrome, real daemon, real MCP client, fake websites.
// Never contacts a real service and never touches the normal Chrome profile.
import { execFileSync, spawn } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import fs from 'node:fs';
import https from 'node:https';
import path from 'node:path';
import readline from 'node:readline';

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
async function until(what, probe, ms = 12_000) {
  const end = Date.now() + ms;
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
    if (pathname === '/keys') html(DASHBOARD);
    else if (pathname === '/tokens') html(LIST);
    else if (pathname === '/wiped') { state.wiped = true; res.end(); }
    else if (pathname === '/tokens/new') html(TOKENS);
    else if (pathname === '/form') { state.form = JSON.parse(Buffer.concat(chunks)); state.forms = (state.forms ?? 0) + 1; res.end(); }
    else if (pathname === '/key') json(state.key);
    else if (pathname === '/ready') { state.ready = true; res.end(); }
    else if (pathname === '/pasted') { state.pasted = req.url.endsWith('true'); res.end(); }
    else if (pathname === '/download') res.writeHead(200, { 'content-type': 'application/octet-stream', 'content-disposition': `attachment; filename="${state.file.name}"` }).end(state.file.data);
    else if (pathname === '/settings/personal-access-tokens/new') { state.urls.push(req.url); html(pages[kind].form); }
    else if (pathname === '/settings/personal-access-tokens' && req.method === 'POST') html(pages[kind].created(mint()));
    else if (pathname === '/mint') res.end(mint());
    else if (pathname === '/stored') res.writeHead(state.stored ? 200 : 202).end();
    else if (pathname === '/go') res.writeHead(state.go ? 200 : 202).end();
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
    await Promise.all(children.map((c) => c.exitCode ?? c.signalCode ?? new Promise((r) => { c.once('exit', r); setTimeout(() => { c.kill('SIGKILL'); r(); }, 5000); })));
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
  for (const entry of fs.readdirSync(stack.base, { recursive: true, withFileTypes: true })) {
    if (!entry.isFile()) continue;
    const file = path.join(entry.parentPath, entry.name);
    try { scan(path.relative(stack.base, file), fs.readFileSync(file)); files += 1; } catch (e) { if (e.code !== 'ENOENT') throw e; }
  }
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
    const pids = execFileSync('/usr/bin/pgrep', ['-P', String(stack.daemon.pid)], { encoding: 'utf8' }).trim().split('\n');
    pids.forEach((pid) => process.kill(Number(pid), 'SIGTERM'));
    const { request: ended } = await waitFor(stack, id);
    check('quit', 'quitting Chrome cancels the request', ended.status === 'cancelled');
  },
};

// Clicks a button of the panel like a mouse does. Scripts cannot do that, not even ours.
async function clickPanel(stack, label, copyFirst, tab) {
  const [port] = fs.readFileSync(path.join(stack.profile ?? path.join(stack.base, 'chrome-profile'), 'DevToolsActivePort'), 'utf8').split('\n');
  const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
  const page = targets.find(({ id, type, url }) => type === 'page' && (!tab || id === tab) && url.startsWith('https://') && !url.endsWith('?mine'));
  const socket = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });
  const replies = new Map();
  let id = 0;
  socket.onmessage = ({ data }) => { const reply = JSON.parse(data); replies.get(reply.id)?.(reply.result); };
  const call = (method, params = {}) => new Promise((resolve) => { replies.set(++id, resolve); socket.send(JSON.stringify({ id, method, params })); });
  const text = (node) => (node.nodeValue ?? '') + (node.children ?? []).map(text).join('');
  const find = (node, inside) => {
    if (inside && node.nodeName === 'BUTTON' && text(node) === label) return node;
    for (const root of node.shadowRoots ?? []) { const hit = find(root, inside || root.shadowRootType === 'closed'); if (hit) return hit; }
    for (const child of node.children ?? []) { const hit = find(child, inside); if (hit) return hit; }
    return null;
  };
  try {
    if (tab) await call('Page.bringToFront');
    if (copyFirst) {
      const { result } = await call('Runtime.evaluate', { expression: 'copyKey()', userGesture: true });
      if (!result.value) throw new Error('the page could not copy');
    }
    // It may be in the document before it is drawn.
    const quad = await until(`button "${label}"`, async () => {
      const button = find((await call('DOM.getDocument', { depth: -1, pierce: true })).root, false);
      return button && (await call('DOM.getContentQuads', { nodeId: button.nodeId }))?.quads?.[0];
    });
    const point = { x: (quad[0] + quad[4]) / 2, y: (quad[1] + quad[5]) / 2, button: 'left', clickCount: 1 };
    await call('Input.dispatchMouseEvent', { type: 'mousePressed', ...point });
    await call('Input.dispatchMouseEvent', { type: 'mouseReleased', ...point });
  } finally { socket.close(); }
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

// The Chrome that the user browses with. The test starts one of its own, in a
// home folder of its own, and adds the extension like the user does.
async function everydayChrome(stack) {
  const bridge = (request) => JSON.parse(execFileSync(stack.binary, ['raw-request'], { env: stack.env, input: JSON.stringify(request) }));
  const profile = path.join(stack.base, 'home/Library/Application Support/Google/Chrome');
  const opener = path.join(stack.base, 'open');
  fs.writeFileSync(opener, `#!/bin/sh\nfor page; do :; done\nport=$(/usr/bin/head -1 '${profile}/DevToolsActivePort') || exit 1\nexec /usr/bin/curl -sf -o /dev/null -X PUT "http://127.0.0.1:$port/json/new?$page"\n`, { mode: 0o700 });
  stack.profile = profile;
  const on = bridge({ type: 'SetBrowser', browser: 'chrome' });
  check(stack.kind, 'waits for the extension', on.browser === 'chrome' && !on.connected && fs.existsSync(path.join(on.extension, 'manifest.json')));

  const chrome = spawn('/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', [
    `--user-data-dir=${profile}`, '--no-first-run', '--no-default-browser-check', '--remote-debugging-pipe',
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
  const call = (method, params = {}) => new Promise((resolve, reject) => {
    const id = ++next;
    waiting.set(id, ({ result, error }) => (error ? reject(new Error(`${method}: ${error.message}`)) : resolve(result)));
    chrome.stdio[3].write(`${JSON.stringify({ id, method, params })}\0`);
  });
  const downloads = path.join(stack.base, 'home/Downloads');
  fs.mkdirSync(downloads, { recursive: true });
  await call('Browser.setDownloadBehavior', { behavior: 'allow', downloadPath: downloads });
  await call('Extensions.loadUnpacked', { path: fs.realpathSync(on.extension) });
  await until('extension says hello', () => bridge({ type: 'Browser' }).connected);
  const pages = async () => (await call('Target.getTargets')).targetInfos.filter(({ type }) => type === 'page');
  return { chrome, call, pages, downloads, bridge };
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
  await until('default browser', () => opened().length === 2, 20_000);
  check(kind, 'without the extension the default browser opens', opened()[1] === `https://${SHOP}/keys` && !bridge({ type: 'Browser' }).connected);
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
  const [first] = await pages();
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
  const [page] = await pages();
  await call('Extensions.loadUnpacked', { path: fs.realpathSync(path.join(stack.base, 'extension')) });
  await sleep(4000);
  await clickPanel(stack, 'Save copied key', true, page.targetId);
  const listed = await waitFor(stack, id);
  check(kind, 'the open page can still save the key', listed.request.status === 'stored');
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

async function runScenario(name, tls, source) {
  try {
    const stack = await startStack(name, tls, source);
    stack.kind = name;
    await scenarios[name](stack);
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
  await Promise.all(Array.from({ length: 3 }, async () => {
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
