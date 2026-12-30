<script lang="ts">
  import { api, type Wanting } from './api';

  /** A device that signed in and wants the tasks of this one. */
  let { one, reload }: { one: Wanting; reload: () => Promise<unknown> } = $props();
  let busy = $state('');
  let error = $state('');

  async function during(what: string, work: () => Promise<unknown>) {
    busy = what;
    error = '';
    try {
      await work();
    } catch (e) {
      error = String(e);
    }
    busy = '';
    await reload();
  }
</script>

<div class="veil">
  <div id="wanting" class="panel" role="alertdialog" aria-modal="true" aria-labelledby="wants" aria-describedby="why">
    <h2 id="wants">{one.name || 'A device'} wants to sync your tasks</h2>
    <p id="why">It signed in with your account. Allow it only if it is yours and shows this same number:</p>
    <p class="secret">{one.number}</p>
    <div class="acts">
      <button class="btn" disabled={!!busy} onclick={() => during('Refusing…', () => api.syncRefuse(one.id))}>Don't allow</button>
      <button class="btn pri" disabled={!!busy} onclick={() => during('Allowing…', () => api.syncAllow(one.id, one.number))}>{busy || 'Allow'}</button>
    </div>
    {#if error}<p class="fine late" role="alert">{error}</p>{/if}
  </div>
</div>
