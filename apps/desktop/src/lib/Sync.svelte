<script module lang="ts">
  /** Shown once, so it has to survive a look at another screen. */
  let recovery = $state('');
</script>

<script lang="ts">
  import { api, type Sync } from './api';
  import Icon from './Icon.svelte';
  import Medallion from './Medallion.svelte';
  import { full } from './tasks';

  let { sync, locked, now, reload }: { sync: Sync; locked: boolean; now: number; reload: () => Promise<unknown> } = $props();

  /** What the person is in the middle of. */
  let at = $state<'' | 'join' | 'recover' | 'add' | 'leave' | 'end' | 'ai'>('');
  let code = $state('');
  let busy = $state('');
  let error = $state('');
  let removing = $state('');
  let copied = $state('');
  let guest = $state<{ name: string; site: string }>();
  const devices = $derived(sync.members.filter((m) => m.role === 'device'));
  const ais = $derived(sync.members.filter((m) => m.role === 'ai'));

  function go(to: typeof at) {
    at = to;
    code = error = removing = '';
    guest = undefined;
  }
  /** Runs one thing the service has to answer. `what` says it is running. */
  async function during(what: string, work: () => Promise<unknown>, stay = false) {
    busy = what;
    error = '';
    try {
      await work();
      if (!stay) go('');
    } catch (e) {
      error = String(e);
    }
    busy = '';
    await reload();
  }
  async function copy(text: string) {
    await navigator.clipboard.writeText(text);
    copied = text;
    setTimeout(() => (copied = ''), 2000);
  }
  const start = () => during('Turning on…', async () => (recovery = await api.syncStart()));
  function send(e: SubmitEvent) {
    e.preventDefault();
    if (!code.trim() || busy) return;
    if (at === 'recover') void during('Getting your tasks…', () => api.syncRecover(code));
    else if (at === 'add') void during('Adding it…', () => api.syncAdd(code));
    else void during('Looking…', async () => (guest = await api.aiAsking(code)), true);
  }
</script>

{#snippet ask(label: string, button: string, hint: string)}
  <form class="acts code" onsubmit={send}>
    <input aria-label={label} placeholder={hint} autocomplete="off" autocapitalize="characters" spellcheck="false" bind:value={code} />
    <button class="btn" type="submit" disabled={!!busy}>{busy || button}</button>
    <button class="btn" type="button" onclick={() => go('')}>Cancel</button>
  </form>
{/snippet}

<section class="panel">
  <h2>Your devices</h2>
  <div class="svc">
    <Medallion icon="arrows-clockwise" hue={200} big />
    <div><b>Sync</b>The same tasks on all your computers</div>
    {#if sync.problem}<span class="chip warn">Problem</span>{:else if sync.on}<span class="chip ok">On</span>{/if}
  </div>
  {#if recovery}
    <p class="fine"><b>Write down your recovery code and keep it somewhere safe.</b> It is the only way back to your tasks if you lose all your devices. TimeBox can't show it again, and nobody can look it up for you.</p>
    <p class="secret">{recovery}</p>
    <div class="acts">
      <button class="btn" onclick={() => copy(recovery)}><Icon name={copied === recovery ? 'check' : 'copy'} />{copied === recovery ? 'Copied' : 'Copy'}</button>
      <button class="btn" onclick={() => (recovery = '')}>I have saved it</button>
    </div>
  {:else if sync.on}
    <p class="fine">{sync.syncedAt ? `Synced ${full(sync.syncedAt, now).replace('Today', 'today')}.` : 'Syncing for the first time…'} Only your devices can read your tasks{ais.length ? ', except those you share with an AI' : ''}. What your emails say is never sent.</p>
    {#each devices as d (d.id)}
      <div class="acts who">
        {#if removing === d.id}
          <span>Remove {d.name}? It keeps the tasks it has now and gets nothing new.</span>
          <button class="btn" disabled={!!busy} onclick={() => during('Removing…', () => api.syncRemove(d.id))}>{busy || 'Remove'}</button><button class="btn" onclick={() => go('')}>Keep it</button>
        {:else}
          <span><b>{d.name}</b>{d.here ? ', this computer' : `, since ${full(d.since, now).replace('Today', 'today')}`}</span>
          {#if !d.here}<button class="btn" aria-label="Remove {d.name}" onclick={() => { go(''); removing = d.id; }}>Remove</button>{/if}
        {/if}
      </div>
    {/each}
    {#if at === 'add'}
      <p class="fine">On the other device, open Connections and choose “Link to my other device”. Type the code it shows here.</p>
      {@render ask('Code from the other device', 'Add it', 'XXXX-XXXX-XXXX-XXXX')}
    {:else if at === 'leave' || at === 'end'}
      <div class="acts">
        <span>{devices.length < 2 || at === 'end' ? `Turn sync off ${devices.length < 2 ? '' : 'on every device '}and delete everything the sync service has? Your tasks stay on ${devices.length < 2 ? 'this computer' : 'each device'}, and your recovery code stops working.` : 'Turn sync off on this computer? Its tasks stay here. Your other devices go on without it.'}</span>
        <button class="btn" disabled={!!busy} onclick={() => during('Turning off…', at === 'end' ? api.syncEnd : api.syncLeave)}>{busy || 'Turn off'}</button><button class="btn" onclick={() => go('')}>Keep it on</button>
      </div>
    {:else}
      <div class="acts">
        <button class="btn" onclick={() => go('add')}><Icon name="plus" />Add a device</button>
        <button class="btn" onclick={() => go('leave')}>Turn off{devices.length < 2 ? '' : ' here'}</button>
        {#if devices.length > 1}<button class="btn" onclick={() => go('end')}>Turn off everywhere</button>{/if}
      </div>
    {/if}
    {#if sync.leftOut}<p class="fine">A very long note could not be synced. It is still on the device where you wrote it.</p>{/if}
  {:else if sync.code}
    <p class="fine">On a device that already syncs, open Connections, choose “Add a device” and type this code. It works for 10 minutes. Don't show it to anyone else.</p>
    <p class="secret">{sync.code}</p>
    <div class="acts"><span role="status">Waiting for your other device…</span><button class="btn" onclick={() => during('', api.syncStopAsking)}>Cancel</button></div>
  {:else if at === 'recover'}
    <p class="fine">Type the recovery code you saved when you turned sync on.</p>
    {@render ask('Recovery code', 'Get my tasks', 'XXXX-XXXX-…')}
  {:else}
    <p class="fine">Your tasks are locked on this computer before they are sent, so only your devices can read them. What your emails say is never sent.</p>
    <div class="acts">
      <button class="btn" disabled={!!busy} onclick={start}>{busy || 'Turn on sync'}</button>
      <button class="btn" disabled={!!busy} onclick={() => during('Getting a code…', api.syncAsk)}>Link to my other device</button>
      <button class="btn" disabled={!!busy} onclick={() => go('recover')}>Use a recovery code</button>
    </div>
  {/if}
  {#if (at !== 'ai' && error) || sync.problem}<p class="fine late" role="alert">{(at !== 'ai' && error) || sync.problem}</p>{/if}

  <div class="svc"><Medallion icon="cloud" hue={24} big /><div><b>Claude on the web and your phone</b>Any chat or project can add tasks and read your answers</div>{#if ais.length}<span class="chip ok">On</span>{/if}</div>
  {#if !sync.on}
    <p class="fine">Turn on sync first. Claude reaches your tasks through it.</p>
  {:else}
    <p class="fine">Claude sees the tasks it adds and the ones you share with it, and nothing else. The sync service can read those tasks while it answers Claude.</p>
    {#each ais as a (a.id)}
      <div class="acts who">
        {#if removing === a.id}
          <span>Disconnect {a.name}? It can't see or add tasks any more. Its tasks stay.</span>
          <button class="btn" disabled={!!busy} onclick={() => during('Disconnecting…', () => api.aiDisconnect(a.id))}>{busy || 'Disconnect'}</button><button class="btn" onclick={() => go('')}>Keep it</button>
        {:else}
          <span><b>{a.name}</b>, since {full(a.since, now).replace('Today', 'today')}</span>
          <button class="btn" aria-label="Disconnect {a.name}" onclick={() => { go(''); removing = a.id; }}>Disconnect</button>
        {/if}
      </div>
    {/each}
    {#if at === 'ai' && guest}
      <div class="acts">
        <span>Let <b>{guest.name}</b> at <b>{guest.site}</b> see and add shared tasks? Only say yes if you are connecting it right now.</span>
        <button class="btn" disabled={!!busy} onclick={() => during('Connecting…', api.aiConnect)}>{busy || 'Let it in'}</button><button class="btn" onclick={() => go('')}>No</button>
      </div>
    {:else if at === 'ai'}
      <p class="fine">In Claude, open Settings, then Connectors, and add a custom connector with this address. Then type the code Claude's page shows.</p>
      <div class="acts"><code>{sync.address}</code><button class="btn" onclick={() => copy(sync.address)}><Icon name={copied === sync.address ? 'check' : 'copy'} />{copied === sync.address ? 'Copied' : 'Copy address'}</button></div>
      {@render ask("Code from the AI's page", 'Continue', 'XXXX-XXXX')}
    {:else if !locked}
      <div class="acts"><button class="btn" onclick={() => go('ai')}>Connect an AI</button></div>
    {/if}
    {#if at === 'ai' && error}<p class="fine late" role="alert">{error}</p>{/if}
  {/if}
</section>
