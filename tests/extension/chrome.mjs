// A Chrome without a window and with an empty profile of its own, for tests that
// need a real page. Contacts nothing.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const extension = path.resolve(import.meta.dirname, '../../extension');
const script = (name) => fs.readFileSync(path.join(extension, name), 'utf8');

export async function openChrome() {
  const profile = fs.mkdtempSync('/private/tmp/kf-form-');
  const chrome = spawn('/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', [
    `--user-data-dir=${profile}`, '--headless=new', '--no-first-run', '--no-default-browser-check',
    '--remote-debugging-pipe', '--host-resolver-rules=MAP * ~NOTFOUND', 'about:blank',
  ], { stdio: ['ignore', 'ignore', 'ignore', 'pipe', 'pipe'] });
  const waiting = new Map();
  let buffer = '';
  let next = 0;
  chrome.stdio[4].on('data', (data) => {
    buffer += data;
    for (let end = buffer.indexOf('\0'); end >= 0; end = buffer.indexOf('\0')) {
      const message = JSON.parse(buffer.slice(0, end));
      buffer = buffer.slice(end + 1);
      waiting.get(message.id)?.(message);
      waiting.delete(message.id);
    }
  });
  const call = (method, params = {}, sessionId) => new Promise((resolve, reject) => {
    const id = ++next;
    waiting.set(id, ({ result, error }) => (error ? reject(new Error(`${method}: ${error.message}`)) : resolve(result)));
    chrome.stdio[3].write(`${JSON.stringify({ id, method, params, sessionId })}\0`);
  });

  // A page with this content. `run` evaluates code in it, `click` is a real click.
  async function page(html, scripts = ['dom.js', 'form.js']) {
    const { targetId } = await call('Target.createTarget', { url: 'about:blank' });
    const { sessionId } = await call('Target.attachToTarget', { targetId, flatten: true });
    const send = (method, params) => call(method, params, sessionId);
    const run = async (code) => {
      const { result, exceptionDetails } = await send('Runtime.evaluate', { expression: `(async () => { ${code} })()`, awaitPromise: true, returnByValue: true });
      if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
      return result.value;
    };
    const { frameTree } = await send('Page.getFrameTree');
    await send('Page.setDocumentContent', { frameId: frameTree.frame.id, html });
    for (const name of scripts) await send('Runtime.evaluate', { expression: script(name) });
    const click = async (selector) => {
      const [x, y] = await run(`const box = document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect(); return [box.x + box.width / 2, box.y + box.height / 2];`);
      for (const type of ['mousePressed', 'mouseReleased']) await send('Input.dispatchMouseEvent', { type, x, y, button: 'left', clickCount: 1 });
    };
    return { run, click, send };
  }

  async function close() {
    const gone = new Promise((resolve) => chrome.once('exit', resolve));
    await call('Browser.close').catch(() => {});
    await gone;
    fs.rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
  }
  return { page, close };
}
