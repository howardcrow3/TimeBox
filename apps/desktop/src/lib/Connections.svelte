<script lang="ts">
  import { type Account, api } from './api';
  import Icon from './Icon.svelte';
  import Medallion from './Medallion.svelte';
  import { full } from './tasks';

  let { accounts, now, change }: { accounts: Account[]; now: number; change: (work: () => Promise<unknown>) => Promise<boolean> } = $props();

  let available = $state<boolean>();
  let waiting = $state(false);
  let cancelled = false;
  let checking = $state(false);
  let error = $state('');
  let leaving = $state('');
  void api.googleAvailable().then((a) => (available = a));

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

  const LATER = [
    { title: 'AI services', list: [
      { name: 'Turtlebox local model', icon: 'sparkle', hue: 40, text: 'Finds tasks and drafts replies on this computer. Shared with Golden and CeeVee' },
      { name: 'Claude', icon: 'robot', hue: 24, text: 'Chats and projects add tasks and read your replies' },
    ] },
  ];
</script>

<main id="conns" aria-label="Connections">
  <div>
    <h1>Connections</h1>
    <p>TimeBox works without any of these. Connect a service and its tasks join your list.</p>
    <div class="cards">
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
              <button class="btn" disabled={checking} onclick={check}><Icon name="arrows-clockwise" />{checking ? 'Checking…' : 'Check now'}</button>
              <button class="btn" onclick={() => (leaving = a.id)}>Sign out</button>
            {/if}
          </div>
        {/each}
        {#if !accounts.length}
          <div class="svc"><Medallion icon="envelope" hue={8} big /><div><b>Gmail</b>Emails you star become tasks, with the whole conversation</div></div>
        {/if}
        {#if available}
          <p class="fine">TimeBox asks for read-only access: it can't send, change or delete anything, and you can remove access at any time in your Google account.</p>
          {#if !accounts.length}
            <p class="fine"><b>Google will say it has not verified TimeBox yet.</b> It is safe to continue. On that screen, click “Advanced”, then “Go to TimeBox (unsafe)”.</p>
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
          <p class="fine">This early version can't sign in to Google yet.</p>
        {/if}
        {#if error}<p class="fine late" role="alert">{error}</p>{/if}
      </section>
      {#each LATER as p}
        <section class="panel">
          <h2>{p.title}</h2>
          {#each p.list as s}
            <div class="svc"><Medallion icon={s.icon} hue={s.hue} big /><div><b>{s.name}</b>{s.text}</div><span class="chip">Not built yet</span></div>
          {/each}
        </section>
      {/each}
    </div>
  </div>
</main>
