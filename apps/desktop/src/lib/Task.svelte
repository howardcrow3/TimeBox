<script lang="ts">
  import { openUrl } from '@tauri-apps/plugin-opener';
  import { tick } from 'svelte';
  import { api, type Edit, type Entry, type Item, type List, type Recipients } from './api';
  import Icon from './Icon.svelte';
  import Mic from './Mic.svelte';
  import Medallion from './Medallion.svelte';
  import { REPEATS, SERVICES, boxes, bucket, dueFrom, dueText, full, joined, look, morning, origin, soon } from './tasks';

  let {
    item, locked, history, lists, now, online, onshare, canSpeak, onproblem, canDraft, drafting, ondraft, onsavedraft, onsent, typed = $bindable(), onback, onedit, onremove, onstep, oncheck, onunstep, onnote, onfinish, onreopen, onsnooze,
  }: {
    /** The trial is over: everything shows and nothing changes. */
    locked: boolean;
    item: Item; history: Entry[]; lists: List[]; now: number; typed: string;
    /** An AI service was let in from elsewhere, so it matters which tasks it sees. */
    online: boolean; onshare: (on: boolean) => void;
    canSpeak: boolean; onproblem: (why: string) => void; canDraft: boolean; drafting: boolean; ondraft: () => void; onsavedraft: (body: string) => Promise<boolean>; onsent: (to: string) => void;
    onback: () => void; onnote: (text: string) => Promise<boolean>; onfinish: () => void; onreopen: () => void;
    onsnooze: (until: number | null) => void; onedit: (edit: Edit) => Promise<boolean>; onremove: () => void;
    onstep: (title: string) => Promise<boolean>; oncheck: (step: string, done: boolean) => void; onunstep: (step: string) => void;
  } = $props();

  const done = $derived(item.state === 'done');
  const later = $derived(bucket(item, now) === 'later');
  const [icon, hue] = $derived(look(item));
  const web = $derived(item.url.startsWith('https://') ? item.url : '');
  let whole = $state<Record<string, boolean>>({});
  let talk = $state<HTMLElement>();
  let menu = $state<HTMLDetailsElement>();
  let busy = $state(false);
  let step = $state('');
  let removing = $state(false);
  let copied = $state(false);
  let reply = $state<HTMLTextAreaElement>();
  let picking = $state(false);
  let writing = $state(false);
  /** Who the reply would go to, while the person is asked about it. */
  let asking = $state<Recipients>();
  let going = $state('');
  let problem = $state('');
  const [date, time] = $derived(boxes(item));
  const own = $derived(item.kind === 'own');

  function edit(change: Partial<Edit>) {
    const { title, priority, due, allDay, repeat, list } = item;
    return onedit({ title, priority, due, allDay, repeat, list, ...change });
  }
  async function retitle(e: Event & { currentTarget: HTMLInputElement }) {
    const box = e.currentTarget;
    if (!box.value.trim() || !(await edit({ title: box.value }))) box.value = item.title;
  }
  async function write() {
    writing = true;
    if (typed.trim() && (await onsavedraft(typed))) typed = '';
    await tick();
    reply?.focus();
  }
  async function throwAway() {
    if (!item.draft || (await onsavedraft(''))) writing = false;
    asking = undefined;
    problem = '';
  }
  /** Runs one step of sending. `what` says it is running. */
  async function during(what: string, work: () => Promise<unknown>) {
    going = what;
    problem = '';
    try {
      await work();
    } catch (e) {
      problem = String(e);
      asking = undefined;
    }
    going = '';
  }
  const ask = () => during('Checking who it goes to…', async () => {
    const body = reply?.value ?? '';
    if (!body.trim()) throw 'Write something first.';
    if (await onsavedraft(body)) asking = await api.replyTo(item.id);
  });
  const allow = () => during('Waiting for Google. Finish in your browser, or cancel.', async () => {
    await api.allowSending(item.id);
    asking = await api.replyTo(item.id);
  });
  const send = () => during('Sending…', async () => {
    const { to } = asking!;
    await api.sendReply(item.id, to.map((p) => p.address));
    asking = undefined;
    writing = false;
    onsent(to.map((p) => p.name || p.address).join(', '));
  });
  const person = (p: Recipients['to'][number]) => (p.name ? `${p.name} (${p.address})` : p.address);
  async function copy() {
    await navigator.clipboard.writeText(reply?.value ?? '');
    copied = true;
    setTimeout(() => (copied = false), 2000);
  }
  async function addStep(e: SubmitEvent) {
    e.preventDefault();
    if (step.trim() && (await onstep(step))) step = '';
  }

  // Open at the newest line, and stay there as lines arrive.
  $effect(() => {
    void history.length;
    void item.draft;
    void tick().then(() => talk && (talk.scrollTop = talk.scrollHeight));
  });

  async function save(text: string) {
    if (busy || !text.trim()) return;
    busy = true;
    if (await onnote(text)) typed = '';
    busy = false;
  }
  function keys(e: KeyboardEvent) {
    const fine = matchMedia('(pointer:fine)').matches || e.metaKey || e.ctrlKey;
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing && fine) {
      e.preventDefault();
      void save(typed);
    }
  }
  const LONG = 700;
  const long = (e: Entry) => e.text.length > LONG;
</script>

<svelte:window onclick={(e) => { if (menu?.open && !menu.contains(e.target as Node)) menu.open = false; }} />

<main id="right" class="panel" aria-label="Task">
  <header class="thead">
    <button class="btn ico" id="back" aria-label="Back to the list" onclick={onback}><Icon name="arrow-left" /></button>
    <Medallion {icon} {hue} big />
    <div>
      {#if own && !locked}<h2 aria-label={item.title}><input class="title" aria-label="Title" value={item.title} onchange={retitle} onkeydown={(e) => e.key === 'Enter' && e.currentTarget.blur()} /></h2>
      {:else}<h2>{item.title}</h2>{/if}
      <div class="meta">
        <span>{origin(item)}</span>
        {#if item.due != null}<span class={{ late: soon(item.due, now) && !done }}>{item.due > now ? 'Due ' : ''}{dueText(item, now).replace(/^To/, 'to')}</span>{/if}
        {#if web}<a href={web} onclick={(e) => { e.preventDefault(); void openUrl(web); }}>{SERVICES[item.service]?.open ?? 'Open link'}</a>{/if}
      </div>
    </div>
    <button class={['btn', 'ico', { star: item.priority === 1 }]} aria-label="Important" disabled={locked} aria-pressed={item.priority === 1} onclick={() => edit({ priority: item.priority === 1 ? 3 : 1 })}><Icon name="star" duo={item.priority === 1} /></button>
    {#if locked}
      <!-- Nothing to press. -->
    {:else if done}
      <button class="btn" aria-label="Reopen" onclick={onreopen}><Icon name="arrow-counter-clockwise" /><span class="t">Reopen</span></button>
    {:else}
      {#if later}
        <button class="btn" aria-label="Bring back now" onclick={() => onsnooze(null)}><Icon name="tray" /><span class="t">Bring back</span></button>
      {:else}
        <details bind:this={menu}>
          <summary class="btn" aria-label="Snooze"><Icon name="timer" /><span class="t">Snooze</span></summary>
          <div class="menu">
            {#each [['Until tomorrow', 1], ['For three days', 3], ['For a week', 7]] as const as [label, days]}
              <button onclick={() => { if (menu) menu.open = false; onsnooze(morning(days, now)); }}>{label}</button>
            {/each}
          </div>
        </details>
      {/if}
      <button class="btn" aria-label="Mark done" onclick={onfinish}><Icon name="check" /><span class="t">Done</span></button>
    {/if}
  </header>

  <div class="talk" bind:this={talk}>
    {#if !done}
      <section class="facts" aria-label="Details">
        {#if date || picking}
          <label>Due<input type="date" disabled={locked} value={date} onchange={(e) => edit(dueFrom(e.currentTarget.value, time))} /></label>
        {:else if !locked}
          <div class="pickday" role="group" aria-label="Due">
            {#each [['Today', 0], ['Tomorrow', 1]] as const as [name, days]}
              <button class="btn" aria-label="Due {name.toLowerCase()}" onclick={() => edit(dueFrom(boxes({ due: morning(days, now), allDay: true })[0], ''))}>{name}</button>
            {/each}
            <button class="btn" onclick={() => (picking = true)}>Pick a date</button>
          </div>
        {/if}
        {#if date}
          <label>Time<input type="time" disabled={locked} value={time} onchange={(e) => edit(dueFrom(date, e.currentTarget.value))} /></label>
          <label>Repeat<select disabled={locked} value={item.repeat ?? ''} onchange={(e) => edit({ repeat: (e.currentTarget.value || null) as Edit['repeat'] })}>
            <option value="">Never</option>{#each REPEATS as [k, name]}<option value={k}>{name}</option>{/each}
          </select></label>
        {/if}
        {#if lists.length}
          <label>List<select disabled={locked} value={item.list ?? ''} onchange={(e) => edit({ list: e.currentTarget.value || null })}>
            <option value="">None</option>{#each lists as l}<option value={l.id}>{l.name}</option>{/each}
          </select></label>
        {/if}
        {#if online && item.kind !== 'mail'}
          <label class="share"><input type="checkbox" disabled={locked} checked={item.shared} onchange={(e) => onshare(e.currentTarget.checked)} />Share with Claude</label>
        {/if}
      </section>
    {/if}
    {#if (!done && !locked) || item.steps.length}
      <section class="steps" aria-label="Steps">
        {#each item.steps as s (s.id)}
          <div class="step">
            <label><input type="checkbox" checked={s.done} disabled={done || locked} onchange={(e) => oncheck(s.id, e.currentTarget.checked)} /><span>{s.title}</span></label>
            {#if !done && !locked}<button aria-label="Remove step {s.title}" onclick={() => onunstep(s.id)}><Icon name="x" size={14} /></button>{/if}
          </div>
        {/each}
        {#if !done && !locked}<form onsubmit={addStep}><Icon name="plus" size={14} /><input placeholder={item.steps.length ? 'Next step' : 'Add a step'} aria-label="New step" autocomplete="off" bind:value={step} /></form>{/if}
      </section>
    {/if}
    <ol>
      {#each history as e (e.id)}
        <li class="msg {e.who}">
          <div class="who"><b>{e.name}</b> · {full(e.at, now)}</div>
          <div class="bub">{long(e) && !whole[e.id] ? e.text.slice(0, LONG - 100) + '…' : e.text}{#if long(e)}<button class="more" aria-expanded={!!whole[e.id]} onclick={() => (whole[e.id] = !whole[e.id])}>{whole[e.id] ? 'Show less' : 'Show all'}</button>{/if}</div>
        </li>
      {/each}
    </ol>
    {#if done}
      <p class="state"><Icon name="check-circle" size={18} duo />Done{item.doneAt ? ` ${full(item.doneAt, now)}` : ''}</p>
    {:else if item.state === 'working'}
      <p class="state"><Icon name="robot" size={18} duo />{item.from || 'The AI'} gets your answer the next time it looks in TimeBox</p>
    {:else if item.kind !== 'own'}
      <section class="need"><h3>What needs you</h3><p>{item.ask}</p></section>
    {:else if !history.length}
      <p class="note">You added this {full(item.createdAt, now).replace('Today', 'today')}.{locked ? '' : ' Notes you write below stay with the task.'}</p>
    {/if}
    {#if (item.draft || writing) && !done}
      <section class="draft" aria-label="Reply draft">
        <h3>Reply to {item.from || 'this email'}</h3>
        <textarea aria-label="Reply draft" bind:this={reply} disabled={locked || !!asking || !!going} value={item.draft?.body ?? ''} onchange={(e) => onsavedraft(e.currentTarget.value)}></textarea>
        <div class="acts">
          {#if locked}
            <button class="btn" onclick={copy}><Icon name={copied ? 'check' : 'copy'} />{copied ? 'Copied' : 'Copy'}</button>
          {:else if going}
            <span class="note" role="status">{going}</span>
            {#if asking && !asking.allowed}<button class="btn" onclick={() => api.cancelGoogle()}>Cancel</button>{/if}
          {:else if asking}
            <span class="note" role="status">{#if asking.allowed}Send to <b>{asking.to.map(person).join(', ')}</b> from {asking.from}?{:else}TimeBox can only read {asking.from} so far. Google will ask you, once, to let it send too.{/if}</span>
            <button class="btn" onclick={() => (asking = undefined)}>Not yet</button>
            {#if asking.allowed}<button class="btn" onclick={send}><Icon name="arrow-up" />Send now</button>
            {:else}<button class="btn" onclick={allow}>Continue in browser</button>{/if}
          {:else}
            <span class="note">You see who it goes to first.</span>
            {#if canSpeak}<Mic onsaid={(t) => void onsavedraft(joined(reply?.value ?? '', t))} {onproblem} />{/if}
            <button class="btn" onclick={throwAway}>Throw away</button>
            <button class="btn" onclick={copy}><Icon name={copied ? 'check' : 'copy'} />{copied ? 'Copied' : 'Copy'}</button>
            <button class="btn" onclick={ask}><Icon name="arrow-up" />Send</button>
          {/if}
        </div>
        {#if problem}<p class="fine late" role="alert">{problem}</p>{/if}
      </section>
    {/if}
    {#if !locked}
    <div class="remove">
      {#if removing}
        <span>Delete this task and its history for good?</span>
        <button class="btn" onclick={onremove}>Delete</button><button class="btn" onclick={() => (removing = false)}>Keep it</button>
      {:else}<button class="more" onclick={() => (removing = true)}>Delete task</button>{/if}
    </div>
    {/if}
  </div>

  {#if !locked}
  <div class="reply">
    {#if !done && item.options.length}
      <div class="opts">{#each item.options as o}<button class="btn" disabled={busy} onclick={() => save(o)}>{o}</button>{/each}</div>
    {/if}
    {#if item.kind === 'mail' && !done}
      <div class="opts">
        {#if !item.draft && !writing}<button class="btn" onclick={write}><Icon name="envelope" />Write a reply</button>{/if}
        {#if canDraft}<button class="btn" disabled={drafting || !!asking || !!going} onclick={ondraft}><Icon name="sparkle" />{drafting ? 'Writing a reply…' : typed.trim() ? 'Draft a reply saying this' : item.draft ? 'Draft another reply' : 'Draft a reply'}</button>{/if}
      </div>
    {/if}
    <div class="box">
      <textarea id="reply" rows="1" placeholder={item.kind === 'ai' && !done ? `Answer ${item.from || 'the AI'}` : 'Add a note'} aria-label="Note" bind:value={typed} onkeydown={keys}></textarea>
      {#if canSpeak}<Mic onsaid={(t) => (typed = joined(typed, t))} {onproblem} />{/if}
      <button class="go" aria-label="Save note" disabled={busy} onclick={() => save(typed)}><Icon name="arrow-up" /></button>
    </div>
  </div>
  {/if}
</main>
