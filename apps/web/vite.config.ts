import { cloudflare } from '@cloudflare/vite-plugin';
import { defineConfig } from 'vite';

export default defineConfig({
  plugins: [cloudflare()],
  // Keep the hand-authored demo independently cacheable, with the same static asset allowlist.
  build: {
    rolldownOptions: {
      output: {
        chunkFileNames: 'assets/index-[hash].js',
        codeSplitting: { groups: [{ name: 'demo', test: /nestjs-sample[/\\]expected-graph\.json$/ }] },
      },
    },
  },
});
