import { useEffect, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { getCurrentWindow } from "@tauri-apps/api/window"
import { ShortcutInput } from "@/components/shortcut-input"
import { readLocal, writeLocal } from "./stock-screening"

export function useStockOffice() {
  const [enabled, setEnabled] = useState(() => readLocal<boolean>("stock-office-enabled", false) === true)
  const [revealed, setRevealed] = useState(false)
  const [opacity, setOpacity] = useState(() => {
    const saved = readLocal("stock-office-opacity", 100)
    return Number.isInteger(saved) && saved >= 50 && saved <= 100 ? saved : 100
  })
  const [shortcut, setShortcut] = useState("")
  const [error, setError] = useState("")
  const [applied, setApplied] = useState(100)

  useEffect(() => {
    const conceal = () => setRevealed(false)
    window.addEventListener("blur", conceal)
    document.addEventListener("visibilitychange", conceal)
    return () => {
      window.removeEventListener("blur", conceal)
      document.removeEventListener("visibilitychange", conceal)
    }
  }, [])

  useEffect(() => {
    if (!enabled) return
    const unlisten = getCurrentWindow().onCloseRequested(event => {
      event.preventDefault()
      setRevealed(false)
      void getCurrentWindow().hide().catch(error => setError(String(error)))
    })
    return () => { void unlisten.then(dispose => dispose()).catch(() => {}) }
  }, [enabled])

  useEffect(() => {
    let alive = true
    const timer = window.setTimeout(() => {
      void invoke("stock_set_opacity", {percent: opacity}).then(() => {
        if (!alive) return
        writeLocal("stock-office-opacity", opacity)
        setApplied(opacity)
      }).catch(error => { if (alive) setError(String(error)) })
    }, 80)
    return () => { alive = false; window.clearTimeout(timer) }
  }, [opacity])

  useEffect(() => {
    void invoke<Record<string, string>>("get_shortcut_config").then(config => {
      setShortcut(config.stock_privacy || "")
    }).catch(() => {})
  }, [])

  const setOffice = (next: boolean) => {
    writeLocal("stock-office-enabled", next)
    setRevealed(false)
    setEnabled(next)
  }
  const hide = () => {
    setRevealed(false)
    void getCurrentWindow().hide().catch(error => setError(String(error)))
  }
  const updateShortcut = (newShortcut: string) => {
    void invoke<string>("update_global_shortcut", {action:"stock_privacy",newShortcut}).then(value => {
      setShortcut(value)
      setError("")
    }).catch(error => setError(String(error)))
  }
  return {enabled, revealed, covered: enabled && !revealed, setOffice, setRevealed, hide, opacity, setOpacity, applied, shortcut, updateShortcut, error}
}

export function OfficeSettings({office}: {office: ReturnType<typeof useStockOffice>}) {
  return <section className="sr-panel sr-office-settings" aria-label="办公室隐私">
    <h2>办公室隐私</h2>
    <div className="sr-actions">
      <label><input type="checkbox" checked={office.enabled} onChange={event => office.setOffice(event.target.checked)} /> 办公室模式</label>
      <label>窗口不透明度 {office.opacity}%
        <input type="range" aria-label="研判窗口不透明度" min="50" max="100" step="5" value={office.opacity}
          onChange={event => office.setOpacity(Number(event.target.value))} />
      </label>
      <button className="sr-button" onClick={() => office.setOpacity(100)}>恢复 100%</button>
    </div>
    <div className="sr-actions"><span>全局收起快捷键</span><ShortcutInput value={office.shortcut} onChange={office.updateShortcut} /></div>
    <p className="sr-meta">办公室模式下，切出窗口立即遮挡。关闭或收起研判窗口时，正在运行的任务继续。</p>
    {office.error && <p className="sr-error" role="alert">{office.error} · 已应用不透明度 {office.applied}%</p>}
  </section>
}
