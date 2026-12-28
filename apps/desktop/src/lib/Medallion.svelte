<script lang="ts">
  import Icon from './Icon.svelte';
  let { icon, hue, big = false }: { icon: string; hue: number; big?: boolean } = $props();
</script>

<span class={["med", { big }]} style="--h:{hue}"><Icon name={icon} size={big ? 21 : 18} duo /></span>
