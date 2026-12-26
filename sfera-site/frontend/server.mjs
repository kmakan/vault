import fs from 'node:fs'
import http from 'node:http'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { render } from './dist/server/entry-server.js'

const __dirname = path.dirname(fileURLToPath(import.meta.url))
const clientDir = path.join(__dirname, 'dist/client')
const templatePath = path.join(clientDir, 'index.html')
const port = Number(process.env.PORT || 3000)

if (!fs.existsSync(templatePath)) {
  throw new Error('Build the frontend first: npm run build')
}

const template = fs.readFileSync(templatePath, 'utf8')
const MIME = {
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.webp': 'image/webp',
  '.woff2': 'font/woff2',
  '.json': 'application/json; charset=utf-8',
  '.ico': 'image/x-icon',
  '.txt': 'text/plain; charset=utf-8',
}

function escapeHtml(value) {
  return String(value ?? '')
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
}

function sendStatic(req, res, pathname) {
  const relative = decodeURIComponent(pathname).replace(/^\/+/, '')
  const file = path.resolve(clientDir, relative)
  if (!file.startsWith(clientDir + path.sep) || !fs.existsSync(file) || !fs.statSync(file).isFile()) {
    return false
  }
  const ext = path.extname(file).toLowerCase()
  res.writeHead(200, {
    'Content-Type': MIME[ext] || 'application/octet-stream',
    'Cache-Control': pathname.startsWith('/assets/') ? 'public, max-age=2592000, immutable' : 'public, max-age=300',
  })
  fs.createReadStream(file).pipe(res)
  return true
}

const server = http.createServer(async (req, res) => {
  try {
    const url = new URL(req.url || '/', 'http://site.local')
    if (url.pathname === '/health') {
      res.writeHead(200, { 'Content-Type': 'application/json; charset=utf-8' })
      res.end(JSON.stringify({ ok: true }))
      return
    }
    if (req.method !== 'GET' && req.method !== 'HEAD') {
      res.writeHead(405, { Allow: 'GET, HEAD' })
      res.end('Method Not Allowed')
      return
    }
    // Приглашение по ссылке /i/<код>: страница «Вас приглашают в Vault» с кодом
    // и кнопками открытия приложений (сам код учитывает ядро приложения).
    if (url.pathname.startsWith('/i/') && url.pathname.length > 3) {
      const code = decodeURIComponent(url.pathname.slice(3)).replace(/[^A-Za-z0-9_-]/g, '').slice(0, 64);
      const host = String(req.headers['x-site-host'] || req.headers.host || process.env.SITE_HOST || 'vault-msg.ru');
      const en = host.includes('vault-msg.tech');
      if (!code) {
        res.writeHead(404, { 'Content-Type': 'text/plain; charset=utf-8' });
        res.end('Not Found');
        return;
      }
      const title = en ? 'You are invited to Vault' : 'Вас приглашают в Vault';
      const scheme = `vault://open?invite=${encodeURIComponent(code)}`;
      const html = `<!doctype html><html lang="${en ? 'en' : 'ru'}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>${title}</title><style>
body{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;background:#0f1020;color:#e8eaf6;font-family:system-ui,-apple-system,'Segoe UI',Roboto,sans-serif}
.card{max-width:420px;width:calc(100% - 40px);background:#181a33;border:1px solid #2c2f5a;border-radius:18px;padding:32px 28px;text-align:center;box-shadow:0 12px 40px rgba(0,0,0,.35)}
h1{font-size:24px;margin:16px 0 8px}p{color:#aeb3d6;font-size:14px;line-height:1.5;margin:0 0 18px}
.code{font-family:ui-monospace,Menlo,monospace;background:#0f1020;border:1px dashed #4a4f8a;border-radius:10px;padding:10px;margin:0 0 18px;word-break:break-all;color:#fde68a;font-size:15px}
.btn{display:block;background:linear-gradient(135deg,#f59e0b,#8b5cf6);color:#fff;text-decoration:none;font-weight:600;padding:14px 20px;border-radius:12px;font-size:16px;margin-bottom:10px}
.btn.alt{background:#2c2f5a}.link{display:inline-block;margin-top:8px;color:#9aa0d0;font-size:13px;text-decoration:none;border-bottom:1px dashed #4a4f8a}
</style></head><body><div class="card"><svg viewBox="0 0 128 128" width="72" height="72" aria-hidden="true"><path fill="#f59e0b" d="M64 8c-19 0-36 8-48 20 6-4 12-6 20-6 24 0 44 20 44 44 0 6-1 12-4 17 8-6 15-15 18-25 4-14 1-29-8-41C76 11 70 8 64 8z"/><path fill="#8b5cf6" d="M64 120c19 0 36-8 48-20-6 4-12 6-20 6-24 0-44-20-44-44 0-6 1-12 4-17-8 6-15 15-18 25-4 14-1 29 8 41 6 6 12 9 22 9z"/></svg><h1>${title}</h1><p>${en ? 'Invite code:' : 'Код приглашения:'}</p><div class="code">${code}</div><a class="btn" href="${scheme}" id="open">${en ? 'Open in Vault' : 'Открыть в Vault'}</a><a class="btn alt" href="https://vault-msg.ru/open/sfera">${en ? 'Open in Sfera' : 'Открыть в Sfera'}</a></div></body></html>`;
      res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'public, max-age=300' });
      res.end(html);
      return;
    }
    // Страницы-мосты «Открыть в Vault?» / «Открыть в Sfera?» (как t.me для Telegram):
    // показываем вопрос и кнопку с deep-link на приложение. Работают без SSR/БД.
    if (url.pathname === '/open/vault' || url.pathname === '/open/sfera') {
      const app = url.pathname.endsWith('/vault') ? 'vault' : 'sfera';
      const host = String(req.headers['x-site-host'] || req.headers.host || process.env.SITE_HOST || 'vault-msg.ru');
      const en = host.includes('vault-msg.tech');
      const title = app === 'vault' ? (en ? 'Open in Vault?' : 'Открыть в Vault?') : (en ? 'Open in Sfera?' : 'Открыть в Sfera?');
      const btn = app === 'vault' ? (en ? 'Open in Vault' : 'Открыть в Vault') : (en ? 'Open in Sfera' : 'Открыть в Sfera');
      const scheme = app === 'vault' ? 'vault://open' : 'sfera://open';
      const fallback = app === 'vault' ? '/open/vault' : '/open/sfera';
      const site = app === 'vault' ? 'https://vault-msg.ru/' : 'https://vault-msg.ru/sfera';
      const icon = app === 'vault'
        ? '<svg viewBox="0 0 128 128" width="72" height="72" aria-hidden="true"><path fill="#f59e0b" d="M64 8c-19 0-36 8-48 20 6-4 12-6 20-6 24 0 44 20 44 44 0 6-1 12-4 17 8-6 15-15 18-25 4-14 1-29-8-41C76 11 70 8 64 8z"/><path fill="#8b5cf6" d="M64 120c19 0 36-8 48-20-6 4-12 6-20 6-24 0-44-20-44-44 0-6 1-12 4-17-8 6-15 15-18 25-4 14-1 29 8 41 6 6 12 9 22 9z"/></svg>'
        : '<svg viewBox="0 0 128 128" width="72" height="72" aria-hidden="true"><defs><radialGradient id="sg" cx=".36" cy=".3" r=".78"><stop offset="0" stop-color="#a5b0ff"/><stop offset=".45" stop-color="#818cf8"/><stop offset="1" stop-color="#4f46e5"/></radialGradient></defs><g transform="rotate(-28 64 64)"><ellipse cx="64" cy="64" rx="58" ry="42" fill="none" stroke="#f59e0b" stroke-opacity=".55" stroke-width="7"/><circle cx="64" cy="64" r="38" fill="url(#sg)"/><path d="M6,64 a58,42 0 0,0 116,0" fill="none" stroke="#fbbf24" stroke-width="7" stroke-linecap="round"/><circle cx="20" cy="64" r="8" fill="#fbbf24"/><circle cx="108" cy="64" r="8" fill="#fde68a"/></g></svg>';
      const html = `<!doctype html><html lang="${en ? 'en' : 'ru'}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>${title}</title><style>
body{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;background:#0f1020;color:#e8eaf6;font-family:system-ui,-apple-system,'Segoe UI',Roboto,sans-serif}
.card{max-width:420px;width:calc(100% - 40px);background:#181a33;border:1px solid #2c2f5a;border-radius:18px;padding:32px 28px;text-align:center;box-shadow:0 12px 40px rgba(0,0,0,.35)}
h1{font-size:24px;margin:16px 0 8px}p{color:#aeb3d6;font-size:14px;line-height:1.5;margin:0 0 22px}
.btn{display:block;background:linear-gradient(135deg,#f59e0b,#8b5cf6);color:#fff;text-decoration:none;font-weight:600;padding:14px 20px;border-radius:12px;font-size:16px}
.btn:active{opacity:.85}.link{display:inline-block;margin-top:16px;color:#9aa0d0;font-size:13px;text-decoration:none;border-bottom:1px dashed #4a4f8a}
</style></head><body><div class="card">${icon}<h1>${title}</h1><p>${en ? 'If the app is installed, it will open. If not, open the site to install it.' : 'Если приложение установлено — оно откроется. Если нет — откройте сайт и установите приложение.'}</p><a class="btn" href="${scheme}" id="open">${btn}</a><a class="link" href="${site}">${en ? 'Open the website' : 'Открыть сайт'}</a></div><script>window.setTimeout(function(){location.href='${scheme}';}, 300);</script></body></html>`;
      res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'public, max-age=300' });
      res.end(html);
      return;
    }
    if (url.pathname.startsWith('/assets/') || path.extname(url.pathname)) {
      if (sendStatic(req, res, url.pathname)) return
      res.writeHead(404, { 'Content-Type': 'text/plain; charset=utf-8' })
      res.end('Not Found')
      return
    }

    const host = req.headers['x-site-host'] || req.headers.host || process.env.SITE_HOST || 'vault-msg.ru'
    // Слэш в конце адреса — не отдельная страница: 301 на канонический адрес
    // (иначе /sfera/ уходил в 404, хотя /sfera отвечает 200).
    const docsIndexes = ['/docs/', '/vault/docs/', '/sfera/docs/']
    if (url.pathname.length > 1 && url.pathname.endsWith('/') && !docsIndexes.includes(url.pathname)) {
      const target = url.pathname.replace(/\/+$/, '') + (url.search || '')
      res.writeHead(301, { Location: target })
      res.end()
      return
    }
    const result = await render({ url: req.url || '/', host: String(host) })
    const stateJson = JSON.stringify(result.state).replace(/</g, '\\u003c')
    const domain = result.state.site?.domain || 'vault-msg.ru'
    const pagePath = result.state.path === '/' ? '/' : result.state.path
    const canonical = `https://${domain}${pagePath}`
    const ogImage = result.state.site?.og_image_path
      ? `https://${domain}${result.state.site.og_image_path}`
      : `https://${domain}/og-image.png`
    const head = [
      `<link rel="canonical" href="${escapeHtml(canonical)}">`,
      `<link rel="alternate" hreflang="ru" href="https://vault-msg.ru${escapeHtml(pagePath)}">`,
      `<link rel="alternate" hreflang="en" href="https://vault-msg.tech${escapeHtml(pagePath)}">`,
      `<link rel="alternate" hreflang="x-default" href="https://vault-msg.ru${escapeHtml(pagePath)}">`,
      result.description ? `<meta name="description" content="${escapeHtml(result.description)}">` : '',
      `<meta property="og:type" content="website">`,
      `<meta property="og:url" content="${escapeHtml(canonical)}">`,
      `<meta property="og:title" content="${escapeHtml(result.title)}">`,
      result.description ? `<meta property="og:description" content="${escapeHtml(result.description)}">` : '',
      `<meta property="og:image" content="${escapeHtml(ogImage)}">`,
      `<meta property="og:locale" content="${result.state.site?.locale === 'en' ? 'en_US' : 'ru_RU'}">`,
      `<meta name="twitter:card" content="summary_large_image">`,
    ].filter(Boolean).join('\n')
    let html = template
      .replace(/<title>.*?<\/title>/s, `<title>${escapeHtml(result.title)}</title>`)
      .replace('</head>', `${head}\n</head>`)
      .replace(
        '<div id="app"></div>',
        `<div id="app">${result.html}</div><script>window.__INITIAL_STATE__=${stateJson}</script>`,
      )
    res.writeHead(result.status, {
      'Content-Type': 'text/html; charset=utf-8',
      'Cache-Control': 'public, max-age=60',
    })
    res.end(html)
  } catch (error) {
    console.error(error)
    res.writeHead(500, { 'Content-Type': 'text/plain; charset=utf-8' })
    res.end('Internal Server Error')
  }
})

server.listen(port, '127.0.0.1', () => {
  console.log(`sfera-site SSR on http://127.0.0.1:${port}`)
})
