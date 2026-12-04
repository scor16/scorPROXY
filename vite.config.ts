import { defineConfig } from 'vite'

/**
 * L'interface est statique : elle est servie par l'API locale de scorPROXY, qui l'embarque
 * dans le binaire (voir `src-tauri/build.rs`). En développement, Vite la sert sur :1420 et
 * relaie `/api` et `/ws` vers un proxy permanent (`npm run proxy:dev`, API sur :1421), pour
 * garder le journal entre deux rechargements à chaud.
 */
export default defineConfig({
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: '127.0.0.1',
    proxy: {
      '/api': 'http://127.0.0.1:1421',
      '/ws': { target: 'ws://127.0.0.1:1421', ws: true },
    },
    watch: { ignored: ['**/src-tauri/**', '**/scorproxy-core/**', '**/target/**', '**/dist/**'] },
  },
  build: {
    target: 'safari15',
    outDir: 'dist',
    emptyOutDir: true,
    sourcemap: false,
  },
})
