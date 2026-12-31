<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { tick } from 'svelte';
  import { api, type Account, type Ai, type Entry, type Item, type List, type Sync, type Trial, type Update } from './lib/api';
  import Connections from './lib/Connections.svelte';
  import Icon from './lib/Icon.svelte';
  import Mark from './lib/Mark.svelte';
  import Mic from './lib/Mic.svelte';
  import Medallion from './lib/Medallion.svelte';
  import Task from './lib/Task.svelte';
  import Wanting from './lib/Wanting.svelte';
  import UpdateBanner from './lib/UpdateBanner.svelte';
  import { GROUPS, VIEWS, type View, boxes, day, dueFrom, dueText, full, group, inView, joined, look, morning, origin, shown, soon, sources, trialText } from './lib/tasks';

  let items = $state<Item[]>([]);
  let accounts = $state<Account[]>([]);
  let ai = $state<Ai>();
  /** Undefined on a phone. */
  let voice = $state<Ai>();
  let sync = $state<Sync>();
  let trial = $state<Trial>();
  /** View only. */
  const locked = $derived(!!trial?.ended);
  let google = $state(false);
  /** Undefined where the app can't update itself: a phone gets updates from its app store. */
  let update = $state<Update | null>();
  let later = $state('');
  /** Nobody has said yet that failures are sent. */
  let untold = $state(false);
  void api.problems().then((p) => (untold = !p.seen), () => {});
  async function told(on: boolean) {
    untold = false;
    await api.setProblems(on).catch(() => {});
  }
  void api.googleAvailable().then((a) => (google = a));
  let drafting = $state<Record<string, boolean>>({});
  let lists = $state<List[]>([]);
  let naming = $state(false);
  let listName = $state('');
  let dropping = $state(false);
  let menu = $state(false);
  let loaded = $state(false);
  let problem = $state('');
  let now = $state(Date.now());
  let view = $state<View>('you');
  let selected = $state('');
  let history = $state<Entry[]>([]);
  let typed = $state<Record<string, string>>({});
  let search = $state('');
  let finding = $state(false);
  /** The person is in the add bar, so it shows its dates. */
  let adding = $state(false);
  let title = $state('');
  /** The day the next task is due, as a date box writes it. */
  let due = $state('');
  let picking = $state(false);
  /** The task just added, to show where it went. */
  let fresh = $state('');
  let toast = $state<{ text: string; undo?: () => void }>();
  let toastTimer: ReturnType<typeof setTimeout>;
  let findBox = $state<HTMLInputElement>();
  let listBox = $state<HTMLInputElement>();
  let addBox = $state<HTMLInputElement>();

  const wide = () => innerWidth >= 760;
  const list = $derived(shown(items, view, search, now));
  const current = $derived(items.find((i) => i.id === selected));
  const from = $derived(sources(items));
  const heading = $derived(
    VIEWS.find((v) => v[0] === view)?.[1] ?? from.find((s) => `from:${s[0]}` === view)?.[1] ?? lists.find((l) => `list:${l.id}` === view)?.name ?? 'Tasks',
  );
  // Nothing can be handed off until something is connected.
  const views = $derived(VIEWS.filter(([k]) => k !== 'working' || accounts.length || items.some((i) => i.state === 'working')));
  const parts = $derived(GROUPS.map((_, g) => list.filter((i) => group(i, now) === g)));
  const place = (i: Item) => lists.find((l) => l.id === i.list && `list:${l.id}` !== view)?.name ?? (i.kind === 'own' ? '' : origin(i));
  const grouped = $derived(view === 'you' && !search.trim());
  /** Where a new task would show. Elsewhere there is no add bar. */
  const canAdd = $derived((view === 'you' || view === 'from:own' || view.startsWith('list:')) && !search.trim());
  const days = $derived([['Today', 0], ['Tomorrow', 1]].map(([name, n]) => [name, boxes({ due: morning(Number(n), now), allDay: true })[0]] as [string, string]));
  const EMPTY: Record<string, string> = {
    you: 'Nothing needs you right now.',
    working: 'Nothing is handed off.',
    later: 'Nothing snoozed.',
    done: 'Nothing finished yet.',
  };

  function say(text: string, undo?: () => void) {
    toast = { text, undo };
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (toast = undefined), undo ? 7000 : 4000);
  }

  async function reload() {
    [items, lists, accounts, ai, sync, trial] = await Promise.all([api.items(), api.lists(), api.accounts(), api.aiStatus(), api.syncStatus(), api.trial()]);
    voice = await api.voiceStatus().catch(() => undefined);
    update = await api.pendingUpdate().catch(() => undefined);
    now = Date.now();
    if (selected) history = await api.history(selected);
  }
  /** Runs a change, then shows the database as it now is. */
  async function change(work: () => Promise<unknown>) {
    try {
      await work();
      await reload();
      return true;
    } catch (e) {
      say(`That did not save: ${e}`);
      return false;
    }
  }

  async function select(id: string) {
    selected = id;
    history = [];
    if (!id) return;
    try {
      const h = await api.history(id);
      if (selected === id) history = h;
    } catch (e) {
      say(`Could not read this task's history: ${e}`);
    }
  }
  function show(v: View) {
    view = v;
    search = '';
    finding = dropping = menu = false;
    if (!wide()) void select('');
  }

  async function add(e: SubmitEvent) {
    e.preventDefault();
    const text = title;
    if (!text.trim()) return;
    const when = dueFrom(due, '');
    const list = view.startsWith('list:') ? view.slice(5) : null;
    // Empty at once and still in the box, so the next task can be typed straight away.
    title = due = '';
    picking = false;
    addBox?.focus();
    let made: Item | undefined;
    const ok = await change(async () => {
      made = await api.add(text);
      if (list || when.due != null) await api.edit(made.id, { ...made, ...when, list });
    });
    if (!ok) return void (title ||= text);
    fresh = made!.id;
    await tick();
    document.querySelector('.row.fresh')?.scrollIntoView({ block: 'nearest' });
  }
  async function pick() {
    picking = true;
    await tick();
    const box = document.querySelector<HTMLInputElement>('.new input[type=date]');
    box?.focus();
    try {
      box?.showPicker();
    } catch {
      // Not every system lets the app open it. The box itself still does.
    }
  }
  async function addList(e: SubmitEvent) {
    e.preventDefault();
    if (!listName.trim()) return;
    let made: List | undefined;
    if (!(await change(async () => (made = await api.addList(listName))))) return;
    listName = '';
    naming = false;
    show(`list:${made!.id}`);
  }
  async function nameList() {
    naming = true;
    await tick();
    listBox?.focus();
  }
  async function remove(i: Item) {
    if (!(await change(async () => { await api.remove(i.id); selected = ''; }))) return;
    say('Task deleted');
  }
  async function finish(i: Item) {
    const at = list.findIndex((o) => o.id === i.id);
    const next = list[at + 1] ?? list[at - 1];
    if (!(await change(() => api.finish(i.id)))) return;
    say('Marked done', () => void change(() => api.reopen(i.id)).then((ok) => void (ok && select(i.id))));
    if (selected === i.id) await select(wide() && next ? next.id : '');
  }
  async function snooze(i: Item, until: number | null) {
    if (!(await change(() => api.snooze(i.id, until))) || until == null) return;
    say(`Back ${full(until, now)}`, () => void change(() => api.snooze(i.id, null)));
  }

  async function draft(id: string) {
    const wish = typed[id] ?? '';
    drafting[id] = true;
    try {
      await api.draftReply(id, wish);
      if (typed[id] === wish) typed[id] = '';
      await reload();
    } catch (e) {
      say(`No reply was written: ${e}`);
    }
    drafting[id] = false;
  }

  async function find() {
    finding = !finding;
    search = '';
    await tick();
    findBox?.focus();
  }
  async function toAdd() {
    if (!canAdd) show('you');
    await tick();
    addBox?.focus();
  }
  function keys(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      finding = menu = false;
      search = '';
      if (e.target === addBox) addBox?.blur();
      return;
    }
    const mod = e.metaKey || e.ctrlKey;
    if (mod && (e.key === 'n' || e.key === 'f')) {
      e.preventDefault();
      if (e.key === 'n') return void toAdd();
      if (view === 'connections') view = 'you';
      if (!finding) void find();
      return;
    }
    if (mod || e.altKey || view === 'connections' || /^(INPUT|TEXTAREA|SELECT)$/.test((e.target as Element).tagName)) return;
    if (e.key === 'j' || e.key === 'k') {
      const at = list.findIndex((i) => i.id === selected) + (e.key === 'j' ? 1 : -1);
      const to = list[Math.max(0, Math.min(list.length - 1, at))];
      if (to) void select(to.id);
    } else if (e.key === 'x' && current && !locked && current.state !== 'done') void finish(current);
  }

  async function start() {
    problem = '';
    try {
      await reload();
      loaded = true;
      if (wide() && list[0]) await select(list[0].id);
    } catch (e) {
      problem = String(e);
    }
  }
  void start();
  // Mail is read in the background; this says when there may be something new.
  void listen('changed', () => reload().catch(() => {}));
  // A device that waits to be let in should not wait for the next round.
  $effect(() => {
    const look = () => void api.syncLook(document.visibilityState === 'visible' && document.hasFocus()).catch(() => {});
    look();
    for (const e of ['focus', 'blur']) addEventListener(e, look);
    document.addEventListener('visibilitychange', look);
    return () => {
      for (const e of ['focus', 'blur']) removeEventListener(e, look);
      document.removeEventListener('visibilitychange', look);
    };
  });
  $effect(() => {
    const t = setInterval(() => (now = Date.now()), 60_000);
    return () => clearInterval(t);
  });
  // The iPhone lays its keyboard over the page and pushes the page up. This makes the page as tall as what is left
  // instead, so the box being typed in and the list are both in sight.
  $effect(() => {
    const seen = visualViewport;
    if (!seen || !matchMedia('(pointer:coarse)').matches) return;
    const root = document.documentElement;
    const fit = () => {
      if (seen.scale > 1.01) return;
      const covered = root.clientHeight - seen.height;
      root.classList.toggle('typing', covered > 120);
      root.style.setProperty('--covered', covered > 120 ? `${covered}px` : '0px');
      if (covered > 120) scrollTo(0, 0);
    };
    seen.addEventListener('resize', fit);
    seen.addEventListener('scroll', fit);
    return () => {
      seen.removeEventListener('resize', fit);
      seen.removeEventListener('scroll', fit);
    };
  });
</script>

<svelte:window onkeydown={keys} />

{#snippet row(i: Item)}
  <div class={['row', { on: i.id === selected, fresh: i.id === fresh }]}>
  {#if i.kind === 'own'}
    <button disabled={locked} class={['tick', { ticked: i.state === 'done' }]} aria-label={i.state === 'done' ? `Reopen ${i.title}` : `Mark ${i.title} done`}
      onclick={() => (i.state === 'done' ? void change(() => api.reopen(i.id)) : void finish(i))}><Icon name="check" size={14} /></button>
  {/if}
  <button class="pick" aria-current={i.id === selected} onclick={() => select(i.id)}>
    {#if i.kind !== 'own'}<Medallion icon={look(i)[0]} hue={look(i)[1]} />{/if}
    <span>
      <b>{i.title}</b>
      <small>
        {place(i)}{#if i.state === 'done'}{place(i) && ' · '}Done {day(i.doneAt ?? i.activityAt, now)}
        {:else if (i.snoozeUntil ?? 0) > now}{place(i) && ' · '}Back {full(i.snoozeUntil!, now)}
        {:else if i.due != null}{place(i) && ' · '}<span class={{ late: soon(i.due, now) }}>{dueText(i, now)}</span>{/if}
        {#if i.steps.length}{(place(i) || i.due != null) && ' · '}{i.steps.filter((s) => s.done).length} of {i.steps.length} steps{/if}
      </small>
    </span>
  </button>
  {#if i.state !== 'done'}
    <button class={['fav', { star: i.priority === 1 }]} disabled={locked} aria-pressed={i.priority === 1} aria-label="Star {i.title}" title="Important"
      onclick={() => change(() => api.edit(i.id, { ...i, priority: i.priority === 1 ? 3 : 1 }))}><Icon name="star" size={17} duo={i.priority === 1} /></button>
  {/if}
  </div>
{/snippet}

{#if sync?.wanting[0]}{#key sync.wanting[0].id}<Wanting one={sync.wanting[0]} {reload} />{/key}{/if}
<div id="shell" inert={!!sync?.wanting.length} class={{ drawer: menu, open: view !== 'connections' && !!current, news: (update && update.version !== later) || untold }}>
  {#if update && update.version !== later}<UpdateBanner {update} onlater={() => (later = update!.version)} />
  {:else if untold}
    <div id="news" class="panel">
      <p role="status">When something fails, TimeBox sends Turtlebox a short code that says what. It never sends your tasks, your email or who you are.</p>
      <button class="btn" onclick={() => told(true)}>OK</button>
      <button class="btn" onclick={() => told(false)}>Don't send</button>
    </div>
  {/if}
  <aside id="nav" class="panel">
    <div class="brand"><button class="btn ico phone" aria-label="Close the menu" onclick={() => (menu = false)}><Icon name="x" /></button><Mark />TimeBox</div>
    <nav aria-label="Main">
      {#snippet link(k: View, name: string, icon: string, count: number)}
        <button class="nav" title={name} aria-current={view === k ? 'page' : undefined} onclick={() => show(k)}>
          <Icon name={icon} size={17} duo={view === k} /><span>{name}</span>{#if count}<i>{count}</i>{/if}
        </button>
      {/snippet}
      {#each views as [k, name, icon]}{@render link(k, name, icon, k === 'done' ? 0 : items.filter((i) => inView(i, k, now)).length)}{/each}
      <div class="lbl">Lists</div>
      {#each lists as l (l.id)}{@render link(`list:${l.id}`, l.name, 'list', items.filter((i) => inView(i, `list:${l.id}`, now)).length)}{/each}
      {#if naming}
        <form class="slot" onsubmit={addList}><input placeholder="List name" aria-label="List name" autocomplete="off" bind:this={listBox} bind:value={listName} onblur={() => !listName.trim() && (naming = false)} /></form>
      {:else if !locked}<button class="nav" title="New list" onclick={nameList}><Icon name="plus" size={17} /><span>New list</span></button>{/if}
      {#if from.length}<div class="lbl">Where it came from</div>{/if}
      {#each from as [k, name, icon] (k)}{@render link(`from:${k}`, name, icon, items.filter((i) => inView(i, `from:${k}`, now)).length)}{/each}
      {@render link('connections', 'Connections', 'plugs', 0)}
    </nav>
    {#if google && !locked && loaded && !accounts.length && view !== 'connections'}
      <button class="btn connect" onclick={() => show('connections')}><Icon name="envelope" size={16} />Connect Gmail</button>
    {/if}
    {#if trial}
      <button class={['nav', 'trial', { soon: trial.daysLeft <= 3 }]} title={trialText(trial)} onclick={() => show('connections')}><Icon name="timer" size={17} /><span>{trialText(trial)}</span></button>
    {/if}
  </aside>

  {#if menu}<button class="scrim phone" tabindex="-1" aria-hidden="true" onclick={() => (menu = false)}></button>{/if}
  {#if view === 'connections'}
    <Connections {accounts} {ai} {voice} {sync} {trial} {now} {change} updates={update !== undefined} />
  {:else}
    <section id="left" class="panel" aria-label="Tasks">
      <div class="lhead">
        <button class="btn ico phone" aria-label="Lists and connections" onclick={() => (menu = true)}><Icon name="list" /></button>
        <h1>{heading}</h1>
        <button class="btn ico" aria-label="Search tasks" aria-expanded={finding} onclick={find}><Icon name="magnifying-glass" /></button>
      </div>
      {#if finding}<div class="slot"><input type="search" placeholder="Search tasks" aria-label="Search tasks" bind:this={findBox} bind:value={search} /></div>{/if}
      <div id="list">
        {#if problem}
          <p class="empty">Your tasks could not be opened: {problem}.</p>
          <p class="slot"><button class="btn" onclick={start}>Try again</button></p>
        {:else if loaded && !list.length}
          <p class="empty">{search.trim() ? 'No task matches that search.' : (EMPTY[view] ?? 'No open tasks from here.')}</p>
        {:else if grouped}
          {#each GROUPS as name, g}
            {#if parts[g]?.length}<h2>{name}</h2>{#each parts[g] as i (i.id)}{@render row(i)}{/each}{/if}
          {/each}
        {:else}
          {#each list as i (i.id)}{@render row(i)}{/each}
        {/if}
        {#if view.startsWith('list:') && !locked}
          <p class="drop">
            {#if dropping}<span>Delete this list? Its tasks stay.</span>
              <button class="btn" onclick={async () => { const id = view.slice(5); if (await change(() => api.removeList(id))) show('you'); }}>Delete</button><button class="btn" onclick={() => (dropping = false)}>Keep it</button>
            {:else}<button class="more" onclick={() => (dropping = true)}>Delete list</button>{/if}
          </p>
        {/if}
      </div>
      {#if locked}
        <p class="slot fine over">Your 14-day trial has ended, so TimeBox is view only. You can still look at everything and export it.</p>
      {:else if canAdd}
        <form class="new" onsubmit={add} onfocusin={() => (adding = true)} onfocusout={(e) => (adding = e.currentTarget.contains(e.relatedTarget as Node | null))}>
          <div class="line">
            <Icon name="plus" size={18} />
            <input placeholder="Add a task" aria-label="Add a task" autocomplete="off" enterkeyhint="enter" bind:this={addBox} bind:value={title} />
            {#if voice?.on}<Mic onsaid={(t) => { title = joined(title, t.replace(/\.$/, '')); addBox?.focus(); }} onproblem={say} />{/if}
          </div>
          {#if adding || title || due || picking}
            <!-- Pressing a day must not take the person out of the box, which would close the keyboard. -->
            <div class="days" role="group" aria-label="Due">
              {#each days as [name, date]}
                <button type="button" class="day" aria-pressed={due === date} onmousedown={(e) => e.preventDefault()} onclick={() => { due = due === date ? '' : date; picking = false; }}>{name}</button>
              {/each}
              {#if picking}<input type="date" aria-label="Due date" bind:value={due} onblur={() => (picking = !!due)} />
              {:else}<button type="button" class="day" onmousedown={(e) => e.preventDefault()} onclick={pick}>Pick a date</button>{/if}
            </div>
          {/if}
        </form>
      {/if}
    </section>
    {#if current}
      {#key current.id}
      <Task
        item={current} {locked} canSpeak={!!voice?.on} onproblem={say} {history} {lists} {now} canDraft={!!ai?.on} drafting={!!drafting[current.id]}
        ondraft={() => draft(current.id)}
        onsavedraft={(body) => change(() => api.saveDraft(current.id, body))}
        onsent={async (to) => {
          const { id } = current;
          await reload();
          say(`Sent to ${to}, and marked done`, () => void change(() => api.reopen(id)).then((ok) => void (ok && select(id))));
        }}
        online={!!sync?.members.some((m) => m.role === 'ai')} onshare={(on) => change(() => api.share(current.id, on))}
        bind:typed={() => typed[selected] ?? '', (v) => (typed[selected] = v)}
        onback={() => select('')}
        onnote={(text) => change(() => api.note(current.id, text))}
        onfinish={() => finish(current)}
        onedit={(e) => change(() => api.edit(current.id, e))}
        onremove={() => remove(current)}
        onstep={(t) => change(() => api.addStep(current.id, t))}
        oncheck={(s, d) => change(() => api.checkStep(s, d))}
        onunstep={(s) => change(() => api.removeStep(s))}
        onreopen={() => change(() => api.reopen(current.id))}
        onsnooze={(until) => snooze(current, until)}
      />
      {/key}
    {:else}
      <main id="right" class="panel" aria-label="Task">{#if items.length}<p class="empty">Pick a task to see its history.</p>{/if}</main>
    {/if}
  {/if}

  <nav id="tabs" aria-label="Views">
    {#each views as [k, name, icon]}
      <button aria-current={view === k ? 'page' : undefined} onclick={() => show(k)}><Icon name={icon} size={22} duo={view === k} />{name}</button>
    {/each}
  </nav>
</div>

{#if toast}
  <div id="toast" role="status"><span>{toast.text}</span>{#if toast.undo}<button onclick={() => { toast?.undo?.(); toast = undefined; }}>Undo</button>{/if}</div>
{/if}
