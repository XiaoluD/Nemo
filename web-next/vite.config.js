import fs from 'node:fs'
import path from 'node:path'
import { defineConfig } from 'vite'
import tailwindcss from '@tailwindcss/vite'
import vue from '@vitejs/plugin-vue'

/* B 版（Vite + Vue 3 + Tailwind v4 + shadcn-vue）的**开发期数据通道**。
   正式迁移期间 web/ 仍是线上唯一产物，这里把 web/ 以只读方式挂到 /legacy：
   - /legacy/playlists/nemo.m3u  真实频道清单（与旧前端同一份文件，不复制不漂移）
   - /legacy/icons/*             台标与 App 图标
   MIME 只认这几种，遇到别的扩展名直接 404，别让开发服务器变成任意文件读取。 */
const MIME = {
  '.m3u': 'audio/x-mpegurl; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.png': 'image/png',
  '.svg': 'image/svg+xml',
  '.jpg': 'image/jpeg',
  '.xml': 'application/xml; charset=utf-8',
}
const LEGACY_DIR = path.resolve(__dirname, '../web')

function legacyAssets() {
  return {
    name: 'nemo-legacy-assets',
    configureServer(server) {
      server.middlewares.use('/legacy', (req, res, next) => {
        const rel = decodeURIComponent((req.url || '/').split('?')[0])
        const file = path.join(LEGACY_DIR, rel)
        // 越界保护：只允许 web/ 之内
        if (!file.startsWith(LEGACY_DIR + path.sep)) return next()
        const ext = path.extname(file).toLowerCase()
        if (!MIME[ext]) return next()
        fs.stat(file, (err, st) => {
          if (err || !st.isFile()) return next()
          res.setHeader('Content-Type', MIME[ext])
          res.setHeader('Cache-Control', 'no-store')
          fs.createReadStream(file).pipe(res)
        })
      })
    },
  }
}

export default defineConfig({
  plugins: [vue(), tailwindcss(), legacyAssets()],
  resolve: {
    alias: {
      '@': path.resolve(__dirname, './src'),
    },
  },
  server: {
    host: '127.0.0.1',
    port: 5199,
  },
})
