#!/usr/bin/env node
// End-to-end test: real Chrome, real daemon, real MCP client, fake github.com.
// Never contacts GitHub and never touches the normal Chrome profile.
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
    if (Date.now() > end) throw new Error(`Zeit abgelaufen: ${what}`);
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
  <p>Tokens beginnen mit github_pat_ und werden nur einmal gezeigt.</p>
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

async function fakeGithub(kind, tls) {
  const state = { tokens: [], reports: {}, urls: [], stored: false, go: false };
  const mint = () => { const token = newToken(); state.tokens.push(token); return token; };
  const server = https.createServer(tls, async (req, res) => {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const { pathname } = new URL(req.url, 'https://github.com');
    const html = (body) => res.writeHead(200, { 'content-type': 'text/html; charset=utf-8', 'cache-control': 'no-store' }).end(body);
    if (pathname === '/settings/personal-access-tokens/new') { state.urls.push(req.url); html(pages[kind].form); }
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
    KEYFERRY_TEST_CHROME_ARGS: JSON.stringify([
      '--headless=new',
      '--ignore-certificate-errors',
      `--host-resolver-rules=MAP github.com:443 127.0.0.1:${github.port}, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1`,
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
  await until('Daemon-Socket', () => fs.existsSync(path.join(base, 'daemon.sock')));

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
  return { ...github, base, env, binary, daemon, tool, logs: () => transcript + daemonLog };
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
  scan('MCP-Transkript/Daemon-Ausgabe', Buffer.from(stack.logs()));
  let files = 0;
  for (const entry of fs.readdirSync(stack.base, { recursive: true, withFileTypes: true })) {
    if (!entry.isFile()) continue;
    const file = path.join(entry.parentPath, entry.name);
    try { scan(path.relative(stack.base, file), fs.readFileSync(file)); files += 1; } catch (e) { if (e.code !== 'ENOENT') throw e; }
  }
  check(scenario, `kein Token im Klartext (${files} Dateien, Transkript, Logs)${hits.length ? `: ${hits.join(', ')}` : ''}`, hits.length === 0);
}
const clean = (stack, step) => {
  const dom = stack.state.reports[step];
  return dom !== undefined && !stack.state.tokens.some((token) => dom.includes(token));
};

// --- scenarios -------------------------------------------------------------

async function captured(kind, stack) {
  const { request_id: id, status } = await request(stack, 'e2e-token');
  check(kind, 'Anfrage läuft', status === 'pending');
  const listed = await until('Token gespeichert', async () => {
    const reply = await waitFor(stack, id);
    return reply.request?.status !== 'pending' && reply;
  }, 20_000);
  check(kind, 'Token gespeichert', listed.request.status === 'stored' && listed.secrets.length === 1 && listed.secrets[0].name === 'e2e-token');
  stack.state.stored = true;

  const url = new URL(stack.state.urls[0], 'https://github.com');
  check(kind, 'Formular richtig vorausgefüllt', Object.entries({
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
  check(kind, 'Befehl erhält den echten Wert', digest.exit_code === 0 && digest.stdout.startsWith(sha256(token)));
  check(kind, 'Ausgabe geschwärzt', plain.stdout.trim() === '[keyferry:e2e-token]' && [encoded, basic].every((r) => r.stdout.includes('[keyferry:e2e-token]')));
}

const scenarios = {
  async load(stack) {
    await captured('load', stack);
    await until('zweiter Token', () => stack.state.reports.second);
    check('load', 'Seite zeigt den Token nie', ['inline', 'load', 'stored'].every((step) => {
      const dom = stack.state.reports[step];
      return dom !== undefined && !dom.includes(stack.state.tokens[0]);
    }));
    check('load', 'Hilfetext bleibt unverändert', stack.state.reports.stored.includes('beginnen mit github_pat_ und'));
    check('load', 'fremder zweiter Token bleibt sichtbar', stack.state.reports.second.includes(stack.state.tokens[1]));
    const { secrets } = await stack.tool('list_secrets');
    check('load', 'fremder zweiter Token wird nicht gespeichert', secrets.length === 1);
    stack.state.tokens.pop(); // the page itself showed it; only the first one is ours
  },
  async turbo(stack) {
    await captured('turbo', stack);
    await until('Bericht', () => stack.state.reports.later);
    check('turbo', 'Seite zeigt den Token nie', clean(stack, 'swap') && clean(stack, 'later'));
  },
  async refused(stack) {
    const { request_id: id } = await request(stack, 'e2e-token');
    await until('Formular', () => stack.state.reports.ready);
    fs.chmodSync(stack.base, 0o500); // the vault can no longer be replaced
    stack.state.go = true;
    await until('Bericht', () => stack.state.reports.later);
    check('refused', 'Token bleibt bei Speicherfehler verdeckt', clean(stack, 'inline') && clean(stack, 'later'));
    fs.chmodSync(stack.base, 0o700);
    const { secrets } = await stack.tool('list_secrets');
    const open = JSON.parse(execFileSync(stack.binary, ['raw-request'], {
      env: stack.env, input: JSON.stringify({ type: 'WaitRequest', request_id: id, timeout_secs: 1 }),
    }));
    check('refused', 'nichts gespeichert, Anfrage bleibt offen', secrets.length === 0 && open.status === 'pending');
  },
  async offline(stack) {
    const { request_id: id } = await request(stack, 'e2e-token');
    await until('Formular', () => stack.state.reports.ready);
    const socket = path.join(stack.base, 'daemon.sock');
    fs.renameSync(socket, `${socket}.off`);
    stack.state.go = true;
    await until('Bericht', () => stack.state.reports.later);
    check('offline', 'Token bleibt ohne Daemon verdeckt', clean(stack, 'inline') && clean(stack, 'later'));
    fs.renameSync(`${socket}.off`, socket);
    const { request: ended } = await until('spätes Speichern', async () => {
      const reply = await waitFor(stack, id);
      return reply.request?.status !== 'pending' && reply;
    });
    check('offline', 'nächster Versuch speichert den Token', ended.status === 'stored');
  },
  async quit(stack) {
    const { request_id: id } = await request(stack, 'e2e-token');
    await until('Formular', () => stack.state.reports.ready);
    const pids = execFileSync('/usr/bin/pgrep', ['-P', String(stack.daemon.pid)], { encoding: 'utf8' }).trim().split('\n');
    pids.forEach((pid) => process.kill(Number(pid), 'SIGTERM'));
    const { request: ended } = await waitFor(stack, id);
    check('quit', 'geschlossenes Chrome bricht die Anfrage ab', ended.status === 'cancelled');
  },
};

scenarios.closed = async (stack) => {
  const { request_id: id } = await request(stack, 'e2e-token');
  await until('Formular', () => stack.state.reports.ready);
  const { request: ended } = await waitFor(stack, id);
  check('closed', 'geschlossenes Fenster bricht die Anfrage ab', ended.status === 'cancelled');
};

async function runScenario(name, tls, source) {
  try {
    const stack = await startStack(name, tls, source);
    await scenarios[name](stack);
    findLeaks(stack, name);
    if (name === 'turbo') {
      const exited = new Promise((resolve) => stack.daemon.once('exit', resolve));
      stack.daemon.kill('SIGTERM');
      await exited;
      execFileSync(stack.binary, ['uninstall', '--delete-data', '--no-launchd'], { env: stack.env, stdio: 'pipe' });
      check(name, 'Deinstallation löscht Tresor und Programm', !fs.existsSync(path.join(stack.base, 'vault.bin')) && !fs.existsSync(stack.binary));
    }
  } catch (error) {
    check(name, `abgebrochen: ${error.message.trim().replaceAll('\n', ' | ')}`, false);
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
console.log(failures ? `${failures} Prüfung(en) fehlgeschlagen` : 'Alles in Ordnung');
process.exit(failures ? 1 : 0);
