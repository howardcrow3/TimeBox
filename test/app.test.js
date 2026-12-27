// Run `python3 build.py --test` first. Runs the page against an in-memory stand-in for the db and connector APIs.
const { chromium } = require('playwright'); const path = require('path'); const assert = require('assert');
const shots = process.argv[2];
const H = 36e5, t = Date.now();
const seed = {
  'items/a': { title: 'Decide on the $250 camera offer', ask: 'Accept, counter or decline.', kind: 'mail', service: 'gmail', icon: 'camera', from: 'eBay', state: 'open', priority: 1, due: t + 5 * H, options: ['Accept', 'Decline'], ref: { thread: 'th1' }, activityAt: t },
  'items/b': { title: 'Answer Matt', ask: 'Say thanks <img src=x onerror=window.bad=1>', kind: 'mail', service: 'gmail', from: 'Matt', state: 'open', priority: 2, draft: { to: 'matt@example.com', body: 'Thanks Matt', service: 'gmail', replyTo: 'm9' }, activityAt: t },
  'items/c': { title: 'Pick a colour', ask: 'Blue or red?', kind: 'ai', service: 'claude', project: 'Site', projectId: 'p1', state: 'open', priority: 3, activityAt: t },
  'items/a2': { title: 'Pay the storage bill', ask: 'Pay $642 by Friday.', kind: 'mail', service: 'gmail', icon: 'archive', from: 'Storage', state: 'open', priority: 2, due: t + 100 * H, ref: { thread: 'th2' }, actionUrl: 'https://e.com', actionLabel: 'Pay on their site', activityAt: t },
  'items/a/log/x': { at: t - H, who: 'claude', text: 'Added this. '.repeat(90) },
  'projects/p1': { name: 'Site', triggerId: 'trig_p1' }, 'connections/claude': { kind: 'ai', trigger: 'trig_w', at: t }, 'connections/gmail': { kind: 'mail', at: t },
};
(async () => {
  const b = await chromium.launch(); const p = await b.newPage({ viewport: { width: 1280, height: 860 } });
  const errs = []; p.on('pageerror', e => errs.push(e.message));
  await p.addInitScript(seed => {
    const store = seed, subs = []; window.calls = []; window.store = store; window.fireFails = false;
    const list = c => Object.keys(store).filter(k => k.startsWith(c + '/') && !k.slice(c.length + 1).includes('/')).map(k => ({ id: k.slice(c.length + 1), data: () => store[k] }));
    const ping = () => subs.forEach(s => s.on && s.f({ docs: list(s.c) }));
    const db = { doc: k => ({ set: async d => { store[k] = d; ping() }, update: async d => { if (!store[k]) throw Error('missing ' + k); store[k] = { ...store[k], ...d }; ping() } }),
      collection: c => ({ onSnapshot: f => { const s = { c, f, on: true }; subs.push(s); setTimeout(() => s.on && f({ docs: list(c) }), 5); return () => { s.on = false } } }) };
    const mcp = { callTool: async (s, tool, a) => { calls.push([s, tool, a]); if (tool === 'fire_trigger' && fireFails) throw { code: 'x' };
      return { payload: tool === 'get_thread' ? { messages: [{ id: 'm1', internalDate: String(Date.now() - 9e6), sender: 'x@y.z', labelIds: ['INBOX'], plaintextBody: 'Offer: $250\n\n\n\n| [ View ](https://e.com/a) |\nOn Mon Joe Smith someone wrote:\n> old' }] } : {} } } };
    window.claude = { use: async n => ({ db, mcp }[n] || null) };
  }, seed);
  await p.goto('file://' + path.resolve(__dirname, '../dist/test.html')); await p.waitForSelector('.row');
  assert.equal(await p.textContent('.nav[data-view=you] i'), '4');
  assert.match(await p.textContent('#right h2'), /250/);
  await p.waitForFunction(() => /Offer: \$250/.test(document.querySelector('#right ol')?.textContent));
  assert(!/old/.test(await p.textContent('#right ol')), 'quoted text removed');
  if (shots) await p.screenshot({ path: shots + '/wide.png' });
  await p.click('[data-more]'); assert.equal(await p.textContent('[data-more]'), 'Show less');
  // typed text and focus survive a live update
  await p.fill('#reply', 'counter at 270'); await p.evaluate(() => claude.use('db').then(d => d.doc('items/a').update({ activityAt: 1 })));
  assert.equal(await p.inputValue('#reply'), 'counter at 270'); assert.equal(await p.evaluate(() => document.activeElement.id), 'reply');
  await p.click('#send'); await p.waitForSelector('.state');
  let c = await p.evaluate(() => calls.filter(x => x[1] === 'fire_trigger'));
  assert.equal(c[0][2].trigger_id, 'trig_w'); assert(!('text' in c[0][2]), 'added text is refused by the task');
  assert.match(await p.evaluate(() => store['items/a'].lastReply + store['items/a'].pending), /counter at 270.*true/);
  assert.equal(await p.evaluate(() => store['items/a'].state), 'working');
  // email: only goes on click, with the edited text
  await p.click('.row[data-id=b]'); await p.fill('#draft-body', 'Thanks, Matt!');
  assert(!(await p.evaluate(() => calls.some(x => x[1] === 'reply')))); await p.click('#send-mail');
  await p.waitForFunction(() => store['items/b'].state === 'done');
  c = await p.evaluate(() => calls.find(x => x[1] === 'reply')[2]); assert.deepEqual(c, { messageId: 'm9', body: 'Thanks, Matt!', to: ['matt@example.com'] });
  assert(!(await p.evaluate(() => window.bad)), 'item text is escaped');
  // project reply goes to that project's trigger; a failed wake is queued
  await p.evaluate(() => { fireFails = true }); await p.click('.row[data-id=c]'); await p.fill('#reply', 'Blue'); await p.click('#send');
  await p.waitForFunction(() => store['items/c'].queued === true);
  assert.equal(await p.evaluate(() => calls.filter(x => x[1] === 'fire_trigger').at(-1)[2].trigger_id), 'trig_p1');
  // done, undo, snooze, add
  await p.evaluate(() => { fireFails = false }); await p.click('#add-b'); await p.fill('#new-task', 'Book a dentist'); await p.click('#give');
  await p.waitForFunction(() => Object.entries(store).some(([k, v]) => k.startsWith('items/own-') && v.state === 'working'));
  await p.click('[data-view=working]'); await p.click('.row[data-id=c]'); await p.click('#right #done'); await p.waitForFunction(() => store['items/c'].state === 'done');
  await p.click('#toast button'); await p.waitForFunction(() => store['items/c'].state === 'working');
  await p.click('summary'); await p.click('[data-snooze="1"]'); await p.waitForFunction(() => store['items/c'].snoozeUntil > Date.now());
  await p.click('.nav[data-view=connections]'); assert.match(await p.textContent('#conns'), /Gmail.*Connected.*Outlook.*Later.*Claude.*ChatGPT/s); if (shots) await p.screenshot({ path: shots + '/conns.png' });
  // a second AI service: it can be picked, and the reply goes to it
  await p.evaluate(() => addTestAI()); await p.click('.nav[data-view=you]'); await p.click('.row[data-id=a2]'); await p.selectOption('#by', 'robo'); await p.fill('#reply', 'Do it'); await p.keyboard.press('Enter');
  await p.waitForFunction(() => store['items/a2'].handler === 'robo' && window.woke === 'a2');
  // keys, sources, search
  await p.click('.nav[data-view="from:gmail"]'); assert.equal(await p.locator('.row').count(), 2); await p.click('#title'); await p.keyboard.press('j'); assert(await p.locator('.row[aria-current=true]').count());
  await p.click('#find-b'); await p.fill('#find', 'camera'); assert.equal(await p.locator('.row').count(), 1); await p.keyboard.press('Escape');
  // work an AI started by itself shows what it is doing, not a reply that was never sent
  await p.evaluate(() => claude.use('db').then(d => d.doc('items/w').set({ title: 'Render', ask: 'Rendering the video.', kind: 'ai', service: 'claude', state: 'working', activityAt: 1 })));
  await p.click('.nav[data-view=working]'); await p.click('.row[data-id=w]'); assert.match(await p.textContent('.state'), /^Rendering the video\.$/);
  // phone
  await p.setViewportSize({ width: 375, height: 760 }); await p.click('#back'); if (shots) await p.screenshot({ path: shots + '/phone-you.png' }); await p.click('#tabs [data-view=later]'); if (shots) await p.screenshot({ path: shots + '/phone-list.png' });
  await p.click('.row'); assert(await p.isVisible('#back')); assert.equal(await p.evaluate(() => document.documentElement.scrollWidth), 375);
  if (shots) await p.screenshot({ path: shots + '/phone-task.png' });
  assert.deepEqual(errs, []); await b.close(); console.log('all checks passed');
})().catch(e => { console.error(e); process.exit(1) });
