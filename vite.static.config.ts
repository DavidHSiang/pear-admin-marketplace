import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import { resolve } from 'node:path';
import { defineConfig } from 'vite-plus';

export default defineConfig({
    root: resolve(import.meta.dirname, 'resources/static'),
    base: '/marketplace/',
    envDir: false,
    publicDir: false,
    resolve: { alias: { '@': resolve(import.meta.dirname, 'resources/js') } },
    plugins: [react(), tailwindcss()],
    build: {
        outDir: resolve(import.meta.dirname, 'target/static/marketplace'),
        // The recovery command has already populated catalog.json and the permitted ZIP files.
        emptyOutDir: false,
        sourcemap: false,
    },
});
