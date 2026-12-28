import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite';

// `tauri ios dev` serves the page to the phone over the network and says on which address.
const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  server: { port: 5174, strictPort: true, host: host || false, watch: { ignored: ['**/src-tauri/**'] } },
  build: { target: 'safari16' },
});
