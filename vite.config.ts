import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import path from 'path'
import { resolve } from 'path'

export default defineConfig({
  plugins: [react()],
  base: './',
  resolve: { alias: { "@": path.resolve(__dirname, "./src") } },
  clearScreen: false,
  server: { port: 5173, strictPort: false, host: '127.0.0.1' },
  build: {
    chunkSizeWarningLimit: 1000,
    rollupOptions: {
      input: {
        main: resolve(__dirname, 'index.html'),
        'bank-recon': resolve(__dirname, 'bank-recon.html'),
        'clipboard-popup': resolve(__dirname, 'clipboard-popup.html'),
        'invoice-recon': resolve(__dirname, 'invoice-recon.html'),
        'knowledge': resolve(__dirname, 'knowledge.html'),
        'radial-menu': resolve(__dirname, 'radial-menu.html'),
        'batch-print': resolve(__dirname, 'batch-print.html'),
        screenshot: resolve(__dirname, 'screenshot.html'),
        'image-viewer': resolve(__dirname, 'image-viewer.html'),
        'shot-line': resolve(__dirname, 'shot-line.html'),
        note: resolve(__dirname, 'note.html'),
        council: resolve(__dirname, 'council.html'),
        'stock-research': resolve(__dirname, 'stock-research.html'),
        'stock-v2': resolve(__dirname, 'stock-v2.html'),
      }
    }
  }
})
