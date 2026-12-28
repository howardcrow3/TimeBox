<script lang="ts">
  import icons from './icons.json';
  let { name, size = 16, duo = false }: { name: string; size?: number; duo?: boolean } = $props();
  type Paths = [string, (string | number)?][];
  const paths = $derived((icons as unknown as Record<string, { r: Paths; d: Paths }>)[name]?.[duo ? 'd' : 'r'] ?? []);
</script>

<svg width={size} height={size} viewBox="0 0 256 256" fill="currentColor" aria-hidden="true">
  {#each paths as [d, opacity]}<path {d} {opacity} />{/each}
</svg>
