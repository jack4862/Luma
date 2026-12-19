import { defineConfig } from 'vitest/config';
import react from '@vitejs/plugin-react';

// Tauri 打包依赖 dist/；相对 base 让主窗口与 overlay 窗口共用同一份产物。
export default defineConfig({
  base: './',
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    target: 'es2022',
    sourcemap: false,
  },
  test: {
    environment: 'node',
    include: ['tests/**/*.test.ts'],
  },
});
