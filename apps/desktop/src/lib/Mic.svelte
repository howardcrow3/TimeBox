<script module lang="ts">
  /** Stops a little before the recording is full. */
  const LONGEST = 120;
</script>

<script lang="ts">
  import { onDestroy } from 'svelte';
  import { api } from './api';
  import Icon from './Icon.svelte';

  /** `onsaid` gets the words. Nothing is saved or sent until the person does that. */
  let { onsaid, onproblem }: { onsaid: (text: string) => void; onproblem: (why: string) => void } = $props();
  let doing = $state<'' | 'starting' | 'listening' | 'writing'>('');
  let seconds = $state(0);
  let gone = false;

  async function start() {
    doing = 'starting';
    try {
      await api.listen();
      if (gone) return void api.heard(false);
      seconds = 0;
      doing = 'listening';
    } catch (e) {
      doing = '';
      onproblem(String(e));
    }
  }
  async function stop(keep = true) {
    if (doing !== 'listening') return;
    doing = 'writing';
    try {
      const text = await api.heard(keep);
      if (text) onsaid(text);
      else if (keep) onproblem('TimeBox could not make out any words. Try again.');
    } catch (e) {
      onproblem(String(e));
    }
    doing = '';
  }
  $effect(() => {
    if (doing !== 'listening') return;
    const t = setInterval(() => ++seconds >= LONGEST && void stop(), 1000);
    return () => clearInterval(t);
  });
  onDestroy(() => {
    gone = true;
    if (doing === 'listening') void api.heard(false);
  });
</script>

<svelte:window onkeydowncapture={(e) => { if (e.key === 'Escape' && doing === 'listening') { e.stopPropagation(); void stop(false); } }} />

<button
  type="button" class={['mic', { on: doing === 'listening' }]} disabled={doing === 'starting' || doing === 'writing'}
  aria-label={doing === 'listening' ? 'Stop and write it down' : 'Speak'} title={doing === 'listening' ? 'Stop and write it down (Esc throws it away)' : doing ? 'One moment' : 'Speak'}
  onclick={() => (doing ? stop() : start())}
><Icon name="microphone" size={18} duo={doing === 'listening'} /><span role="status">{doing === 'listening' ? `Listening ${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}` : doing === 'writing' ? 'Writing it down…' : ''}</span></button>
