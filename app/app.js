const $ = s => document.querySelector(s), H = 36e5, D = 24 * H, now = () => Date.now();
const esc = v => String(v ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const https = u => /^https:\/\//.test(u || '') ? u : '';
const ic = (n, s = 16, w = 'r') => `<svg width="${s}" height="${s}" viewBox="0 0 256 256" fill="currentColor" aria-hidden="true">${ICONS[n][w].map(([d, o]) => `<path d="${d}"${o ? ` opacity="${o}"` : ''}/>`).join('')}</svg>`;
const med = (n, h, big) => `<span class="med${big ? ' big' : ''}" style="--h:${h}">${ic(n, big ? 21 : 18, 'd')}</span>`;
const VIEWS = [['you', 'For you', 'tray'], ['working', 'Handed off', 'hand-withdraw'], ['later', 'Snoozed', 'timer'], ['done', 'Done', 'check-circle']];
const HUE = @@HUES@@;
let db = null, mcp = null, items = [], projects = [], conf = {}, connections = {}, logs = [], unlog = null, loaded = false;
let S = { view: 'you', sel: '', typed: {}, mail: {}, by: {} };
const live = new Map(), wide = () => innerWidth >= 760;
const x = { call: (...a) => { if (!mcp) throw { code: 'not_available', message: 'not available in this view' }; return mcp.callTool(...a) }, get connections() { return connections }, get projects() { return projects } };

/* ---------- helpers ---------- */
const svcOf = i => MAIL[i.service] || AI[i.service];
const connected = K => Object.keys(K).filter(k => connections[k]);
const handler = i => { const ids = connected(AI), want = S.by[i?.id] || i?.handler || (i?.kind === 'ai' && i.service) || conf.defaultAi; return ids.includes(want) ? want : ids[0] || Object.keys(AI)[0] };
const aiName = i => AI[handler(i)].name;
const bucket = i => i.state === 'done' ? 'done' : (i.snoozeUntil || 0) > now() ? 'later' : i.state === 'working' ? 'working' : 'you';
const group = i => { const d = i.due ? i.due - now() : 1 / 0; return d < D || i.priority === 1 ? 0 : d < 7 * D || i.priority === 2 ? 1 : 2 };
const rank = (a, b) => group(a) - group(b) || (a.due || 1 / 0) - (b.due || 1 / 0) || (b.activityAt || 0) - (a.activityAt || 0) || 0;
const from = i => i.projectId || i.project ? 'project:' + (i.projectId || i.project) : i.kind === 'own' ? 'own' : i.service;
const inView = (i, v) => v.startsWith('from:') ? from(i) === v.slice(5) && i.state !== 'done' : bucket(i) === v;
const day = t => { const d = new Date(t), n = new Date(); return d.toDateString() === n.toDateString() ? 'Today' : d.toLocaleDateString([], { month: 'short', day: 'numeric', ...(d.getFullYear() !== n.getFullYear() && { year: 'numeric' }) }) };
const clock = t => new Date(t).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
const full = t => day(t) + ', ' + clock(t);
const dueTxt = i => { const d = i.due - now(); return d < 0 ? 'Was due ' + full(i.due) : d < 6 * D ? new Date(i.due).toLocaleString([], { weekday: 'short', hour: 'numeric', minute: '2-digit' }) : day(i.due) };
const origin = i => i.project || i.from || svcOf(i)?.name || 'Added by you';
const look = i => { const n = ICONS[i.icon] && HUE[i.icon] != null ? i.icon : svcOf(i)?.icon || 'user'; return [n, HUE[n] ?? 212] };
const rid = () => now().toString(36) + Math.random().toString(36).slice(2, 7);
let tT; const toast = (t, undo) => { const e = $('#toast'), b = e.querySelector('button'); e.querySelector('span').textContent = t; b.hidden = !undo; b.onclick = () => { e.hidden = true; undo && undo() }; e.hidden = false; clearTimeout(tT); tT = setTimeout(() => e.hidden = true, undo ? 7000 : 4000) };
const fail = e => toast('That did not save: ' + (e?.message || e?.code || 'unknown error'));
const put = (el, h) => { if (el._h !== h) { el._h = h; el.innerHTML = h } };

/* ---------- sidebar and list ---------- */
function sources() {
  const s = new Map([...connected(MAIL).map(k => [k, [MAIL[k].name, MAIL[k].icon]]), ...connected(AI).map(k => [k, [AI[k].name, AI[k].icon]])]);
  projects.forEach(p => s.set('project:' + p.id, [p.name, 'folder']));
  items.forEach(i => { const f = from(i); if (i.state !== 'done' && !s.has(f) && f !== 'own') s.set(f, [origin(i), f.startsWith('project:') ? 'folder' : 'envelope']) });
  return [...s, ['own', ['Added by you', 'user']]];
}
function drawNav() {
  const n = v => items.filter(i => inView(i, v)).length, v = S.view;
  const b = (k, t, i, c) => `<button class="nav" data-view="${esc(k)}" title="${esc(t)}"${v === k ? ' aria-current="page"' : ''}>${ic(i, 17, v === k ? 'd' : 'r')}<span>${esc(t)}</span>${c ? `<i>${c}</i>` : ''}</button>`;
  const ch = Object.values(connections).map(c => c.at).filter(Boolean), at = ch.length ? Math.min(...ch) : 0, bad = Object.values(connections).some(c => c.note);
  put($('#nav'), `<div class="brand"><svg class="mark" viewBox="103 103 818 818" aria-hidden="true"><rect x="103" y="103" width="818" height="818" rx="182" fill="#F0E8D8"/><path d="M288 256H736M288 768H736M352 288V336C352 440 440 512 512 512C584 512 672 440 672 336V288M352 736V688C352 584 440 512 512 512C584 512 672 584 672 688V736" fill="none" stroke="#1C1C1C" stroke-width="76" stroke-linecap="round" stroke-linejoin="round"/><circle cx="512" cy="378" r="66" fill="#D4A853"/></svg>TimeBox</div><nav aria-label="Main">${VIEWS.map(([k, t, i]) => b(k, t, i, k === 'done' ? 0 : n(k))).join('')}<div class="lbl">Where it came from</div>${sources().map(([k, [t, i]]) => b('from:' + k, t, i, n('from:' + k))).join('')}${b('connections', 'Connections', 'plugs')}</nav>
  <div class="foot"><div><b>${at ? 'Checked ' + (day(at) === 'Today' ? clock(at) : full(at)) : 'Not checked yet'}</b>${bad ? 'One service had a problem' : 'Checks run through the day'}</div><button class="btn ico" id="refresh" aria-label="Check for new tasks now" title="Check for new tasks now">${ic('arrows-clockwise')}</button></div>`);
  put($('#tabs'), VIEWS.map(([k, t, i]) => `<button data-view="${k}"${v === k ? ' aria-current="page"' : ''}>${ic(i, 22, v === k ? 'd' : 'r')}${t}</button>`).join(''));
}
function shown() {
  const q = $('#find').value.trim().toLowerCase();
  const L = q ? items.filter(i => [i.title, i.ask, i.from, i.project].join(' ').toLowerCase().includes(q)) : items.filter(i => inView(i, S.view));
  return { q, L: S.view === 'you' || S.view.startsWith('from:') || q ? L.sort(rank) : L.sort((a, b) => (b.doneAt || b.activityAt || 0) - (a.doneAt || a.activityAt || 0)).slice(0, 150) };
}
function drawList() {
  drawNav();
  const c = S.view === 'connections';
  document.body.classList.toggle('open', !c && !!cur()); $('#conns').hidden = !c; $('#left').hidden = c; $('#right').hidden = c;
  if (c) return drawConns();
  $('#title').textContent = VIEWS.find(v => v[0] === S.view)?.[1] || sources().find(s => 'from:' + s[0] === S.view)?.[1][0] || 'Tasks';
  $('#give').innerHTML = ic('robot') + 'Give to ' + esc(aiName());
  if (!loaded) return;
  const { q, L } = shown();
  const row = i => {
    const b = bucket(i), bits = [esc(origin(i))];
    if (i.state === 'done') bits.push('Done ' + day(i.doneAt || i.activityAt || now()));
    else { if (b === 'later') bits.push('Back ' + full(i.snoozeUntil)); else if (i.due) bits.push(`<span class="${i.due - now() < D ? 'late' : ''}">${dueTxt(i)}</span>`); if (i.state === 'working') bits.push(`<span class="busy">${esc(aiName(i))} has it</span>`); else if (i.draft) bits.push('<span class="busy">Reply drafted</span>') }
    return `<button class="row" data-id="${esc(i.id)}" aria-current="${i.id === S.sel}">${med(...look(i))}<span><b>${esc(i.title)}</b><small>${bits.join(' · ')}</small></span></button>`;
  };
  let h = '';
  if (!L.length) h = `<p class="empty">${q ? 'No task matches that search.' : { you: 'Nothing needs you right now. New tasks appear here by themselves.', working: 'Nothing is handed off. When you reply to a task, it waits here until the next step is done.', later: 'Nothing snoozed.', done: 'Nothing finished yet.' }[S.view] || 'No open tasks from here.'}</p>`;
  else if (S.view === 'you' && !q) ['Do first', 'This week', 'When you have time'].forEach((t, g) => { const a = L.filter(i => group(i) === g); if (a.length) h += `<h2>${t}</h2>` + a.map(row).join('') });
  else h = L.map(row).join('');
  put($('#list'), h);
}

/* ---------- task ---------- */
const cur = () => items.find(i => i.id === S.sel);
function history(i) {
  const l = live.get(i.id)?.msgs || [], ids = new Set(l.map(m => m.msgId));
  return [...l, ...logs.filter(e => !e.msgId || !ids.has(e.msgId))].sort((a, b) => (a.at || 0) - (b.at || 0));
}
function drawTask(jump) {
  const r = $('#right'), i = cur();
  if (!i) { r.dataset.id = ''; put(r, loaded && items.length ? '<p class="empty">Pick a task to see its history and reply.</p>' : ''); return }
  const same = r.dataset.id === i.id, a = document.activeElement, keep = a && r.contains(a) && a.id ? { id: a.id, s: a.selectionStart, e: a.selectionEnd } : null;
  const t0 = same && r.querySelector('.talk'), low = !t0 || t0.scrollHeight - t0.scrollTop - t0.clientHeight < 40, top = t0 ? t0.scrollTop : 0;
  const open = new Set(same ? [...r.querySelectorAll('[data-more][aria-expanded=true]')].map(b => b.dataset.more) : []);
  const done = i.state === 'done', later = bucket(i) === 'later', svc = svcOf(i), u = https(i.url), act = https(i.actionUrl), d = i.draft, l = live.get(i.id), ai = aiName(i), ais = connected(AI);
  const canSend = d && !d.copy && d.replyTo && MAIL[d.service]?.send;
  const say = e => {
    const t = e.text || '', k = e.key || e.id || e.msgId, long = t.length > 700, o = open.has(k), you = e.who === 'you', bot = e.who === 'ai' || AI[e.who];
    return `<li class="msg ${you ? 'you' : bot ? 'ai' : ''}"><div class="who"><b>${esc(e.name || (you ? 'You' : bot ? AI[e.who]?.name || ai : 'Someone'))}</b>${e.at ? ' · ' + full(e.at) : ''}</div><div class="bub">${esc(long && !o ? t.slice(0, 600) + '…' : t)}${long ? `<button class="more" data-more="${esc(k)}" aria-expanded="${o}">${o ? 'Show less' : 'Show all'}</button>` : ''}</div></li>`;
  };
  put(r, `<header class="thead"><button class="btn ico" id="back" aria-label="Back to the list">${ic('arrow-left')}</button>${med(...look(i), true)}<div><h2>${esc(i.title)}</h2><div class="meta"><span>${esc(origin(i))}</span>${i.due ? `<span class="${i.due - now() < D && !done ? 'late' : ''}">${i.due > now() ? 'Due ' : ''}${dueTxt(i)}</span>` : ''}${u ? `<a href="${esc(u)}" target="_blank" rel="noopener">${esc(svc?.open || 'Open link')}</a>` : ''}</div></div>
  ${done ? `<button class="btn" id="reopen" aria-label="Reopen">${ic('arrow-counter-clockwise')}<span class="t">Reopen</span></button>` : `${later ? `<button class="btn" id="wake" aria-label="Bring back now">${ic('tray')}<span class="t">Bring back</span></button>` : `<details><summary class="btn" aria-label="Snooze">${ic('timer')}<span class="t">Snooze</span></summary><div class="menu"><button data-snooze="1">Until tomorrow</button><button data-snooze="3">For three days</button><button data-snooze="7">For a week</button></div></details>`}<button class="btn" id="done" aria-label="Mark done">${ic('check')}<span class="t">Done</span></button>`}</header>
  <div class="talk">${l?.loading ? '<p class="note">Loading the email conversation…</p>' : l?.err ? `<p class="note">${esc(l.err)}</p>` : ''}
  <ol>${history(i).map(say).join('')}</ol>
  ${done ? `<p class="state">${ic('check-circle', 18, 'd')}Done${i.doneAt ? ' ' + full(i.doneAt) : ''}</p>` : i.state === 'working' ? `<p class="state">${ic(AI[handler(i)].icon, 18, 'd')}<span>${i.pendingAt ? `${esc(ai)} has your reply from ${full(i.pendingAt)}.${i.queued ? ' It starts at the next check.' : ' The next step shows up here.'}` : esc(i.ask)}</span></p>` : `<section class="need"><h3>What needs you</h3><p>${esc(i.ask)}</p>${act ? `<a href="${esc(act)}" target="_blank" rel="noopener">${esc(i.actionLabel || 'Open site')}${ic('arrow-up-right', 14)}</a>` : ''}</section>`}
  ${d && !done ? `<section class="draft"><h3>Drafted reply${d.to ? ' to ' + esc(d.to) : ''}</h3><textarea id="draft-body" aria-label="Drafted reply">${esc(S.mail[i.id] ?? d.body)}</textarea><div class="acts">${canSend ? `<button class="btn pri" id="send-mail">${ic('paper-plane-tilt')}Send email</button>` : `<button class="btn pri" id="copy-draft">${ic('copy')}Copy reply</button>`}<span class="note">${canSend ? 'It goes out only when you press this.' : esc(d.note || 'This one has to be sent on the site itself.')}</span></div></section>` : ''}</div>
  <div class="reply">${!done && i.options?.length ? `<div class="opts">${i.options.map((o, n) => `<button class="btn" data-opt="${n}">${esc(o)}</button>`).join('')}</div>` : ''}
  <div class="box"><textarea id="reply" rows="1" placeholder="${wide() ? 'Reply, or say what to do next' : 'Say what to do next'}" aria-label="Reply">${esc(S.typed[i.id] || '')}</textarea><span class="by">${ic(AI[handler(i)].icon)}${ais.length > 1 ? `<select id="by" aria-label="Who takes the next step">${ais.map(k => `<option value="${k}"${k === handler(i) ? ' selected' : ''}>${esc(AI[k].name)}</option>`).join('')}</select>` : esc(ai)}</span><button class="go" id="send" aria-label="Send to ${esc(ai)}">${ic('arrow-up')}</button></div></div>`);
  r.dataset.id = i.id;
  const t1 = r.querySelector('.talk'); if (t1) t1.scrollTop = jump || low ? 1e9 : top;
  if (keep && document.activeElement?.id !== keep.id) { const e = document.getElementById(keep.id); if (e) { e.focus({ preventScroll: true }); try { e.setSelectionRange(keep.s, keep.e) } catch { } } }
}
const draw = () => { drawList(); drawTask() };

function select(id, push = true) {
  S.sel = id; logs = []; unlog && unlog(); unlog = null;
  if (push) location.hash = id || 'list';
  if (id && S.view === 'connections') S.view = 'you';
  drawList(); drawTask(true);
  const i = cur(); if (!i || !db) return;
  let first = true;
  unlog = db.collection('items/' + id + '/log').onSnapshot(s => { if (S.sel !== id) return; logs = s.docs.map(d => ({ ...d.data(), id: d.id })); drawTask(first); first = false }, fail);
  loadMail(i);
}
async function loadMail(i) {
  const m = MAIL[i.service], l = live.get(i.id); if (!m?.read || !i.ref || !mcp || (l && !l.err)) return;
  live.set(i.id, { loading: true }); drawTask();
  try { live.set(i.id, { msgs: await m.read(i.ref, x) }) }
  catch (e) { live.set(i.id, { err: `This is the saved copy, because ${m.name} could not be read just now` + (e?.code ? ` (${e.code})` : '') + '.' }) }
  if (S.sel === i.id) drawTask();
}

/* ---------- connections ---------- */
function drawConns() {
  const svc = (n, i, h, t, c) => `<div class="svc">${med(i, h, true)}<div><b>${esc(n)}</b>${esc(t)}</div>${c}</div>`;
  const real = (K, k) => { const c = connections[k], s = K[k], n = items.filter(i => i.service === k && i.state !== 'done').length; return svc(s.name, s.icon, s.hue, c ? c.note || `${n} open ${n === 1 ? 'task' : 'tasks'}${c.at ? ', checked ' + full(c.at).replace('Today', 'today') : ''}` : 'Not set up yet', `<span class="chip ${c ? c.note ? 'warn' : 'ok' : ''}">${c ? c.note ? 'Problem' : 'Connected' : 'Off'}</span>`) };
  const list = (K, p) => Object.keys(K).map(k => real(K, k)).join('') + PLANNED[p].map(([n, i, h, t]) => svc(n, i, h, t, '<span class="chip">Later</span>')).join('');
  const ais = connected(AI);
  put($('#conns'), `<div><h1>Connections</h1><p>Tasks from every service land in the same list, with the same history and the same reply box.</p><div class="cards">
  <section class="panel"><h2>Mail</h2>${list(MAIL, 'mail')}</section><section class="panel"><h2>AI services</h2>${list(AI, 'ai')}</section>
  <section class="panel wide"><h2>Who takes the next step</h2>${ais.length > 1 ? `<label class="by">Unless you pick someone else in the reply box: <select id="default-ai">${ais.map(k => `<option value="${k}"${k === handler() ? ' selected' : ''}>${esc(AI[k].name)}</option>`).join('')}</select></label>` : `${esc(aiName())} takes every next step for now. Once a second AI service is connected, you can choose here and in each reply box.`}</section>
  <section class="panel wide"><h2>Claude projects</h2>Each project keeps its threads to itself, so it has to be connected once. Paste this message into the project's chat. After that, whatever waits on you there shows up here, and your replies go back.<br>${projects.length ? 'Connected so far: ' + esc(projects.map(p => p.name).join(', ')) + '.' : 'No other project is connected yet.'}
  <textarea id="conn-text" readonly aria-label="Message to paste">${esc($('#connect-src').textContent.trim())}</textarea><button class="btn" id="copy">${ic('copy')}Copy message</button></section></div></div>`);
}

/* ---------- actions ---------- */
const patch = (id, data) => db.doc('items/' + id).update(data);
const addLog = (id, e) => db.doc('items/' + id + '/log/' + rid()).set({ at: now(), ...e });
async function reply(i, text) {
  if (!text.trim() || !db) return;
  const t = now(), by = handler(i);
  try {
    await addLog(i.id, { who: 'you', name: 'You', kind: 'reply', text });
    await patch(i.id, { state: 'working', pending: true, pendingAt: t, claimedAt: 0, lastReply: text, handler: by, queued: false, snoozeUntil: 0, activityAt: t });
  } catch (e) { return fail(e) }
  delete S.typed[i.id]; const f = $('#reply'); if (f && S.sel === i.id) f.value = '';
  const ok = await AI[by].wake(i, x);
  if (!ok) patch(i.id, { queued: true }).catch(() => { });
  drawTask(); toast(ok ? `Sent. ${AI[by].name} is taking the next step.` : `Saved. ${AI[by].name} picks this up at the next check.`);
}
async function setDone(i) {
  const was = { state: i.state === 'done' ? 'open' : i.state || 'open', doneAt: 0, pending: !!i.pending }, L = shown().L, n = L.findIndex(o => o.id === i.id), next = L[n + 1] || L[n - 1];
  try { await patch(i.id, { state: 'done', doneAt: now(), pending: false }) } catch (e) { return fail(e) }
  toast('Marked done', () => patch(i.id, was).then(() => select(i.id), fail));
  if (S.sel === i.id) select(wide() && next ? next.id : '');
}
async function sendMail(i, b) {
  const d = i.draft, body = $('#draft-body').value.trim(), svc = MAIL[d.service]; if (!body) return;
  if (!mcp) return toast(svc.name + ' is not available in this view. Open TimeBox on claude.ai.');
  b.disabled = true; b.lastChild.textContent = 'Sending…';
  try { await svc.send(d, body, x) }
  catch (e) { b.disabled = false; b.lastChild.textContent = 'Send email'; return toast('The email may not have been sent: ' + (e?.message || e?.code) + `. Check ${svc.name} before trying again.`) }
  try { await addLog(i.id, { who: 'you', name: 'You', kind: 'email', text: 'Sent to ' + (d.to || 'the sender') + ':\n\n' + body }); await patch(i.id, { state: 'done', doneAt: now(), pending: false, draft: null }) } catch (e) { fail(e) }
  delete S.mail[i.id]; live.delete(i.id); toast('Email sent, and the task is done');
}
async function create(give) {
  const f = $('#new-task'), title = f.value.trim(); if (!title) return f.focus(); if (!db) return;
  const id = 'own-' + rid(), t = now(), it = { title, ask: give ? `You asked ${aiName()} to do this.` : 'You added this. Say below if you want help with it.', kind: 'own', state: 'open', priority: 2, createdAt: t, activityAt: t };
  try { await db.doc('items/' + id).set(it) } catch (e) { return fail(e) }
  f.value = ''; slot('add', false);
  if (give) reply({ id, ...it }, title); else toast('Added');
}
function slot(n, on) { const s = $(n === 'add' ? '#add' : '#find-s'); on ??= s.hidden; s.hidden = !on; $(`#${n}-b`).setAttribute('aria-expanded', on); if (on) s.querySelector('input').focus(); else if (n === 'find' && $('#find').value) { $('#find').value = ''; drawList() } }
const copyText = (sel, msg) => navigator.clipboard.writeText($(sel).value).then(() => toast(msg), () => { $(sel).select(); toast('Press Ctrl or Cmd C to copy') });

document.addEventListener('click', async e => {
  document.querySelectorAll('details[open]').forEach(d => { if (!d.contains(e.target) || e.target.closest('.menu')) d.open = false });
  const b = e.target.closest('button'); if (!b) return; const i = cur(), v = b.dataset;
  if (v.view) { S.view = v.view; $('#find').value = ''; $('#find-s').hidden = true; if (!wide() && S.sel) select(''); draw() }
  else if (v.id) select(v.id);
  else if (v.more != null) { b.setAttribute('aria-expanded', b.getAttribute('aria-expanded') !== 'true'); drawTask() }
  else if (b.id === 'find-b') slot('find'); else if (b.id === 'add-b') slot('add');
  else if (b.id === 'refresh') { b.disabled = true; const r = await Promise.all(connected(AI).map(k => AI[k].check(x))); toast(r.some(Boolean) ? 'Checking now. New tasks appear here in a few minutes.' : 'Could not start a check from this view. The regular checks still run.'); setTimeout(() => { const n = $('#refresh'); if (n) n.disabled = false }, 60000) }
  else if (b.id === 'copy') copyText('#conn-text', 'Copied');
  else if (b.id === 'give') create(true);
  else if (!i || !db) return;
  else if (b.id === 'back') select('');
  else if (b.id === 'send') { const t = $('#reply').value; if (t.trim()) { b.disabled = true; await reply(i, t); b.disabled = false } else $('#reply').focus() }
  else if (v.opt != null) { const extra = (S.typed[i.id] || '').trim(); b.disabled = true; reply(i, i.options[+v.opt] + (extra ? '\n' + extra : '')) }
  else if (b.id === 'done') setDone(i);
  else if (b.id === 'reopen') patch(i.id, { state: 'open', doneAt: 0 }).catch(fail);
  else if (b.id === 'wake') patch(i.id, { snoozeUntil: 0 }).catch(fail);
  else if (v.snooze) { const d = new Date(); d.setDate(d.getDate() + (+v.snooze)); d.setHours(8, 0, 0, 0); patch(i.id, { snoozeUntil: +d }).then(() => toast('Back ' + full(+d), () => patch(i.id, { snoozeUntil: 0 }).catch(fail)), fail) }
  else if (b.id === 'send-mail') sendMail(i, b);
  else if (b.id === 'copy-draft') copyText('#draft-body', 'Copied. Paste it on the site, then mark this done.');
});
document.addEventListener('input', e => { const t = e.target; if (t.id === 'reply') S.typed[S.sel] = t.value; else if (t.id === 'draft-body') S.mail[S.sel] = t.value; else if (t.id === 'find') drawList(); self.claude?.hot?.snapshot?.(() => S) });
document.addEventListener('change', e => { const t = e.target; if (t.id === 'by') { S.by[S.sel] = t.value; drawTask() } else if (t.id === 'default-ai') db.doc('config/main').set({ ...conf, defaultAi: t.value }).catch(fail) });
document.addEventListener('keydown', e => {
  const typing = /^(INPUT|TEXTAREA|SELECT)$/.test(e.target.tagName);
  if (e.target.id === 'reply' && e.key === 'Enter' && !e.shiftKey && !e.isComposing && (matchMedia('(pointer:fine)').matches || e.metaKey || e.ctrlKey)) { e.preventDefault(); $('#send').click() }
  else if (e.key === 'Escape') { slot('find', false); slot('add', false) }
  else if (typing || e.metaKey || e.ctrlKey || e.altKey || S.view === 'connections') return;
  else if (e.key === 'j' || e.key === 'k') { const { L } = shown(), n = L.findIndex(i => i.id === S.sel), t = L[Math.max(0, Math.min(L.length - 1, n + (e.key === 'j' ? 1 : -1)))]; if (t) { select(t.id); $(`.row[data-id="${CSS.escape(t.id)}"]`)?.scrollIntoView({ block: 'nearest' }) } }
  else if (e.key === 'x' && cur() && cur().state !== 'done') setDone(cur());
});
$('#add').addEventListener('submit', e => { e.preventDefault(); create(false) });
addEventListener('hashchange', () => { const h = location.hash.slice(1), id = h === 'list' ? '' : h; if (id !== S.sel) select(id, false) });
$('#find-b').innerHTML = ic('magnifying-glass'); $('#add-b').innerHTML = ic('plus'); $('#conn-b').innerHTML = ic('plugs');

/* ---------- start ---------- */
async function start(d) {
  Object.assign(S, d || {}); S.sel = location.hash.slice(1).replace(/^list$/, '') || S.sel || ''; draw();
  const say = t => { $('#list')._h = null; put($('#list'), `<p class="empty">${esc(t)}</p>`) }; say('Loading your tasks…');
  const slow = setTimeout(() => { if (!loaded) say('Still connecting. If this stays, open TimeBox on claude.ai while signed in.') }, 10000);
  const use = n => Promise.resolve(self.claude?.use?.(n)).catch(() => null);
  use('mcp').then(m => { mcp = m; const i = cur(); if (m && i) loadMail(i) });
  db = await use('db');
  if (!db) { clearTimeout(slow); return say('Your tasks are not available in this view. Open TimeBox on claude.ai while signed in.') }
  db.collection('items').onSnapshot(s => {
    clearTimeout(slow); const first = !loaded; loaded = true; items = s.docs.map(o => ({ ...o.data(), id: o.id }));
    if (first) { if (!cur() && wide()) S.sel = items.filter(i => bucket(i) === 'you').sort(rank)[0]?.id || ''; select(cur() ? S.sel : '', false) } else draw();
  }, e => { clearTimeout(slow); say('Could not load your tasks: ' + (e?.message || e?.code)) });
  const watch = (c, f) => db.collection(c).onSnapshot(s => { f(s.docs.map(o => ({ ...o.data(), id: o.id }))); draw() }, () => { });
  watch('projects', v => projects = v); watch('connections', v => connections = Object.fromEntries(v.map(c => [c.id, c]))); watch('config', v => { conf = v.find(c => c.id === 'main') || {}; delete conf.id });
  setInterval(drawList, 60000);
}
const hot = self.claude?.hot; hot?.ready ? hot.ready(start) : start(hot?.data);
