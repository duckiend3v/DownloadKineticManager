import { defineConfig } from 'vite';
export default defineConfig({
  build: {
    rolldownOptions: {
      input: { popup: 'index.html', worker: 'src/worker.ts' },
      output: { entryFileNames: '[name].js' },
    },
  },
});
