// Drives the real app, with its real database in a throwaway folder, through WebKitWebDriver (Linux).
// Build first: npm run tauri build -- --debug --no-bundle --config e2e/updates.json. Then: xvfb-run -a npm run e2e
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';

const app = path.resolve('../../target/debug/timebox-desktop');
const data = fs.mkdtempSync(path.join(os.tmpdir(), 'timebox-e2e-'));
const shots = process.env.SHOTS;
const PORT = Number(process.env.PORT || 4455);
const env = { ...process.env, XDG_DATA_HOME: data, XDG_CONFIG_HOME: path.join(data, 'config'), TAURI_WEBVIEW_AUTOMATION: 'true' };
const claude = path.join(env.XDG_CONFIG_HOME, 'Claude');
fs.mkdirSync(claude, { recursive: true });
const driver = spawn('WebKitWebDriver', [`--port=${PORT}`], {
  env, stdio: 'inherit',
});
// Stands in for the update server, at the address in updates.json.
let newest;
const updates = http.createServer((_, res) => {
  res.writeHead(newest ? 200 : 404).end(newest && JSON.stringify({ version: newest, platforms: { 'linux-x86_64': { url: 'http://127.0.0.1:4456/none', signature: '' } } }));
}).listen(4456, '127.0.0.1');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function call(method, url, body) {
  const r = await fetch(`http://127.0.0.1:${PORT}${url}`, { method, body: body && JSON.stringify(body) });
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
const click = async (name) => call('POST', `${at}/element/${await find(name)}/click`, {});
const type = async (name, text) => call('POST', `${at}/element/${await find(name, 'input,textarea')}/value`, { text: text.replace('\n', '\uE007') });
/** Date, time and select boxes, whose own pop-ups a driver can't use. */
const set = async (name, value) => {
  await run(`arguments[0].value = arguments[1]; arguments[0].dispatchEvent(new Event('change', { bubbles: true }))`,
    { 'element-6066-11e4-a52e-4f735466cecf': await find(name) }, value);
};
async function sees(where, text, not = false) {
  let now = '';
  for (let n = 0; n < 80; n++) {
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
async function add(title) {
  await click('Add a task');
  await type('New task', `${title}\n`);
  await sees('.row.on', title);
}
/** Asks the connector one thing, started the way Claude's settings say. */
async function asClaude(name, args) {
  const { command, args: flags } = JSON.parse(fs.readFileSync(path.join(claude, 'claude_desktop_config.json'))).mcpServers.timebox;
  const p = spawn(command, flags, { env, stdio: ['pipe', 'pipe', 'inherit'] });
  p.stdin.end(`${JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } })}\n`);
  let out = '';
  for await (const d of p.stdout) out += d;
  const { result } = JSON.parse(out);
  assert.ok(!result.isError, result.content[0].text);
  return JSON.parse(result.content[0].text);
}
const step = async (name, f) => { await f(); console.log('ok  ', name); };

try {
  await launch();
  await step('starts empty, with nothing connected and nothing about services in the way', async () => {
    await sees('#list', 'Nothing needs you right now');
    await sees('#nav', 'Where it came from', true);
    await sees('#nav', 'Connect Gmail', !process.env.TIMEBOX_GOOGLE_CLIENT_ID);
    await sees('#nav', 'Handed off', true);
  });
  await step('adds tasks by hand', async () => {
    await add('Book the dentist');
    await add('Order printer ink');
    await add('Pay rent');
  });
  await step('sets a due date, a repeat and a star', async () => {
    await click('Due tomorrow');
    await sees('.row.on', 'Tomorrow');
    await set('Repeat', 'monthly');
    await click('Important');
    await sees('#list', 'Do first');
  });
  await step('puts a task on a list', async () => {
    await click('New list');
    await type('List name', 'Home\n');
    await sees('#left h1', 'Home');
    await add('Fix the gate');
    await sees('#list', 'Book the dentist', true);
    await click('For you');
    await sees('#list', 'Fix the gate');
  });
  await step('adds steps and ticks one off', async () => {
    await click('Fix the gate');
    await type('New step', 'Buy hinges\n');
    await type('New step', 'Sand the frame\n');
    await click('Buy hinges');
    await sees('.row.on', '1 of 2 steps');
  });
  await step('keeps notes as history', async () => {
    await type('Note', 'The left hinge is the broken one\n');
    await sees('.talk', 'The left hinge is the broken one');
    await shot('desktop');
  });
  await step('a finished repeating task comes back, and undo takes it back', async () => {
    await click('Mark Pay rent done');
    await sees('#toast', 'Marked done');
    await click('Done');
    await sees('#list', 'Pay rent');
    await click('For you');
    await sees('#list', 'Pay rent');
    await click('Undo');
    await click('Done');
    await sees('#list', 'Nothing finished yet');
    await click('For you');
  });
  await step('snoozes', async () => {
    await click('Order printer ink');
    await click('Snooze');
    await click('Until tomorrow');
    await sees('#list', 'Order printer ink', true);
    await click('Snoozed');
    await sees('#list', 'Order printer ink');
    await click('For you');
  });
  await step('renames and deletes', async () => {
    await click('Book the dentist');
    await type('Title', ' for May\n');
    await sees('#list', 'Book the dentist for May');
    await click('Delete task');
    await click('Delete');
    await sees('#list', 'Book the dentist', true);
  });
  await step('searches', async () => {
    await click('Search tasks');
    await type('Search tasks', 'rent');
    await sees('#list', 'Fix the gate', true);
    await sees('#list', 'Pay rent');
  });
  await step('everything is still there after a restart', async () => {
    await quit();
    await launch();
    await sees('#nav', 'Home');
    await click('Fix the gate');
    await sees('.row.on', '1 of 2 steps');
    await sees('.talk', 'The left hinge is the broken one');
  });
  await step('offers Gmail sign-in only when this build can do it, and it can be cancelled', async () => {
    await click('Connections');
    await sees('#conns', 'Emails you star become tasks');
    await shot('connections');
    if (process.env.TIMEBOX_GOOGLE_CLIENT_ID) {
      await click('Sign in with Google');
      await sees('#conns', 'Waiting for Google');
      await click('Cancel');
      await sees('#conns', 'Waiting for Google', true);
      await sees('#conns', 'Sign in with Google');
    } else await sees('#conns', "can't sign in to Google yet");
    await sees('#conns', 'This build of TimeBox does not include it');
    await click('For you');
    await click('Fix the gate');
    await sees('#right', 'Draft a reply', true);
  });
  await step('Claude asks something, gets the answer and finishes the task', async () => {
    await click('Connections');
    await click('Turn on in Claude Desktop');
    await sees('#conns', 'Restart Claude');
    await shot('claude');
    await click('For you');
    const { id } = await asClaude('add_task', { title: 'Pick a colour for the site', ask: 'Blue or green?', options: ['Blue', 'Green'], project: 'Website' });
    await sees('#list', 'Pick a colour for the site');
    await click('Pick a colour for the site');
    await sees('.need', 'Blue or green?');
    await shot('asked');
    await click('Green');
    await sees('.talk', 'gets your answer the next time');
    const { tasks } = await asClaude('read_replies', {});
    assert.equal(tasks[0].replies[0].text, 'Green');
    await asClaude('update_task', { id, note: 'The site is green now', done: true });
    await click('Done');
    await sees('#list', 'Pick a colour for the site');
    await click('Pick a colour for the site');
    await sees('.talk', 'The site is green now');
    await click('For you');
  });
  await step('remembers that reminders are off', async () => {
    await click('Connections');
    await click('Remind me when a task is due');
    await click('For you');
    await click('Connections');
    const on = await run(`return document.querySelector('.svc input').checked`);
    assert.equal(on, false);
  });
  await step('finds an update, offers it, and says so when it does not install', async () => {
    await click('Connections');
    await click('Check for updates');
    await sees('#conns', 'This is the newest version');
    newest = '9.9.9';
    await click('Check for updates');
    await sees('#news', 'TimeBox 9.9.9 is available');
    await shot('update');
    await click('Install and restart');
    await sees('#news', 'The update did not install');
    await click('Later');
    await sees('#shell', '9.9.9', true);
    await click('For you');
    await click('Fix the gate');
  });
  await step('fits a phone-sized window', async () => {
    await call('POST', `${at}/window/rect`, { width: 400, height: 800 });
    await click('Back to the list');
    await sees('#left h1', 'For you');
    await shot('phone-list');
    await click('Fix the gate');
    await shot('phone-task');
    const wide = await run('return document.documentElement.scrollWidth - innerWidth');
    assert.ok(wide <= 0, `the page is ${wide}px too wide`);
    await click('Back to the list');
    await click('Lists and connections');
    await click('Home');
    await sees('#left h1', 'Home');
  });
  await quit();
  console.log('All passed');
} catch (e) {
  await shot('failed').catch(() => {});
  throw e;
} finally {
  driver.kill();
  updates.close();
  fs.rmSync(data, { recursive: true, force: true });
}
