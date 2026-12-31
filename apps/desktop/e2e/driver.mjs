// Drives the real app, with its real database in a throwaway folder, through WebKitWebDriver (Linux).
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const app = path.resolve('../../target/debug/timebox-desktop');
const shots = process.env.SHOTS;
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
export const step = async (name, f) => { await f(); console.log('ok  ', name); };

/** One computer with TimeBox on it. */
export function computer(port, more = {}) {
  const data = fs.mkdtempSync(path.join(os.tmpdir(), 'timebox-e2e-'));
  const env = { ...process.env, HOME: data, XDG_DATA_HOME: data, XDG_CONFIG_HOME: path.join(data, 'config'), TAURI_WEBVIEW_AUTOMATION: 'true', ...more };
  const driver = spawn('WebKitWebDriver', [`--port=${port}`], { env, stdio: 'inherit' });
  async function call(method, url, body) {
    const r = await fetch(`http://127.0.0.1:${port}${url}`, { method, body: body && JSON.stringify(body) });
    const { value } = await r.json();
    if (value?.error) throw new Error(`${value.error}: ${value.message}`);
    return value;
  }
  let at = '';
  async function launch() {
    for (let n = 0; ; n++) {
      try {
        const s = await call('POST', '/session', { capabilities: { alwaysMatch: { 'webkitgtk:browserOptions': { binary: app } } } });
        at = `/session/${s.sessionId}`;
        return;
      } catch (e) {
        if (n > 20) throw e;
        await sleep(250);
      }
    }
  }
  const quit = () => call('DELETE', at);
  const run = (script, ...args) => call('POST', `${at}/execute/sync`, { script, args });
  /** Waits for one visible element, by what a person would call it. */
  async function find(name, tag = 'button,a,input,select,textarea,summary') {
    for (let n = 0; n < 40; n++) {
      const el = await run(
        `const [name, tag] = arguments;
         const said = (e) => (e.getAttribute('aria-label') || e.labels?.[0]?.innerText || e.innerText || e.placeholder || '').trim();
         const all = [...document.querySelectorAll(tag)].filter((e) => e.getClientRects().length);
         return all.find((e) => said(e) === name) || all.find((e) => said(e).startsWith(name)) || null`, name, tag);
      if (el) return Object.values(el)[0];
      await sleep(50);
    }
    throw new Error(`"${name}" never appeared. On screen:\n${await run('return document.body.innerText')}`);
  }
  /** The driver itself scrolls only to what is outside the window, not to what a panel hides. */
  async function click(name, tag) {
    const id = await find(name, tag);
    await run(`arguments[0].scrollIntoViewIfNeeded?.() ?? arguments[0].scrollIntoView({ block: 'nearest' })`, { 'element-6066-11e4-a52e-4f735466cecf': id });
    await call('POST', `${at}/element/${id}/click`, {});
  }
  const type = async (name, text) => call('POST', `${at}/element/${await find(name, 'input,textarea')}/value`, { text: text.replace('\n', '\uE007') });
  /** Date, time and select boxes, whose own pop-ups a driver can't use. */
  const set = async (name, value) => {
    await run(`arguments[0].value = arguments[1]; arguments[0].dispatchEvent(new Event('change', { bubbles: true }))`,
      { 'element-6066-11e4-a52e-4f735466cecf': await find(name) }, value);
  };
  async function sees(where, text, not = false, seconds = 4) {
    let now = '';
    for (let n = 0; n < seconds * 20; n++) {
      now = await run(`return document.querySelector(arguments[0])?.innerText ?? ''`, where);
      if (now.includes(text) !== not) return;
      await sleep(50);
    }
    assert.fail(`${where} ${not ? 'still shows' : 'does not show'} "${text}":\n${now}`);
  }
  async function shot(name) {
    if (!shots) return;
    await sleep(300);
    fs.writeFileSync(path.join(shots, `${name}.png`), Buffer.from(await call('GET', `${at}/screenshot`), 'base64'));
  }
  /** Adds a task by hand. */
  async function add(title) {
    await type('Add a task', `${title}\n`);
    await sees('.row.fresh', title);
  }
  function end() {
    driver.kill();
    try {
      fs.rmSync(data, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
    } catch (e) {
      // WebKit can still be writing its cache there. It is in the folder for temporary files.
      console.log('left behind:', e.message);
    }
  }
  return { env, launch, quit, call: (method, url, b) => call(method, `${at}${url}`, b), run, click, type, set, sees, shot, add, end };
}
