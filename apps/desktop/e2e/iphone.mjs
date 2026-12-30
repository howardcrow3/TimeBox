// Adds tasks on a simulated iPhone with its keyboard on screen, through Appium.
// Run: UDID=<simulator> node e2e/iphone.mjs   (Appium running on port 4723, TimeBox installed)
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';

async function call(method, url, body) {
  const r = await fetch(`http://127.0.0.1:4723${url}`, { method, headers: { 'content-type': 'application/json' }, body: body && JSON.stringify(body) });
  const { value } = await r.json();
  if (value?.error) throw new Error(`${value.error}: ${value.message}`);
  return value;
}
const { sessionId } = await call('POST', '/session', {
  capabilities: {
    alwaysMatch: {
      platformName: 'iOS', 'appium:automationName': 'XCUITest', 'appium:udid': process.env.UDID, 'appium:bundleId': 'studio.turtlebox.timebox',
      'appium:forceSimulatorSoftwareKeyboardPresence': true, 'appium:simulatorStartupTimeout': 480000, 'appium:wdaLaunchTimeout': 600000, 'appium:newCommandTimeout': 300,
    },
  },
});
const at = `/session/${sessionId}`;
/** Waits for something on the screen and says where it is. */
async function find(value) {
  let last;
  for (let n = 0; n < 20; n++) {
    try {
      const id = Object.values(await call('POST', `${at}/element`, { using: '-ios predicate string', value }))[0];
      return { id, ...(await call('GET', `${at}/element/${id}/rect`)) };
    } catch (e) {
      last = e;
      await new Promise((r) => setTimeout(r, 500));
    }
  }
  throw new Error(`Nothing matches ${value}: ${last.message}\n${await call('GET', `${at}/source`)}`);
}
async function shot(name) {
  fs.writeFileSync(`iphone-${name}.png`, Buffer.from(await call('GET', `${at}/screenshot`), 'base64'));
  // Small, and in the log too, for whoever can read only that.
  execFileSync('sips', ['-Z', '700', '-s', 'format', 'jpeg', '-s', 'formatOptions', '45', `iphone-${name}.png`, '--out', 'small.jpg'], { stdio: 'ignore' });
  console.log(`picture ${name} ${fs.readFileSync('small.jpg').toString('base64')}`);
}
const field = () => find('type == "XCUIElementTypeTextField" AND label BEGINSWITH "Add a task"');
const keyboard = () => find('type == "XCUIElementTypeKeyboard"');
const task = (name) => find(`label BEGINSWITH "${name}" AND type != "XCUIElementTypeTextField" AND visible == 1`);

/** What the page itself thinks its size is. */
async function sizes(when) {
  try {
    const page = (await call('GET', `${at}/contexts`)).find((c) => c.startsWith('WEBVIEW'));
    await call('POST', `${at}/context`, { name: page });
    const script = `const h = document.documentElement, s = h.style, v = visualViewport;
      const box = (q) => { const e = document.querySelector(q); return e && Math.round(e.getBoundingClientRect().bottom); };
      const p = document.createElement('p'); p.style.cssText = 'position:fixed;top:0;height:100dvh;padding:env(safe-area-inset-top) 0 env(safe-area-inset-bottom)'; document.body.append(p);
      const c = getComputedStyle(p), dvh = c.height, safe = [c.paddingTop, c.paddingBottom]; p.remove();
      return { inner: innerHeight, client: h.clientHeight, screen: screen.height, dvh, safe, seen: v.height, top: v.offsetTop, scroll: scrollY, covered: s.getPropertyValue('--covered'), cls: h.className, shell: box('#shell'), tabs: box('#tabs') }`;
    console.log(when, JSON.stringify(await call('POST', `${at}/execute/sync`, { script, args: [] })));
  } catch (e) {
    console.log(when, 'could not be measured:', e.message.slice(0, 300));
  }
  await call('POST', `${at}/context`, { name: 'NATIVE_APP' });
}
/** The app has to reach the bottom of the screen: the bar with the views floats just above it. */
async function reachesBottom(when) {
  await sizes(when);
  await shot(when);
  const { height } = await call('GET', `${at}/window/rect`);
  const done = await find('label == "Done" AND type == "XCUIElementTypeButton" AND visible == 1');
  console.log(when, { height, done });
  return height - done.y - done.height < 70;
}

try {
  await field();
  await new Promise((r) => setTimeout(r, 1500));
  const before = await reachesBottom('start');
  await call('POST', `${at}/element/${(await field()).id}/click`, {});
  let keys = await keyboard();
  await new Promise((r) => setTimeout(r, 1000));
  await shot('typing');
  await sizes('typing');
  let box = await field();
  console.log({ keys, box, heading: await find('label == "For you"') });
  assert.ok(box.y + box.height <= keys.y, 'the keyboard covers the add bar');

  // Enter adds the task and leaves the keyboard up for the next one, with no tap in between.
  for (const name of ['Buy milk', 'Call the bank', 'Water the plants']) {
    await call('POST', `${at}/element/${(await field()).id}/value`, { text: `${name}\n` });
    const row = await task(name);
    keys = await keyboard();
    box = await field();
    console.log({ name, row, box, keys });
    assert.ok(row.y > 0 && row.y + row.height <= box.y, `${name} is not in sight`);
    assert.ok(box.y + box.height <= keys.y, 'the keyboard covers the add bar');
  }
  await shot('added');

  // The menu opens on the side its button is on, and closes in the same place.
  await call('POST', `${at}/element/${(await find('label == "Lists and connections"')).id}/click`, {});
  await new Promise((r) => setTimeout(r, 1000));
  await shot('menu');
  const close = await find('label == "Close the menu"');
  console.log({ close });
  assert.ok(close.x < 40, 'the menu does not close where it opened');
  await call('POST', `${at}/element/${close.id}/click`, {});
  await task('Buy milk');
  await new Promise((r) => setTimeout(r, 1000));
  const after = await reachesBottom('closed');
  assert.ok(before, 'there is a gap below the app when it opens');
  assert.ok(after, 'there is a gap below the app after the keyboard closes');
  console.log('All passed');
} catch (e) {
  await shot('failed').catch(() => {});
  throw e;
} finally {
  await call('DELETE', at).catch(() => {});
}
