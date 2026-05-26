import { useEffect, useRef, useCallback, useState } from "react"
import { getCurrentWindow, availableMonitors } from "@tauri-apps/api/window"
import { PhysicalPosition } from "@tauri-apps/api/dpi"
import { invoke } from "@tauri-apps/api/core"

const EDGE_THRESHOLD = 5
const BREATHE_LINE = 4
const HIDE_DELAY = 300
const ANIMATION_DURATION = 280
const OPACITY_DELAY = 500
const FADE_DURATION = 400
const IDLE_OPACITY = 0.3

function easeOutCubic(t: number): number { return 1 - Math.pow(1 - t, 3) }
function easeOutBack(t: number): number { const c1 = 1.70158; const c3 = c1 + 1; return 1 + c3 * Math.pow(t - 1, 3) + c1 * Math.pow(t - 1, 2) }
function easeInOutCubic(t: number): number { return t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2 }

export function useEdgeAutoHide({ autoOpacity = true }: { autoOpacity?: boolean } = {}) {
  const [isEdgeHidden, setIsEdgeHidden] = useState(false)
  const stateRef = useRef({
    hidden: false, savedX: 0, savedY: 0, edge: "" as "" | "top" | "left" | "right",
    hideTimer: null as ReturnType<typeof setTimeout> | null,
    opacityTimer: null as ReturnType<typeof setTimeout> | null,
    animationFrame: null as number | null,
    opacityAnimFrame: null as number | null,
    currentOpacity: 1.0,
  })

  const getScreenRect = useCallback(async () => {
    const monitors = await availableMonitors(); const win = getCurrentWindow(); const pos = await win.outerPosition()
    const m = monitors.find(m => pos.x >= m.position.x && pos.x < m.position.x + m.size.width && pos.y >= m.position.y && pos.y < m.position.y + m.size.height)
    if (m) return { x: m.position.x, y: m.position.y, w: m.position.x + m.size.width, h: m.position.y + m.size.height }
    return { x: 0, y: 0, w: 1920, h: 1080 }
  }, [])

  const animateOpacity = useCallback(async (target: number) => {
    const s = stateRef.current
    if (s.opacityAnimFrame) cancelAnimationFrame(s.opacityAnimFrame)
    const from = s.currentOpacity
    if (Math.abs(from - target) < 0.01) return
    const startTime = Date.now()
    const animate = async () => {
      const elapsed = Date.now() - startTime
      const progress = Math.min(elapsed / FADE_DURATION, 1)
      const eased = easeInOutCubic(progress)
      const current = from + (target - from) * eased
      s.currentOpacity = current
      invoke("set_window_opacity", { opacity: current }).catch(() => {})
      if (progress < 1) {
        s.opacityAnimFrame = requestAnimationFrame(animate)
      }
    }
    await animate()
  }, [])

  const setOpacity = useCallback(async (v: number) => {
    const s = stateRef.current
    if (s.opacityAnimFrame) cancelAnimationFrame(s.opacityAnimFrame)
    s.currentOpacity = v
    invoke("set_window_opacity", { opacity: v }).catch(() => {})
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
    await setOpacity(1)
    await animateWindow(pos.x, pos.y, tx, ty, false)
    s.hidden = true
    setIsEdgeHidden(true)
    invoke("set_edge_hidden", { hidden: true, x: s.savedX, y: s.savedY, edge, sx: screen.x, sy: screen.y, sw: screen.w, h: screen.h }).catch(() => {})
  }, [getScreenRect, animateWindow, setOpacity])

  const doShow = useCallback(async () => {
    const s = stateRef.current; if (!s.hidden) return
    const win = getCurrentWindow(); const pos = await win.outerPosition()
    await animateWindow(pos.x, pos.y, s.savedX, s.savedY, true)
    s.hidden = false; s.edge = ""
    setIsEdgeHidden(false)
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
    const s = stateRef.current
    if (s.opacityTimer) clearTimeout(s.opacityTimer)
    if (s.hidden) return
    if (autoOpacity) s.opacityTimer = setTimeout(() => { if (!s.hidden) animateOpacity(IDLE_OPACITY) }, OPACITY_DELAY)
    const edge = await checkEdge(); if (!edge) return
    if (s.hideTimer) clearTimeout(s.hideTimer)
    s.hideTimer = setTimeout(() => doHide(edge), HIDE_DELAY)
  }, [checkEdge, doHide, animateOpacity, autoOpacity])

  const onMouseEnter = useCallback(() => {
    const s = stateRef.current
    if (s.hideTimer) { clearTimeout(s.hideTimer); s.hideTimer = null }
    if (s.opacityTimer) { clearTimeout(s.opacityTimer); s.opacityTimer = null }
    if (autoOpacity) animateOpacity(1)
    if (s.hidden) doShow()
  }, [doShow, animateOpacity, autoOpacity])

  // 失焦即隐
  useEffect(() => {
    const unlisten = getCurrentWindow().onFocusChanged(({ payload: focused }) => {
      if (!focused) {
        const s = stateRef.current
        if (!s.hidden) {
          // 延迟检查：短暂失焦（如弹窗）不触发隐藏
          setTimeout(async () => {
            const s2 = stateRef.current
            if (s2.hidden) return
            const edge = await checkEdge()
            if (edge) doHide(edge)
          }, 400)
        }
      }
    })
    return () => { unlisten.then((f: () => void) => f()) }
  }, [checkEdge, doHide])

  useEffect(() => { return () => {
    const s = stateRef.current
    if (s.hideTimer) clearTimeout(s.hideTimer)
    if (s.opacityTimer) clearTimeout(s.opacityTimer)
    if (s.animationFrame) cancelAnimationFrame(s.animationFrame)
    if (s.opacityAnimFrame) cancelAnimationFrame(s.opacityAnimFrame)
  } }, [])

  return { onMouseLeave, onMouseEnter, isEdgeHidden }
}
