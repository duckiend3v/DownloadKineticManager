import { defineConfig } from 'vite';
import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import config from './src-tauri/tauri.conf.json' with { type: 'json' };

const url = new URL(config.build.devUrl);
export default defineConfig({
  plugins: [react(), tailwindcss()],
  server: {
    host: url.hostname,
    port: Number(url.port),
    strictPort: true,
    watch: { ignored: ['**/src-tauri/**'] },
  },
});
