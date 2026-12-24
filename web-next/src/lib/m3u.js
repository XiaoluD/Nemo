/* 清单解析（B 版独立实现，规则与旧前端 02-channels.js 的 parseM3U 对齐的部分：
   #EXTINF 行取 tvg-logo / group-title / tvg-name，逗号后面是频道名，下一行是地址。
   差异：这里不带 EPG 归属、不分类到 CATS，分类直接用清单里的 group-title。 */

const ATTR_RE = /([\w-]+)="([^"]*)"/g

function parseInfoLine(line) {
  const attrs = {}
  for (const m of line.matchAll(ATTR_RE)) attrs[m[1]] = m[2]
  const name = line.slice(line.lastIndexOf(',') + 1).trim()
  return { attrs, name }
}

export function parseM3U(text, sourceName = '默认源') {
  const lines = text.split(/\r?\n/)
  const out = []
  let pending = null
  for (const raw of lines) {
    const line = raw.trim()
    if (!line || line.startsWith('#')) {
      if (line.startsWith('#EXTINF')) pending = parseInfoLine(line)
      continue
    }
    if (!pending) continue
    out.push({
      id: pending.attrs['tvg-id'] || pending.name,
      name: pending.name || pending.attrs['tvg-name'] || '未命名',
      group: pending.attrs['group-title'] || '其他',
      logo: pending.attrs['tvg-logo'] || '',
      url: line,
      source: sourceName,
    })
    pending = null
  }
  return out
}

export async function loadChannels(url = '/legacy/playlists/nemo.m3u') {
  const res = await fetch(url, { cache: 'no-store' })
  if (!res.ok) throw new Error(`清单加载失败 ${res.status}`)
  return parseM3U(await res.text())
}
