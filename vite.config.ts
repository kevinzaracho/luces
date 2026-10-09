import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import tailwindcss from '@tailwindcss/vite';

export default defineConfig({
  plugins: [react(), tailwindcss()],
  server: {
    port: 5180,
    host: true,
    // Lo que escribe el server (config/*.json) o compila cargo no es del front: si se mira,
    // cada horario o ajuste guardado recarga la página.
    watch: { ignored: ['**/config/**', '**/server/**', '**/deploy/**', '**/docs/**'] },
    proxy: { '/api': { target: 'http://localhost:3080', changeOrigin: true } },
  },
});
