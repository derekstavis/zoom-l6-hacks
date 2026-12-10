import path from 'node:path'
import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { defineConfig, searchForWorkspaceRoot } from 'vite'

// https://vite.dev/config/
export default defineConfig({
  // Served from https://l6-patches.stavis.me/ — a custom domain at its own
  // root, not a github.io subpath, so asset URLs are rooted at '/'.
  base: '/',
  plugins: [react(), tailwindcss()],
  server: {
    fs: { allow: [searchForWorkspaceRoot(import.meta.dirname), path.resolve(import.meta.dirname, '../patches')] },
  },
  resolve: {
    alias: {
      '@': path.resolve(import.meta.dirname, './src'),
    },
  },
})
