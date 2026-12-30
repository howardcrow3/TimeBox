// Two computers that sync after signing in to the same account, with a stand-in for Google and Apple.
// Build first: also cargo build -p timebox-service.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { computer, step } from './driver.mjs';
import { CLIENT, standIn } from './standin.mjs';

const site = 'http://127.0.0.1:4467';
const google = await standIn(4466);
const service = spawn(path.resolve('../../target/debug/timebox-service'), { env: { ...process.env, LISTEN: '127.0.0.1:4467', SITE: site, GOOGLE_CLIENT: CLIENT, APPLE_CLIENT: CLIENT, SIGN_IN_STAND_IN: google.site }, stdio: 'inherit' });
const bin = fs.mkdtempSync(path.join(os.tmpdir(), 'timebox-bin-'));
fs.symlinkSync(path.resolve('e2e/browser.mjs'), path.join(bin, 'xdg-open'));
const on = (name) => ({ TIMEBOX_SYNC_SITE: site, TIMEBOX_DEVICE_NAME: name, DBUS_SESSION_BUS_ADDRESS: 'disabled:', PATH: `${bin}:${process.env.PATH}` });
const mac = computer(4468, on('Studio Mac'));
const phone = computer(4469, on('My iPhone'));
const number = (c, where) => c.run(`return document.querySelector('${where} .secret')?.innerText.trim() ?? ''`);

try {
  await mac.launch();
  await step('starts sync by signing in', async () => {
    await mac.add('Order the paint');
    await mac.click('Connections');
    await mac.sees('#conns', 'Sign in with Google');
    await mac.shot('signin-off');
    await mac.click('Sign in with Google', '.accounts button');
    await mac.sees('#conns', 'Nothing syncs under ann@example.com yet', false, 15);
    await mac.shot('signin-new');
    await mac.click('Start syncing from here');
    await mac.sees('#conns', 'Write down your recovery code');
    await mac.click('I have saved it');
    await mac.sees('#conns', 'Synced today', false, 15);
  });
  await step('lets a phone in that signed in, with a press on each', async () => {
    await phone.launch();
    await phone.add('Call the plumber');
    await phone.click('Connections');
    await phone.click('Sign in with Google', '.accounts button');
    await phone.sees('#conns', 'You are signed in', false, 15);
    await phone.shot('signin-waiting');
    await mac.sees('#wanting', 'My iPhone wants to sync your tasks', false, 45);
    await phone.sees('#conns', 'show this same number', false, 15);
    assert.match(await number(mac, '#wanting'), /^\d{3} \d{3}$/);
    assert.equal(await number(mac, '#wanting'), await number(phone, '#conns'));
    await mac.shot('signin-allow');
    await phone.shot('signin-number');
    await phone.click("Yes, it's the same");
    await phone.sees('#conns', 'Now press Allow on your other device');
    await mac.click('Allow');
    await phone.sees('#conns', 'Studio Mac', false, 20);
    await mac.sees('#conns', 'My iPhone', false, 20);
    await mac.shot('signin-on');
    for (const c of [mac, phone]) {
      await c.click('For you');
      await c.sees('#list', 'Order the paint');
      await c.sees('#list', 'Call the plumber');
    }
  });
  await step('says how to add another, and turns off a device that then is refused', async () => {
    await mac.click('Connections');
    await mac.click('Add a device');
    await mac.sees('#conns', 'sign in with Google. This one then asks you');
    await mac.click('Close');
    await mac.click('Remove My iPhone');
    await mac.click('Remove');
    await mac.sees('#conns', 'My iPhone', true);
    await phone.click('Connections');
    await phone.sees('#conns', 'Sync was turned off for this device', false, 45);
    await phone.click('Sign in with Google', '.accounts button');
    await mac.sees('#wanting', 'My iPhone', false, 45);
    await mac.click("Don't allow");
    await phone.sees('#conns', 'This device was not let in', false, 20);
  });
  await step('starts again from here when the other devices are gone', async () => {
    await phone.click('Sign in with Google', '.accounts button');
    await phone.click("I don't have my other devices");
    await phone.shot('signin-lost');
    await phone.click('Start again from here');
    await phone.sees('#conns', 'Write down your recovery code', false, 10);
  });
  await mac.quit();
  await phone.quit();
  console.log('All passed');
} catch (e) {
  await mac.shot('failed-mac').catch(() => {});
  await phone.shot('failed-phone').catch(() => {});
  throw e;
} finally {
  mac.end();
  phone.end();
  service.kill();
  google.end();
  fs.rmSync(bin, { recursive: true });
}
