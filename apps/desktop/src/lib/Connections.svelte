<script lang="ts">
  import Medallion from './Medallion.svelte';
  const PLAN = [
    { title: 'Mail', list: [
      { name: 'Gmail', icon: 'envelope', hue: 8, text: 'Turns emails that need you into tasks' },
      { name: 'Any other mailbox', icon: 'envelope', hue: 262, text: 'Any provider with standard mail access' },
    ] },
    { title: 'AI services', list: [
      { name: 'Claude', icon: 'robot', hue: 24, text: 'Chats and projects add tasks and read your replies' },
      { name: 'Another AI service', icon: 'sparkle', hue: 222, text: 'Anything that can take a task and report back' },
    ] },
  ];
</script>

<main id="conns" aria-label="Connections">
  <div>
    <h1>Connections</h1>
    <p>Nothing can be connected in this early version yet. These are the services being built.</p>
    <div class="cards">
      {#each PLAN as p}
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
