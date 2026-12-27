import { defineConfig } from 'vite';
export default defineConfig({
  build: {
    rolldownOptions: {
      input: {
        popup: 'index.html',
        worker: 'src/worker.ts',
        content: 'src/content.ts',
        keys: 'src/keys.ts',
      },
      output: { entryFileNames: '[name].js' },
    },
  },
});
