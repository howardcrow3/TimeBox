// Adds tasks on a simulated iPhone with its keyboard on screen, through Appium.
// Run: UDID=<simulator> node e2e/iphone.mjs   (Appium running on port 4723, TimeBox installed)
import assert from 'node:assert/strict';
import { call, phone } from './phone.mjs';

const { at, find, shot } = await phone();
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
  await shot('notice');
  await call('POST', `${at}/element/${(await find('label == "OK" AND type == "XCUIElementTypeButton"')).id}/click`, {});
  await new Promise((r) => setTimeout(r, 500));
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
