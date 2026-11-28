import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'

export default defineConfig({
  plugins: [vue()],
  build: {
    outDir: 'dist/client',
    emptyOutDir: true,
    rollupOptions: {
      input: process.env.SSR_COMPONENT ? 'src/entry-component.js' : 'index.html',
    },
  },
  server: {
    port: 5173,
  },
})
