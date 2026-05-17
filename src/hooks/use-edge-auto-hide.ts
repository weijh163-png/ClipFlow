import { useEffect, useRef, useCallback } from "react"
import { getCurrentWindow, availableMonitors } from "@tauri-apps/api/window"
import { PhysicalPosition } from "@tauri-apps/api/dpi"
import { invoke } from "@tauri-apps/api/core"

const EDGE_THRESHOLD = 5
const BREATHE_LINE = 3
const HIDE_DELAY = 300
const ANIMATION_DURATION = 280

function easeOutCubic(t: number): number { return 1 - Math.pow(1 - t, 3) }
function easeOutBack(t: number): number { const c1 = 1.70158; const c3 = c1 + 1; return 1 + c3 * Math.pow(t - 1, 3) + c1 * Math.pow(t - 1, 2) }

export function useEdgeAutoHide() {
  const stateRef = useRef({
    hidden: false, savedX: 0, savedY: 0, edge: "" as "" | "top" | "left" | "right",
    hideTimer: null as ReturnType<typeof setTimeout> | null,
    animationFrame: null as number | null,
  })

  const getScreenRect = useCallback(async () => {
    const monitors = await availableMonitors()
    const win = getCurrentWindow(); const pos = await win.outerPosition()
    const m = monitors.find(m => pos.x >= m.position.x && pos.x < m.position.x + m.size.width && pos.y >= m.position.y && pos.y < m.position.y + m.size.height)
    if (m) return { x: m.position.x, y: m.position.y, w: m.position.x + m.size.width, h: m.position.y + m.size.height }
    return { x: 0, y: 0, w: 1920, h: 1080 }
  }, [])

  const animateWindow = useCallback(async (fromX: number, fromY: number, toX: number, toY: number, useSpring = false) => {
    const s = stateRef.current; if (s.animationFrame) cancelAnimationFrame(s.animationFrame)
    const win = getCurrentWindow(); const startTime = Date.now()
    const easing = useSpring ? easeOutBack : easeOutCubic
    const animate = async () => {
      const progress = Math.min((Date.now() - startTime) / ANIMATION_DURATION, 1)
      const ep = easing(progress)
      await win.setPosition(new PhysicalPosition(Math.round(fromX + (toX - fromX) * ep), Math.round(fromY + (toY - fromY) * ep)))
      if (progress < 1) s.animationFrame = requestAnimationFrame(animate)
    }
    await animate()
  }, [])

  const doHide = useCallback(async (edge: "top" | "left" | "right") => {
    const s = stateRef.current; if (s.hidden) return
    const win = getCurrentWindow(); const pos = await win.outerPosition(); const size = await win.outerSize()
    const screen = await getScreenRect()
    s.savedX = pos.x; s.savedY = pos.y; s.edge = edge
    let tx = pos.x, ty = pos.y
    if (edge === "top") ty = screen.y - size.height + BREATHE_LINE
    else if (edge === "left") tx = screen.x - size.width + BREATHE_LINE
    else if (edge === "right") tx = screen.w - BREATHE_LINE
    await animateWindow(pos.x, pos.y, tx, ty, false)
    s.hidden = true
    invoke("set_edge_hidden", { hidden: true, x: s.savedX, y: s.savedY, edge, sx: screen.x, sy: screen.y, sw: screen.w, sh: screen.h }).catch(() => {})
  }, [getScreenRect, animateWindow])

  const doShow = useCallback(async () => {
    const s = stateRef.current; if (!s.hidden) return
    const win = getCurrentWindow(); const pos = await win.outerPosition()
    await animateWindow(pos.x, pos.y, s.savedX, s.savedY, true)
    s.hidden = false; s.edge = ""
    invoke("set_edge_hidden", { hidden: false, x: 0, y: 0, edge: "", sx: 0, sy: 0, sw: 0, sh: 0 }).catch(() => {})
  }, [animateWindow])

  const checkEdge = useCallback(async () => {
    const s = stateRef.current; if (s.hidden) return null
    const win = getCurrentWindow(); const pos = await win.outerPosition(); const size = await win.outerSize()
    const screen = await getScreenRect()
    if (pos.y <= screen.y + EDGE_THRESHOLD) return "top"
    if (pos.x <= screen.x + EDGE_THRESHOLD) return "left"
    if (pos.x + size.width >= screen.w - EDGE_THRESHOLD) return "right"
    return null
  }, [getScreenRect])

  const onMouseLeave = useCallback(async () => {
    const edge = await checkEdge(); if (!edge) return
    const s = stateRef.current; if (s.hideTimer) clearTimeout(s.hideTimer)
    s.hideTimer = setTimeout(() => doHide(edge), HIDE_DELAY)
  }, [checkEdge, doHide])

  const onMouseEnter = useCallback(() => {
    const s = stateRef.current; if (s.hideTimer) { clearTimeout(s.hideTimer); s.hideTimer = null }
    if (s.hidden) doShow()
  }, [doShow])

  useEffect(() => { return () => { const s = stateRef.current; if (s.hideTimer) clearTimeout(s.hideTimer); if (s.animationFrame) cancelAnimationFrame(s.animationFrame) } }, [])

  return { onMouseLeave, onMouseEnter }
}
