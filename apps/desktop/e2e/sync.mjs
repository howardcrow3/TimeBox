// Two computers and an AI service that share tasks through the real sync service.
// Build first: also cargo build -p timebox-service.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import path from 'node:path';
import { computer, sleep, step } from './driver.mjs';

const site = 'http://127.0.0.1:4457';
const service = spawn(path.resolve('../../target/debug/timebox-service'), { env: { ...process.env, LISTEN: '127.0.0.1:4457', SITE: site }, stdio: 'inherit' });
// Without a bus of its own, the second app would hand over to the first and close.
const on = (name) => ({ TIMEBOX_SYNC_SITE: site, TIMEBOX_DEVICE_NAME: name, DBUS_SESSION_BUS_ADDRESS: 'disabled:' });
const mac = computer(4458, on('Studio Mac'));
const pc = computer(4459, on('Office PC'));
const secret = (c) => c.run(`return document.querySelector('.secret')?.innerText.trim() ?? ''`);

/** What Claude does when a person adds a connector, up to its page with the code. */
async function connector() {
  const json = async (url, options) => (await fetch(url, options)).json();
  const ways = await json(`${site}/.well-known/oauth-authorization-server`);
  const back = 'https://claude.ai/api/mcp/auth_callback';
  const post = { method: 'POST', headers: { 'content-type': 'application/json' } };
  const { client_id } = await json(ways.registration_endpoint, { ...post, body: JSON.stringify({ client_name: 'Claude', redirect_uris: [back] }) });
  const verifier = 'v'.repeat(43);
  const code_challenge = createHash('sha256').update(verifier).digest('base64url');
  const page = await fetch(`${ways.authorization_endpoint}?${new URLSearchParams({ response_type: 'code', client_id, redirect_uri: back, state: 's', code_challenge, code_challenge_method: 'S256' })}`);
  const cookie = page.headers.get('set-cookie').split(';')[0];
  const code = (await page.text()).split('class="code">')[1].slice(0, 9);
  let token;
  return {
    code,
    async finish() {
      const done = await fetch(`${site}/oauth/finish`, { headers: { cookie }, redirect: 'manual' });
      const given = new URL(done.headers.get('location')).searchParams.get('code');
      const form = new URLSearchParams({ grant_type: 'authorization_code', code: given, client_id, redirect_uri: back, code_verifier: verifier });
      token = (await json(ways.token_endpoint, { method: 'POST', body: form })).access_token;
    },
    async use(name, args) {
      const body = JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } });
      const r = await fetch(`${site}/mcp`, { ...post, headers: { ...post.headers, authorization: `Bearer ${token}` }, body });
      if (!r.ok) return r.status;
      const { result } = await r.json();
      assert.ok(!result.isError, result.content[0].text);
      return result.content[0].text;
    },
  };
}

try {
  let recovery, claude;
  await mac.launch();
  await step('turns sync on and shows the recovery code once', async () => {
    await mac.add('Order the paint');
    await mac.click('Connections');
    await mac.shot('sync-off');
    await mac.click('Turn on sync');
    await mac.sees('#conns', 'Write down your recovery code');
    recovery = await secret(mac);
    assert.match(recovery, /^(\w{4}-){7}\w{4}$/);
    await mac.shot('sync-recovery');
    await mac.click('I have saved it');
    await mac.sees('#conns', 'Synced today');
  });
  await step('links a second computer, and both show both lists', async () => {
    await pc.launch();
    await pc.add('Call the plumber');
    await pc.click('Connections');
    await pc.click('Link to my other device');
    await pc.sees('#conns', 'Waiting for your other device');
    await pc.shot('sync-link');
    await mac.click('Add a device');
    await mac.type('Code from the other device', 'nonsense');
    await mac.click('Add it');
    await mac.sees('#conns', 'code is not right');
    await mac.click('Cancel');
    await mac.click('Add a device');
    await mac.type('Code from the other device', `${(await secret(pc)).toLowerCase()}\n`);
    await pc.sees('#conns', 'Studio Mac');
    await mac.sees('#conns', 'Office PC');
    await mac.shot('sync-on');
    for (const c of [mac, pc]) {
      await c.click('For you');
      await c.sees('#list', 'Order the paint');
      await c.sees('#list', 'Call the plumber');
    }
  });
  await step('lets Claude in after a look at who is asking', async () => {
    claude = await connector();
    await mac.click('Connections');
    await mac.click('Connect an AI');
    await mac.type("Code from the AI's page", `${claude.code}\n`);
    await mac.sees('#conns', 'Let Claude at claude.ai see and add shared tasks?');
    await mac.shot('sync-ai');
    await mac.click('Let it in');
    await mac.sees('#conns', 'Claude (claude.ai)');
    await claude.finish();
    assert.ok(!(await claude.use('list_tasks', {})).includes('plumber'), 'Claude sees a task nobody shared');
  });
  await step('shows what Claude adds, and shares a task with it', async () => {
    await claude.use('add_task', { title: 'Choose the tiles', ask: 'White or green?', options: ['White', 'Green'] });
    await mac.click('For you');
    await mac.sees('#list', 'Choose the tiles', false, 45);
    await mac.click('Call the plumber');
    await mac.click('Share with Claude');
    let seen = '';
    for (let n = 0; n < 40 && !seen.includes('plumber'); n++) {
      await sleep(250);
      seen = await claude.use('list_tasks', {});
    }
    assert.ok(seen.includes('Call the plumber') && !seen.includes('paint'), seen);
    await mac.shot('sync-share');
  });
  await step('puts Claude and the other computer out', async () => {
    await mac.click('Connections');
    await mac.click('Disconnect Claude');
    await mac.click('Disconnect');
    await mac.sees('#conns', 'Claude (claude.ai)', true);
    assert.equal(await claude.use('list_tasks', {}), 401);
    await mac.click('Remove Office PC');
    await mac.click('Remove');
    await mac.sees('#conns', 'Office PC', true);
    await pc.click('Connections');
    await pc.sees('#conns', 'Sync was turned off for this device', false, 45);
  });
  await step('gets back in with the recovery code, and ends sync for good', async () => {
    await pc.click('Use a recovery code');
    await pc.type('Recovery code', `${recovery}\n`);
    await pc.sees('#conns', 'Studio Mac');
    await pc.click('Turn off everywhere');
    await pc.click('Turn off');
    await pc.sees('#conns', 'Link to my other device');
    await mac.sees('#conns', 'Sync was turned off for this device', false, 45);
    await mac.click('For you');
    await mac.sees('#list', 'Order the paint');
  });
  await mac.quit();
  await pc.quit();
  console.log('All passed');
} catch (e) {
  await mac.shot('failed-mac').catch(() => {});
  await pc.shot('failed-pc').catch(() => {});
  throw e;
} finally {
  mac.end();
  pc.end();
  service.kill();
}
