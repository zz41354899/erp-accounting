// 本機網頁版：純 SPA，靜態輸出到 .output/public，由 Rust 伺服器內嵌。
export default defineNuxtConfig({
  ssr: false,
  compatibilityDate: '2026-12-01',
  devtools: { enabled: false },
  css: ['~/assets/main.css'],
  app: {
    head: {
      title: '衡帳',
      link: [{ rel: 'icon', type: 'image/svg+xml', href: '/favicon.svg' }],
      htmlAttrs: { lang: 'zh-Hant-TW' },
    },
  },
  // 開發時把 /api 代理到 Rust 伺服器（ERP_PORT=3917 cargo run）。
  nitro: {
    devProxy: {
      '/api': { target: 'http://127.0.0.1:3917/api', changeOrigin: false },
    },
  },
  telemetry: false,
})
