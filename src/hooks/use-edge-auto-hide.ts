import { useEffect, useRef, useCallback } from "react"
import { getCurrentWindow, availableMonitors } from "@tauri-apps/api/window"
import { PhysicalPosition } from "@tauri-apps/api/dpi"
import { invoke } from "@tauri-apps/api/core"

const EDGE_THRESHOLD = 5
const BREATHE_LINE = 3
const HIDE_DELAY = 300
const ANIMATION_STEPS = 8
const STEP_MS = 25

async function getScreenRect() {
  const monitors = await availableMonitors()
  const win = getCurrentWindow()
  const pos = await win.outerPosition()
  const m = monitors.find(m =>
    pos.x >= m.position.x && pos.x < m.position.x + m.size.width &&
    pos.y >= m.position.y && pos.y < m.position.y + m.size.height)
  if (m) return { x: m.position.x, y: m.position.y, w: m.position.x + m.size.width, h: m.position.y + m.size.height }
  return { x: 0, y: 0, w: 1920, h: 1080 }
}

async function animateWindow(fromX: number, fromY: number, toX: number, toY: number) {
  const win = getCurrentWindow()
  const stepX = (toX - fromX) / ANIMATION_STEPS
  const stepY = (toY - fromY) / ANIMATION_STEPS
  for (let i = 1; i <= ANIMATION_STEPS; i++) {
    await win.setPosition(new PhysicalPosition(
      Math.round(fromX + stepX * i),
      Math.round(fromY + stepY * i)
    ))
    await new Promise(r => setTimeout(r, STEP_MS))
  }
}

export function useEdgeAutoHide() {
  const stateRef = useRef({
    hidden: false, savedX: 0, savedY: 0, hideTimer: null as ReturnType<typeof setTimeout> | null,
  })

  const doHide = useCallback(async (edge: "top" | "left" | "right") => {
    const s = stateRef.current; if (s.hidden) return
    const win = getCurrentWindow()
    const pos = await win.outerPosition()
    const size = await win.outerSize()
    const screen = await getScreenRect()
    s.savedX = pos.x; s.savedY = pos.y
    let tx = pos.x, ty = pos.y
    if (edge === "top") ty = screen.y - size.height + BREATHE_LINE
    else if (edge === "left") tx = screen.x - size.width + BREATHE_LINE
    else if (edge === "right") tx = screen.w - BREATHE_LINE
    await animateWindow(pos.x, pos.y, tx, ty)
    s.hidden = true
    // 通知 Rust 后端开始全局光标轮询
    invoke("set_edge_hidden", {
      hidden: true, x: s.savedX, y: s.savedY, edge,
      sx: screen.x, sy: screen.y, sw: screen.w, sh: screen.h,
    }).catch(() => {})
  }, [])

  const doShow = useCallback(async () => {
    const s = stateRef.current; if (!s.hidden) return
    const win = getCurrentWindow()
    const pos = await win.outerPosition()
    await animateWindow(pos.x, pos.y, s.savedX, s.savedY)
    s.hidden = false
    invoke("set_edge_hidden", { hidden: false, x: 0, y: 0, edge: "", sx: 0, sy: 0, sw: 0, sh: 0 }).catch(() => {})
  }, [])

  const checkEdge = useCallback(async () => {
    if (stateRef.current.hidden) return null
    const win = getCurrentWindow()
    const pos = await win.outerPosition()
    const size = await win.outerSize()
    const screen = await getScreenRect()
    if (pos.y <= screen.y + EDGE_THRESHOLD) return "top"
    if (pos.x <= screen.x + EDGE_THRESHOLD) return "left"
    if (pos.x + size.width >= screen.w - EDGE_THRESHOLD) return "right"
    return null
  }, [])

  const onMouseLeave = useCallback(async () => {
    const edge = await checkEdge(); if (!edge) return
    const s = stateRef.current
    if (s.hideTimer) clearTimeout(s.hideTimer)
    s.hideTimer = setTimeout(() => doHide(edge), HIDE_DELAY)
  }, [checkEdge, doHide])

  const onMouseEnter = useCallback(() => {
    const s = stateRef.current
    if (s.hideTimer) { clearTimeout(s.hideTimer); s.hideTimer = null }
    if (s.hidden) doShow()
  }, [doShow])

  useEffect(() => { return () => { const s = stateRef.current; if (s.hideTimer) clearTimeout(s.hideTimer) } }, [])

  return { onMouseLeave, onMouseEnter }
}
