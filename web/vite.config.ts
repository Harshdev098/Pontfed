import { defineConfig } from 'vitest/config';
import react from '@vitejs/plugin-react';

export default defineConfig({
    plugins: [react()],
    // the Fedimint WASM client runs in a web worker
    worker: { format: 'es' },
    optimizeDeps: { exclude: ['@fedimint/core-web', '@fedimint/transport-web'] },
    test: { include: ['tests/**/*.test.ts'] },
});
