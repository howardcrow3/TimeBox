// A simulated iPhone, through Appium on port 4723. TimeBox has to be installed on it, and UDID says which one it is.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';

export async function call(method, url, body) {
  const r = await fetch(`http://127.0.0.1:4723${url}`, { method, headers: { 'content-type': 'application/json' }, body: body && JSON.stringify(body) });
  const { value } = await r.json();
  if (value?.error) throw new Error(`${value.error}: ${value.message}`);
  return value;
}
/** Opens TimeBox on the simulated iPhone. `more` goes with the other wishes for Appium. */
export async function phone(more = {}) {
  const { sessionId } = await call('POST', '/session', {
    capabilities: {
      alwaysMatch: {
        platformName: 'iOS', 'appium:automationName': 'XCUITest', 'appium:udid': process.env.UDID, 'appium:bundleId': 'studio.turtlebox.timebox',
        'appium:forceSimulatorSoftwareKeyboardPresence': true, 'appium:simulatorStartupTimeout': 480000, 'appium:wdaLaunchTimeout': 600000, 'appium:newCommandTimeout': 300, ...more,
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
  return { at, find, shot };
}
