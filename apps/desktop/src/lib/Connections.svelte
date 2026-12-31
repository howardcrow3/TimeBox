<script lang="ts">
  import { getVersion } from '@tauri-apps/api/app';
  import { type Account, type Ai, type Claude, type Desk, type Sync as Status, type Trial, api } from './api';
  import Icon from './Icon.svelte';
  import Medallion from './Medallion.svelte';
  import Sync from './Sync.svelte';
  import { full } from './tasks';

  let { accounts, ai, voice, sync, trial, now, change, updates }: { accounts: Account[]; ai: Ai | undefined; voice: Ai | undefined; sync: Status | undefined; trial: Trial | undefined; now: number; updates: boolean; change: (work: () => Promise<unknown>) => Promise<boolean> } = $props();

  let available = $state<boolean>();
  let waiting = $state(false);
  let cancelled = false;
  let checking = $state(false);
  let error = $state('');
  let leaving = $state('');
  void api.googleAvailable().then((a) => (available = a));
  let version = $state('');
  let looked = $state('');
  let looking = $state(false);
  /** Not on a phone. */
  let desk = $state<Desk>();
  let deskError = $state('');
  let claude = $state<Claude>();
  let claudeSays = $state('');
  void api.claude().then((c) => (claude = c), () => {});

  const apps = [['desktop', 'Claude Desktop'], ['code', 'Claude Code']] as const;
  async function setClaude(app: 'desktop' | 'code', name: string, on: boolean) {
    try {
      await api.setClaude(app, on);
      const how = app === 'code' ? 'Start a new session in Claude Code' : 'Quit Claude Desktop and open it again';
      claudeSays = `${how} to ${on ? 'use TimeBox there' : 'finish this'}.`;
    } catch (e) {
      claudeSays = String(e);
    }
    claude = await api.claude();
  }
  void api.desk().then((d) => (desk = d), () => {});

  let problems = $state<{ on: boolean }>();
  void api.problems().then((p) => (problems = p), () => {});
  async function setProblems(on: boolean) {
    await api.setProblems(on).catch(() => {});
    problems = await api.problems();
  }

  async function set(work: Promise<void>) {
    deskError = '';
    await work.catch((e) => (deskError = `That did not work: ${e}`));
    desk = await api.desk();
  }
  let exporting = $state(false);
  let exported = $state('');
  async function save() {
    exporting = true;
    exported = '';
    try {
      exported = await api.export();
    } catch (e) {
      exported = String(e);
    }
    exporting = false;
  }
  void getVersion().then((v) => (version = v));

  async function look() {
    looking = true;
    looked = '';
    try {
      // The banner says what was found.
      if (!(await api.checkUpdate())) looked = 'This is the newest version.';
    } catch (e) {
      looked = String(e);
    }
    looking = false;
  }

  async function signIn() {
    waiting = true;
    cancelled = false;
    error = '';
    try {
      await api.connectGoogle();
    } catch (e) {
      if (!cancelled) error = String(e);
    }
    waiting = false;
    await change(async () => {});
  }
  async function check() {
    checking = true;
    await change(api.checkMail);
    checking = false;
  }
  async function leave(id: string) {
    leaving = '';
    error = '';
    // The account is gone from here even when Google could not be told, so always read the list again.
    await change(() => api.disconnect(id).catch((e) => (error = String(e))));
  }

  let turning = $state<Record<string, boolean>>({});
  let stopping = $state('');
  const size = (bytes: number) => `${(bytes / 1e9).toFixed(1)} GB`;
  async function turn(name: string, work: () => Promise<void>) {
    turning[name] = true;
    // What went wrong is kept with the status, so it is shown from there.
    await change(() => work().catch(() => {}));
    turning[name] = false;
    if (stopping === name) stopping = '';
  }
  const getting = $derived(!!ai?.getting || !!voice?.getting || Object.values(turning).some(Boolean));
  $effect(() => {
    if (!getting) return;
    const t = setInterval(() => void change(async () => {}), 1000);
    return () => clearInterval(t);
  });
</script>

{#snippet model(m: Ai, icon: string, hue: number, name: string, what: string, how: string, turnOn: () => Promise<void>, stop: () => Promise<void>, turnOff: () => Promise<void>)}
  <div class="svc">
    <Medallion {icon} {hue} big />
    <div><b>{name}</b>{what}</div>
    {#if m.problem}<span class="chip warn">Problem</span>{:else if m.on}<span class="chip ok">On</span>{/if}
  </div>
  {#if m.unavailable}
    <p class="fine">{m.unavailable}</p>
  {:else if m.getting}
    <progress aria-label="Download" max={m.sizeBytes} value={m.gotBytes}></progress>
    <div class="acts">
      <span>{m.here ? 'Checking the additional components…' : `Getting additional components: ${size(m.gotBytes)} of ${size(m.sizeBytes)}`}</span>
      <button class="btn" disabled={stopping === name} onclick={() => { stopping = name; void stop(); }}>{stopping === name ? 'Pausing…' : 'Pause'}</button>
    </div>
  {:else if m.on}
    <p class="fine">{how}</p>
    <div class="acts"><button class="btn" disabled={turning[name]} onclick={() => turn(name, turnOff)}>{turning[name] ? 'Turning off…' : 'Turn off'}</button></div>
  {:else}
    <p class="fine">{m.here ? 'It is already on this computer, because another Turtlebox app uses it.' : `It needs ${size(m.sizeBytes)} of additional components, shared with your other Turtlebox apps.`}</p>
    <div class="acts"><button class="btn" aria-label="Turn on {name === 'Voice' ? 'voice' : 'the local model'}" disabled={turning[name]} onclick={() => turn(name, turnOn)}>Turn on</button></div>
  {/if}
  {#if m.problem}<p class="fine late" role="alert">{m.problem}</p>{/if}
{/snippet}

{#snippet standing(trial: Trial)}
  <section class="panel">
    <h2>Your trial and your tasks</h2>
    <div class="svc"><Medallion icon="timer" hue={40} big />
      {#if trial.ended}<div><b>Your 14-day trial has ended</b>TimeBox is view only: you can still look at everything and export it. New email is not read.</div>
      {:else}<div><b>{trial.daysLeft} {trial.daysLeft === 1 ? 'day' : 'days'} left in your free trial</b>Everything is included.</div>{/if}
    </div>
      <p class="fine">Export saves every task, with its history, as a table that opens in Excel, Numbers or Google Sheets.</p>
      <div class="acts"><button class="btn" disabled={exporting} onclick={save}>{exporting ? 'Exporting…' : 'Export my tasks'}</button></div>
      {#if exported}<p class="fine" role="status">{exported}</p>{/if}
  </section>
{/snippet}

<main id="conns" aria-label="Connections">
  <div>
    <h1>Connections</h1>
    <p>TimeBox works without any of these. Connect a service and its tasks join your list.</p>
    <div class="cards">
      <div>
      {#if trial && trial.daysLeft <= 3}{@render standing(trial)}{/if}
      <section class="panel">
        <h2>Mail</h2>
        {#each accounts as a (a.id)}
          <div class="svc">
            <Medallion icon="envelope" hue={8} big />
            <div><b>{a.address}</b>{a.problem || (a.checkedAt ? `Checked ${full(a.checkedAt, now).replace('Today', 'today')}` : 'Not checked yet')}</div>
            <span class={['chip', a.problem ? 'warn' : 'ok']}>{a.problem ? 'Problem' : 'Connected'}</span>
          </div>
          <div class="acts">
            {#if leaving === a.id}
              <span>Sign out of this account? Its tasks stay.</span>
              <button class="btn" onclick={() => leave(a.id)}>Sign out</button><button class="btn" onclick={() => (leaving = '')}>Keep it</button>
            {:else}
              <button class="btn" disabled={checking || trial?.ended} onclick={check}><Icon name="arrows-clockwise" />{checking ? 'Checking…' : 'Check now'}</button>
              <button class="btn" onclick={() => (leaving = a.id)}>Sign out</button>
            {/if}
          </div>
        {/each}
        {#if !accounts.length}
          <div class="svc"><Medallion icon="envelope" hue={8} big /><div><b>Gmail</b>Emails you star become tasks, with the whole conversation</div></div>
        {/if}
        {#if trial?.ended}
          <!-- No new mail is read. -->
        {:else if available}
          <p class="fine">TimeBox asks only to read your mail. It asks again before the first time it sends a reply for you, and it never changes or deletes an email. You can remove access at any time in your Google account.</p>
          {#if !accounts.length}
            <p class="fine"><b>Google will say it has not verified TimeBox yet.</b> It is safe to continue. On that screen, click “Advanced”, then “Go to TimeBox (unsafe)”.</p>
            <p class="fine"><b>Tick every box Google shows.</b> Without the one for your Gmail messages, TimeBox can't connect.</p>
          {/if}
          <div class="acts">
            {#if waiting}
              <span>Waiting for Google. Finish in your browser, or cancel to start over.</span>
              <button class="btn" onclick={() => { cancelled = true; void api.cancelGoogle(); }}>Cancel</button>
            {:else}
              <button class="btn" onclick={signIn}>
                <svg viewBox="0 0 48 48" width="16" height="16" aria-hidden="true">
                  <path fill="#EA4335" d="M24 9.500c3.500 0 6.600 1.200 9.100 3.600l6.800-6.800C35.800 2.400 30.300 0 24 0 14.600 0 6.500 5.400 2.600 13.200l7.900 6.100C12.400 13.600 17.700 9.500 24 9.500z" />
                  <path fill="#4285F4" d="M46.500 24.500c0-1.600-.1-3.100-.4-4.500H24v9h12.700c-.6 3-2.300 5.500-4.800 7.200l7.500 5.800c4.400-4.100 7.100-10.100 7.100-17.500z" />
                  <path fill="#FBBC05" d="M10.500 28.700c-.5-1.400-.8-3-.8-4.700s.3-3.200.8-4.700l-7.900-6.100C.9 16.400 0 20.100 0 24s.9 7.600 2.600 10.800l7.900-6.100z" />
                  <path fill="#34A853" d="M24 48c6.500 0 11.900-2.100 15.900-5.800l-7.500-5.800c-2.100 1.400-4.800 2.300-8.400 2.300-6.300 0-11.600-4.100-13.500-9.800l-7.900 6.100C6.500 42.600 14.600 48 24 48z" />
                </svg>{accounts.length ? 'Sign in with another Google account' : 'Sign in with Google'}</button>
            {/if}
          </div>
        {:else if available === false}
          <p class="fine">This version of TimeBox can't connect to Gmail yet.</p>
        {/if}
        {#if error}<p class="fine late" role="alert">{error}</p>{/if}
      </section>
      {#if sync}<Sync {sync} locked={!!trial?.ended} {now} reload={() => change(async () => {})} />{/if}
      {#if trial && trial.daysLeft > 3}{@render standing(trial)}{/if}
      {#if problems}
        <section class="panel">
          <h2>When something fails</h2>
          <label class="svc"><input type="checkbox" checked={problems.on} onchange={(e) => setProblems(e.currentTarget.checked)} /><span><b>Tell Turtlebox</b>TimeBox sends a short code that says what failed and why, with its version and the kind of device. It never sends your tasks, your email or who you are.</span></label>
          {#if desk}<div class="acts"><button class="btn" onclick={() => api.showLog()}>Show the log</button><span>The full story stays in a file here.</span></div>{/if}
        </section>
      {/if}
      </div>
      <div>
      {#if desk}
      <section class="panel">
        <h2>AI services</h2>
        {#if ai}{@render model(ai, 'sparkle', 40, 'On this computer', 'Finds things to do in new email and drafts replies. Your email is never sent anywhere for this.', accounts.length ? 'It looks through the last week of your inbox, then through each new email.' : 'Connect a mailbox and it will look for things to do there.', api.aiTurnOn, api.aiStop, api.aiTurnOff)}{/if}
        {#if voice}{@render model(voice, 'microphone', 140, 'Voice', 'Speak a task, a note or a reply and it is written down. What you say stays on this computer.', 'Press the microphone where you type. You can change the words before you save or send them.', api.voiceTurnOn, api.voiceStop, api.voiceTurnOff)}{/if}
        <div class="svc"><Medallion icon="robot" hue={24} big /><div><b>Claude on this computer</b>Chats add tasks here and read what you answer</div>{#if claude?.desktop || claude?.code}<span class="chip ok">On</span>{/if}</div>
        {#if claude}
          <p class="fine">This works in Claude Desktop and Claude Code on this computer. Claude can see your tasks and your notes, but not the text of your emails. It reads your answers when you ask it to, or on a schedule you give it.</p>
          <div class="acts">
            {#each apps as [app, name] (app)}
              {#if claude[app] != null}<button class="btn" onclick={() => setClaude(app, name, !claude![app])}>{claude[app] ? 'Turn off' : 'Turn on'} in {name}</button>{/if}
            {/each}
            {#if claude.desktop == null && claude.code == null}<span>Claude is not on this computer. Open it once after you install it, then come back here.</span>{/if}
          </div>
          {#if claudeSays}<p class="fine" role="status">{claudeSays}</p>{/if}
        {/if}
      </section>
        <section class="panel">
          <h2>This computer</h2>
          <label class="svc"><input type="checkbox" checked={desk.reminders} onchange={(e) => set(api.setReminders(e.currentTarget.checked))} /><span><b>Remind me when a task is due</b>At its time, or at 8 in the morning when it has none. TimeBox keeps running after you close its window, so it can.</span></label>
          <label class="svc"><input type="checkbox" checked={desk.login} onchange={(e) => set(api.setLogin(e.currentTarget.checked))} /><span><b>Start TimeBox when I log in</b>It starts without opening its window.</span></label>
          {#if deskError}<p class="fine late" role="alert">{deskError}</p>{/if}
        </section>
      {/if}
      </div>
    </div>
    <div class="fine about">
      <span>TimeBox {version}{import.meta.env.VITE_BUILD ? `, test build ${import.meta.env.VITE_BUILD}` : ''}</span>
      {#if updates}<button class="btn" disabled={looking} onclick={look}>{looking ? 'Checking…' : 'Check for updates'}</button>{/if}
      <span role="status">{looked}</span>
    </div>
  </div>
</main>
