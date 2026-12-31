// One computer, used the way a person would.
// Build first: npm run tauri build -- --debug --no-bundle --config e2e/updates.json. Then: xvfb-run -a npm run e2e
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { computer, sleep, step } from './driver.mjs';

const { env, launch, quit, call, run, click, type, set, sees, shot, add, end } = computer(Number(process.env.PORT || 4455), { TIMEBOX_PROBLEM_SITE: 'http://127.0.0.1:4470' });
const claude = path.join(env.XDG_CONFIG_HOME, 'Claude');
fs.mkdirSync(claude, { recursive: true });
fs.writeFileSync(path.join(env.XDG_CONFIG_HOME, 'user-dirs.dirs'), `XDG_DOWNLOAD_DIR="${env.XDG_DATA_HOME}"\n`);
// Stands in for the update server, at the address in updates.json.
let newest;
const updates = http.createServer((_, res) => {
  res.writeHead(newest ? 200 : 404).end(newest && JSON.stringify({ version: newest, platforms: { 'linux-x86_64': { url: 'http://127.0.0.1:4456/none', signature: '' } } }));
}).listen(4456, '127.0.0.1');
// Stands in for Turtlebox, which is told what fails.
const told = [];
const problems = http.createServer(async (req, res) => {
  let body = '';
  for await (const part of req) body += part;
  told.push({ to: req.url, ...JSON.parse(body) });
  res.writeHead(202).end('{}');
}).listen(4470, '127.0.0.1');
const code = path.join(env.HOME, '.claude.json');
fs.writeFileSync(code, '{"theirs":[1,2.5],"mcpServers":{"other":{"command":"x"}}}', { mode: 0o600 });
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

try {
  await launch();
  await step('starts empty, with nothing connected and nothing about services in the way', async () => {
    await sees('#list', 'Nothing needs you right now');
    await sees('#nav', 'Where it came from', true);
    await sees('#nav', 'Connect Gmail', !process.env.TIMEBOX_GOOGLE_CLIENT_ID);
    await sees('#nav', 'Handed off', true);
  });
  await step('says once that failures are sent', async () => {
    await sees('#news', 'sends Turtlebox a short code');
    if (process.env.SHOTS) await sleep(2000); // Its first picture can come before the letters.
    await shot('problems');
    await click('OK');
    await sees('#shell', 'sends Turtlebox a short code', true);
  });
  await step('adds tasks by hand', async () => {
    await add('Book the dentist');
    await add('Order printer ink');
    await add('Pay rent');
    assert.equal(await run(`return document.activeElement.getAttribute('aria-label') + document.activeElement.value`), 'Add a task');
    await shot('add');
  });
  await step('sets a due date, a repeat and a star', async () => {
    await click('Pay rent');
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
  await step('adds a task that is due, and stars it in the list', async () => {
    await click('Add a task');
    await click('Today');
    await add('Water the plants');
    await sees('.row.fresh', 'Today');
    await add('Buy soil');
    await sees('.row.fresh', 'Today', true);
    await click('Star Buy soil');
    await sees('.row.fresh:has([aria-pressed=true])', 'Buy soil');
    for (const t of ['Water the plants', 'Buy soil']) {
      await click(`Mark ${t} done`);
      await sees('#list', t, true);
    }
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
    } else await sees('#conns', "can't connect to Gmail yet");
    await sees('#conns', 'This build of TimeBox does not include it');
    await click('For you');
    await click('Fix the gate');
    await sees('#right', 'Draft a reply', true);
  });
  await step('Claude asks something, gets the answer and finishes the task', async () => {
    await click('Connections');
    await click('Turn on in Claude Desktop');
    await sees('#conns', 'Quit Claude Desktop and open it again');
    await click('Turn on in Claude Code');
    await sees('#conns', 'Start a new session in Claude Code');
    const all = JSON.parse(fs.readFileSync(code));
    assert.deepEqual([all.theirs, Object.keys(all.mcpServers), all.mcpServers.timebox.args], [[1, 2.5], ['other', 'timebox'], ['--mcp']]);
    assert.equal(fs.statSync(code).mode & 0o777, 0o600);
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
    await sees('#conns', 'Remind me when a task is due');
    const on = await run(`return [...document.querySelectorAll('.svc')].find((l) => l.innerText.includes('Remind me')).querySelector('input').checked`);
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
    const said = () => told.find((t) => t.code === 'install_update.other');
    for (let n = 0; n < 100 && !said(); n++) await sleep(50);
    // Nothing else goes with it.
    assert.deepEqual({ ...said(), version: '' }, { to: '/v1/problem', app: 'timebox', version: '', os: 'linux', code: 'install_update.other' });
    assert.match(fs.readFileSync(path.join(env.HOME, 'studio.turtlebox.timebox/logs/timebox.log'), 'utf8'), /install_update\.other: The update did not install/);
    await click('Later');
    await sees('#shell', '9.9.9', true);
    await click('For you');
    await click('Fix the gate');
  });
  await step('fits a phone-sized window', async () => {
    /** Opens the menu and waits until it has slid in. */
    const openMenu = async () => {
      await click('Lists and connections');
      for (let n = 0; n < 100 && (await run(`return document.querySelector('#nav').getBoundingClientRect().left !== 0 || !document.querySelector('.scrim')`)); n++) await sleep(50);
    };
    await call('POST', `/window/rect`, { width: 400, height: 800 });
    await click('Back to the list');
    await sees('#left h1', 'For you');
    await shot('phone-list');
    await click('Add a task');
    await shot('phone-add');
    await click('Fix the gate');
    await shot('phone-task');
    const wide = await run('return document.documentElement.scrollWidth - innerWidth');
    assert.ok(wide <= 0, `the page is ${wide}px too wide`);
    await click('Back to the list');
    await openMenu();
    await shot('phone-menu');
    const [close, menu] = await run(`return ['#nav .btn', '#nav'].map((s) => document.querySelector(s).getBoundingClientRect().left)`);
    assert.ok(menu === 0 && close < 30, `the menu is not on the left: ${menu}, ${close}`);
    await click('Close the menu');
    await openMenu();
    await click('Home');
    await sees('#left h1', 'Home');
  });
  await step('exports every task to a file', async () => {
    await call('POST', `/window/rect`, { width: 1300, height: 860 });
    await click('Connections');
    await sees('#conns', '14 days left in your free trial');
    await click('Export my tasks');
    await sees('#conns', 'Saved in your Downloads folder');
    const file = fs.readdirSync(env.XDG_DATA_HOME).find((f) => f.endsWith('.csv'));
    const table = fs.readFileSync(path.join(env.XDG_DATA_HOME, file), 'utf8');
    assert.match(table, /"Fix the gate".*The left hinge is the broken one/s);
    await shot('trial');
  });
  await step('after 14 days it is view only', async () => {
    await quit();
    const kept = path.join(env.XDG_DATA_HOME, 'studio.turtlebox.timebox', 'test-keychain', 'trial start');
    fs.writeFileSync(kept, String(Number(fs.readFileSync(kept)) - 14 * 864e5));
    await launch();
    await sees('#nav', 'Trial ended');
    await sees('#left', 'Your 14-day trial has ended');
    await assert.rejects(asClaude('add_task', { title: 'One more' }), /trial has ended/);
    await click('Fix the gate');
    await sees('.talk', 'The left hinge is the broken one');
    assert.equal(await run(`return document.querySelectorAll('#right :is(button,input,select,textarea):not(:disabled):not(#back)').length`), 0);
    await run(`document.querySelector('.tick').click()`);
    await sees('#toast', 'Marked done', true);
    await sees('#list', 'Fix the gate');
    await shot('view-only');
    await click('Connections');
    await sees('#conns', 'TimeBox is view only');
    await shot('trial-ended');
  });
  await quit();
  console.log('All passed');
} catch (e) {
  await shot('failed').catch(() => {});
  throw e;
} finally {
  end();
  updates.close();
  problems.close();
}
