import { useEffect, useMemo, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { open } from "@tauri-apps/plugin-dialog"
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { readLocal, watchPrice, writeLocal, type ScreenRow, type ScreenSettings, type WatchItem } from "./stock-screening"

type MobileStatus = { address?: string; url?: string; paired: boolean; pending?: string; count: number }
type Invitation = { url: string; svg: string; code: string }
type Source = {code: string; name: string; row?: ScreenRow; watch?: WatchItem; reportFinished: boolean}
const storage = "stock-mobile-shared"
const isCode = (value: unknown): value is string => typeof value === "string" && /^\d{6}$/.test(value)

export function stockSummaryCard(source: Source, settings: ScreenSettings) {
  const {row} = source
  const review = row ? watchPrice(row, settings, source.watch) : undefined
  return {code:source.code, name:source.name.slice(0,60), price:row?.price ?? null,
    ceiling:review?.ceiling ?? null, ratio:review?.net ?? null,
    reason:[review?.state || "等待桌面研判", source.reportFinished && "专家研判已完成"].filter(Boolean).join(" · "),
    observed:row?.time || row?.observed || ""}
}

type SummaryCard = ReturnType<typeof stockSummaryCard>

export function StockSnapshotQr({cards, label = "手机扫码看摘要", primary = false}: {cards: SummaryCard[]; label?: string; primary?: boolean}) {
  const [pages, setPages] = useState<string[]>([])
  const [page, setPage] = useState(0)
  const [error, setError] = useState("")
  const [busy, setBusy] = useState(false)
  const qr = pages[page]

  useEffect(() => {
    if (!qr) return
    const dismiss = () => setPages([])
    const timer = window.setTimeout(dismiss, 30000)
    window.addEventListener("blur", dismiss)
    document.addEventListener("visibilitychange", dismiss)
    return () => {
      window.clearTimeout(timer)
      window.removeEventListener("blur", dismiss)
      document.removeEventListener("visibilitychange", dismiss)
    }
  }, [qr])

  async function show() {
    if (!cards.length) {
      setError("请在分享范围勾选股票，或打开一只个股的研判结果。")
      return
    }
    setError("")
    setBusy(true)
    try {
      const codes = await invoke<string[]>("stock_mobile_snapshot_pages", {cards})
      if (!document.hidden && document.hasFocus()) {
        setPage(0)
        setPages(codes)
      }
    } catch (error) { setError(String(error)) }
    finally { setBusy(false) }
  }

  return <>
    <button className={primary ? "sr-primary" : "sr-button"} disabled={busy} onClick={() => void show()}>{label}</button>
    {error && <span className="sr-error" role="alert">{error}</span>}
    <Dialog open={!!qr} onOpenChange={open => { if (!open) setPages([]) }}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>扫码看本次研判摘要</DialogTitle>
          <DialogDescription>用手机的扫码器读取文字摘要。二维码约 30 秒后自动收起。</DialogDescription>
        </DialogHeader>
        {qr && <img className="mx-auto block w-full max-w-[340px]" alt="个股研判文字摘要二维码" width={340} height={340}
          src={`data:image/svg+xml;charset=utf-8,${encodeURIComponent(qr)}`} />}
        {pages.length > 1 && <div className="sr-actions justify-center">
          <button className="sr-button" disabled={page === 0} onClick={() => setPage(page-1)}>上一张</button>
          <span aria-live="polite">二维码 {page+1} / {pages.length}</span>
          <button className="sr-button" disabled={page+1 === pages.length} onClick={() => setPage(page+1)}>下一张</button>
        </div>}
        <p className="text-xs text-muted-foreground">二维码包含本次摘要，能扫到码的人都可以读取。</p>
      </DialogContent>
    </Dialog>
  </>
}

export function useStockMobile({watch, scanRows, current, currentName, currentCode, reportFinished, settings}: {
  watch: WatchItem[]; scanRows: ScreenRow[]; current?: ScreenRow; currentName?: string; currentCode?: string;
  reportFinished: boolean; settings: ScreenSettings;
}) {
  const [status, setStatus] = useState<MobileStatus>()
  const [error, setError] = useState("")
  const [published, setPublished] = useState<Record<string,Source>>({})
  const [shared, setShared] = useState<string[]>(() => {
    const saved: unknown = readLocal(storage, [])
    return Array.isArray(saved) ? saved.filter(isCode).slice(0,30) : []
  })
  useEffect(() => {
    if (!isCode(currentCode) || !shared.includes(currentCode) || current?.code !== currentCode) return
    setPublished(previous => ({...previous,[currentCode]:{code:currentCode,name:currentName || currentCode,row:current,reportFinished}}))
  }, [currentCode,currentName,current,reportFinished,shared])
  const sources = useMemo(() => {
    const rows = new Map(scanRows.map(row => [row.code, row]))
    const names = new Map(scanRows.map(row => [row.name, row]))
    const choices = new Map<string, Source>()
    if (isCode(currentCode)) choices.set(currentCode, {code:currentCode, name:currentName || currentCode,
      row:current?.code === currentCode ? current : rows.get(currentCode), reportFinished})
    for (const item of watch) {
      const row = rows.get(item.symbol) ?? names.get(item.symbol)
      const code = row?.code ?? item.symbol
      if (!isCode(code)) continue
      const existing = choices.get(code)
      choices.set(code, {code, name:existing?.name || item.name || row?.name || code,
        row:existing?.row ?? row ?? published[code]?.row, watch:item, reportFinished:existing?.reportFinished ?? published[code]?.reportFinished ?? false})
    }
    for (const code of shared) {
      if (!choices.has(code)) choices.set(code, published[code] ?? {code,name:code,row:rows.get(code),reportFinished:false})
    }
    return [...choices.values()]
  }, [watch, scanRows, current, currentCode, currentName, reportFinished, shared, published])
  const sharedCards = useMemo(() => sources.filter(source => shared.includes(source.code))
    .map(source => stockSummaryCard(source, settings)), [sources, shared, settings])
  const payload = JSON.stringify(sharedCards)

  useEffect(() => {
    void invoke<MobileStatus>("stock_mobile_status").then(setStatus).catch(error => setError(String(error)))
  }, [])
  useEffect(() => {
    if (!status?.url) return
    void invoke("stock_mobile_cards", {cards: JSON.parse(payload)}).catch(error => setError(String(error)))
  }, [status?.url, payload])

  function toggle(code: string) {
    if (shared.length >= 30 && !shared.includes(code)) { setError("最多可分享 30 只股票。"); return }
    const next = shared.includes(code) ? shared.filter(value => value !== code) : [...shared, code]
    writeLocal(storage, next)
    setShared(next)
    setError("")
  }
  return {status, setStatus, error, setError, shared, sharedCards, sources, toggle}
}

export function StockMobileSettings({state, cards, covered}: {state: ReturnType<typeof useStockMobile>; cards: SummaryCard[]; covered: boolean}) {
  const [address, setAddress] = useState(state.status?.address || "")
  const [hostname, setHostname] = useState("")
  const [certificate, setCertificate] = useState("")
  const [password, setPassword] = useState("")
  const [busy, setBusy] = useState(false)
  const [invitation, setInvitation] = useState<Invitation>()
  const [confirming, setConfirming] = useState(false)
  const {status, setStatus, setError} = state
  useEffect(() => {
    if (!status?.url || !invitation) return
    const key = window.setInterval(() => {
      void invoke<MobileStatus>("stock_mobile_status").then(next => {
        setStatus(next)
        if (confirming && next.paired && !next.pending) { setInvitation(undefined); setConfirming(false) }
      }).catch(() => {})
    }, 1000)
    return () => window.clearInterval(key)
  }, [status?.url, invitation, confirming, setStatus])

  async function action(run: () => Promise<void>) {
    setBusy(true)
    setError("")
    try { await run() } catch (error) { setError(String(error)) } finally { setBusy(false) }
  }
  const bind = address || status?.address || ""
  const label = hostname || bind
  return <section className="sr-panel sr-mobile-settings" aria-label="手机扫码摘要">
    <div className="sr-heading"><h2>手机扫码摘要</h2>{!covered && <StockSnapshotQr primary label="开启扫码" cards={cards} />}</div>
    <h3>分享范围</h3>
    {state.sources.length ? <div className="sr-mobile-shares">{state.sources.map(source => <label key={source.code}>
      <input type="checkbox" checked={state.shared.includes(source.code)} onChange={() => state.toggle(source.code)} /> {source.name} {source.name !== source.code && source.code}
    </label>)}</div> : <p className="sr-meta">把股票加入自选后在这里勾选，或打开个股结果直接扫码。</p>}
    <details aria-label="手机持续同步">
    <summary>手机持续同步设置</summary>
    <p className="sr-meta">需要在同一网络持续查看时，可绑定手机并同步已勾选的股票。</p>
    {status?.url ? <>
      <p className="sr-meta">{status.paired ? "已有手机绑定" : "尚未绑定手机"} · {status.url}</p>
      <div className="sr-actions">
        <button className="sr-button" disabled={busy} onClick={() => void action(async () => {
          setConfirming(false)
          setInvitation(await invoke<Invitation>("stock_mobile_invite"))
        })}>生成配对二维码</button>
        <button className="sr-button" disabled={busy || (!status.paired && !invitation)} onClick={() => void action(async () => {
          await invoke("stock_mobile_revoke")
          setConfirming(false)
          setInvitation(undefined)
          setStatus(await invoke<MobileStatus>("stock_mobile_status"))
        })}>解除绑定</button>
        <button className="sr-button" disabled={busy} onClick={() => void action(async () => {
          await invoke("stock_mobile_stop")
          setConfirming(false)
          setInvitation(undefined)
          setStatus(await invoke<MobileStatus>("stock_mobile_status"))
        })}>停止手机访问</button>
      </div>
      {invitation && <div className="sr-mobile-pair">
        <img alt="手机配对二维码" width="200" height="200" src={`data:image/svg+xml;charset=utf-8,${encodeURIComponent(invitation.svg)}`} />
        <div>
          <p>使用手机相机扫码 · 2 分钟内有效</p>
          <p>校验码 <strong>{invitation.code}</strong></p>
          <button className="sr-button" disabled={busy || confirming || status.pending !== invitation.code} onClick={() => void action(async () => {
            await invoke("stock_mobile_approve",{code:invitation.code})
            setConfirming(true)
          })}>{confirming ? "等待手机完成绑定" : "确认此手机"}</button>
          <button className="sr-button" onClick={() => setInvitation(undefined)}>隐藏二维码</button>
        </div>
      </div>}
    </> : <details>
      <summary>证书和网络设置</summary>
      <p className="sr-meta">电脑和手机需在可互通的网络内。选用手机已信任、且名称与访问地址一致的 HTTPS 证书。</p>
      <div className="sr-mobile-form">
        <label>电脑局域网 IPv4<input className="sr-field" value={bind} onChange={event => setAddress(event.target.value)} /></label>
        <label>证书中的主机名或 IP<input className="sr-field" value={label} onChange={event => setHostname(event.target.value)} /></label>
        <label>证书密码<input className="sr-field" autoComplete="off" type="password" value={password} onChange={event => setPassword(event.target.value)} /></label>
        <div className="sr-actions">
          <button className="sr-button" onClick={() => void action(async () => {
            const selected = await open({multiple:false,filters:[{name:"HTTPS 证书",extensions:["pfx","p12"]}]})
            if (typeof selected === "string") setCertificate(selected)
          })}>{certificate ? "已选证书" : "选择 PFX / P12"}</button>
          <button className="sr-button primary" disabled={busy || !certificate || !bind || !label} onClick={() => void action(async () => {
            setStatus(await invoke<MobileStatus>("stock_mobile_start", {address:bind, hostname:label, certificate, password}))
            setPassword("")
          })}>启动持续同步</button>
        </div>
      </div>
    </details>}
    </details>
    {state.error && <p className="sr-error" role="alert">{state.error}</p>}
  </section>
}
