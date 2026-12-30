import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'

const host = process.env.TAURI_DEV_HOST

export default defineConfig({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: 'ws',
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ['**/crates/**'],
    },
  },
  build: {
    target: 'esnext',
    outDir: 'dist',
    emptyOutDir: true,
    chunkSizeWarningLimit: 750,
    rollupOptions: {
      output: {
        manualChunks(id) {
          const normId = id.replace(/\\/g, '/')
          if (normId.includes('node_modules/klinecharts')) {
            return 'vendor-klinecharts'
          }
          if (
            normId.includes('node_modules/react/') ||
            normId.includes('node_modules/react-dom/') ||
            normId.includes('node_modules/scheduler/') ||
            normId.includes('node_modules/zustand/') ||
            normId.includes('node_modules/@tauri-apps/')
          ) {
            return 'vendor-react'
          }
          if (normId.includes('node_modules/lucide-react')) {
            return 'vendor-icons'
          }
          if (
            normId.includes('/src/types/') ||
            normId.includes('/src/utils/') ||
            normId.includes('/src/chart/periods') ||
            normId.includes('/src/chart/themes') ||
            normId.includes('/src/chart/heikinAshi') ||
            normId.includes('/src/chart/subPaneWindowBudget') ||
            normId.includes('/src/chart/liveBarPulseBus') ||
            normId.includes('/src/store/indicatorTemplatesCatalog') ||
            normId.includes('/src/store/layoutGeometryPersistence') ||
            normId.includes('/src/store/companionChatHelpers')
          ) {
            return 'core-domain'
          }
          if (normId.includes('/src/api/webFallback')) {
            return 'web-fallback'
          }
          if (
            normId.includes('/src/api/tauri') ||
            normId.includes('/src/store/workspaceStore') ||
            normId.includes('/src/chart/crosshairBus') ||
            normId.includes('/src/chart/drawingSyncBus')
          ) {
            return 'api-store'
          }
          if (
            normId.includes('/src/chart/indicators/') ||
            normId.includes('/src/chart/overlays/') ||
            normId.includes('/src/chart/klineDrawingPersistence') ||
            normId.includes('/src/chart/drawingIcons')
          ) {
            return 'chart-indicators'
          }
          if (
            normId.includes('/src/chart/KLineViewport') ||
            normId.includes('/src/components/ChartContextMenu') ||
            normId.includes('/src/components/FloatingDrawingToolbar')
          ) {
            return 'chart-viewport'
          }
          if (
            normId.includes('/src/components/dock/StockScreenerTab') ||
            normId.includes('/src/components/dock/MarketBreadthRrgTab') ||
            normId.includes('/src/components/dock/RealPortfolioAndForensicsTab')
          ) {
            return 'trading-dock'
          }
          return undefined
        },
      },
    },
  },
})
