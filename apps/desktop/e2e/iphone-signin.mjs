// Signs in on a simulated iPhone, in the sheet iOS shows for it, with a stand-in for Google.
// Run: UDID=<simulator> node e2e/iphone-signin.mjs   (after cargo build -p timebox-service)
import { spawn } from 'node:child_process';
import path from 'node:path';
import { call, phone } from './phone.mjs';
import { CLIENT, standIn } from './standin.mjs';

const site = 'http://127.0.0.1:4467';
const google = await standIn(4466);
const service = spawn(path.resolve('../../target/debug/timebox-service'), { env: { ...process.env, LISTEN: '127.0.0.1:4467', SITE: site, GOOGLE_CLIENT: CLIENT, SIGN_IN_STAND_IN: google.site }, stdio: 'inherit' });
const { at, find, shot } = await phone({ 'appium:forceAppLaunch': true, 'appium:processArguments': { args: [], env: { TIMEBOX_SYNC_SITE: site } } });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const tap = async (value) => call('POST', `${at}/element/${(await find(value)).id}/click`, {});

try {
  // It moves everything down when it comes, so it goes first.
  await tap('label == "OK" AND type == "XCUIElementTypeButton"');
  await wait(500);
  await tap('label == "Lists and connections"');
  await wait(1000);
  await tap('label == "Connections" AND type == "XCUIElementTypeButton"');
  await find('label == "Sign in with Google"');
  await shot('signin');
  await tap('label == "Sign in with Google"');
  // iOS asks first whether TimeBox may use the site.
  for (let n = 0; ; n++) {
    try {
      await call('POST', `${at}/execute/sync`, { script: 'mobile: alert', args: [{ action: 'accept', buttonLabel: 'Continue' }] });
      break;
    } catch (e) {
      if (n > 20) throw e;
      await wait(500);
    }
  }
  await find('label == "Continue as Ann" AND type == "XCUIElementTypeButton"');
  await shot('sheet');
  await tap('label == "Continue as Ann" AND type == "XCUIElementTypeButton"');
  await find('label CONTAINS "Nothing syncs under ann@example.com yet"');
  await shot('signed-in');
  await tap('label == "Start syncing from here"');
  await find('label CONTAINS "Write down your recovery code"');
  console.log('All passed');
} catch (e) {
  await shot('signin-failed').catch(() => {});
  throw e;
} finally {
  await call('DELETE', at).catch(() => {});
  service.kill();
  google.end();
}
