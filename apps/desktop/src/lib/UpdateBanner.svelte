<script lang="ts">
  import { api, type Update } from './api';

  let { update, onlater }: { update: Update; onlater: () => void } = $props();
  let busy = $state(false);
  let error = $state('');

  async function install() {
    busy = true;
    error = '';
    try {
      await api.installUpdate();
    } catch (e) {
      error = String(e);
    }
    busy = false;
  }
</script>

<div id="news" class="panel">
  <p role="status">{busy ? 'Downloading the update. TimeBox restarts when it is ready.' : error || `TimeBox ${update.version} is available.`}</p>
  <button class="btn" disabled={busy} onclick={install}>{error ? 'Try again' : 'Install and restart'}</button>
  <button class="btn" disabled={busy} onclick={onlater}>Later</button>
</div>
