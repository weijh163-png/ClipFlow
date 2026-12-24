const status = document.getElementById('status')
const list = document.getElementById('cards')
const refresh = document.getElementById('refresh')
const format = new Intl.NumberFormat('zh-CN', { maximumFractionDigits: 3 })
const token = location.hash.slice(1)
let timer
let request = 0

function element(tag, text) {
  const node = document.createElement(tag)
  node.textContent = text
  return node
}

function show(cards) {
  const open = new Set([...list.querySelectorAll('details[open]')].map(node => node.dataset.code))
  list.replaceChildren(...cards.map(card => {
    const detail = document.createElement('details')
    detail.dataset.code = card.code
    detail.open = open.has(card.code)
    const summary = element('summary', `${card.name || card.code} ${card.name ? card.code : ''}`)
    summary.append(element('small', card.reason))
    const fields = document.createElement('dl')
    for (const [label, value, unit] of [
      ['参考价', card.price, ' 元'], ['买入上限', card.ceiling, ' 元'], ['净值博率', card.ratio, ' 倍'],
      ['数据时间', card.observed || null, ''],
    ]) {
      fields.append(element('dt', label), element('dd', (value == null ? '待补充' : typeof value === 'number' ? format.format(value) : value) + (value == null ? '' : unit)))
    }
    detail.append(summary, fields)
    return detail
  }))
  list.hidden = false
}

async function load() {
  const id = ++request
  clearTimeout(timer)
  if (document.hidden) return
  refresh.hidden = false
  try {
    const reply = await fetch('/api/cards', { cache: 'no-store', signal: AbortSignal.timeout(4500) })
    if (id !== request) return
    if (reply.status === 401) {
      list.replaceChildren()
      list.hidden = true
      status.textContent = '这台手机尚未绑定或绑定已失效。请从电脑生成新的二维码。'
      return
    }
    if (!reply.ok) throw Error('Connection error')
    const cards = await reply.json()
    if (id !== request) return
    show(cards)
    status.textContent = cards.length ? '' : '还没有分享的摘要。请在电脑上选择要同步的股票。'
  } catch {
    if (id !== request) return
    list.replaceChildren()
    list.hidden = true
    status.textContent = '暂时连不到电脑。请确认电脑在线，且手机可以访问电脑所用的网络。'
  }
  if (id === request) timer = setTimeout(load, 15000)
}

async function pair(deadline) {
  if (Date.now() >= deadline) {
    status.textContent = '二维码已过期，请在电脑上重新生成。'
    return
  }
  try {
    const reply = await fetch('/api/pair', {method: 'POST', headers: {'X-Pair-Code': token}, cache: 'no-store', signal: AbortSignal.timeout(4500)})
    if (reply.status === 200) { location.replace('/'); return }
    if (reply.status === 403) { status.textContent = '此二维码已使用或过期。请在电脑上重新生成。'; return }
    if (reply.status !== 202) throw Error('Pairing error')
    status.textContent = `请在电脑确认配对。两边显示的校验码应为 ${token.slice(0,6).toUpperCase()}。`
  } catch {
    status.textContent = '暂时连不到配对服务，正在重试。'
  }
  timer = setTimeout(() => pair(deadline), 1500)
}

if (/^[0-9a-f]{32}$/.test(token)) {
  history.replaceState(null, '', '/')
  void pair(Date.now() + 120000)
} else {
  refresh.addEventListener('click', load)
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) {
      ++request
      clearTimeout(timer)
      list.replaceChildren()
      list.hidden = true
    } else void load()
  })
  window.addEventListener('pageshow', event => { if (event.persisted) void load() })
  void load()
}
