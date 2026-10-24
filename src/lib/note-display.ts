/**
 * 桌面便签显示模式的纯逻辑：便于单测，界面只负责调用。
 *
 * 显示模式 normal/desktop/hover 与「贴边自动收起」是两个维度：
 * - 模式决定鼠标进出时是否改变不透明度；
 * - 贴边收起只在开关开启且真的收起时才接管可见性。
 */
import { NOTE_COLORS, type NoteColor } from "./note-colors.ts"

export type NoteDisplayMode = "normal" | "desktop" | "hover"

export const HOVER_PCT_MIN = 1
export const HOVER_PCT_MAX = 30
export const HOVER_PCT_DEFAULT = 3

export const DISPLAY_MODE_LABELS: Record<NoteDisplayMode, string> = {
  normal: "普通窗口",
  desktop: "贴在桌面",
  hover: "鼠标感应",
}

export function isDisplayMode(value: unknown): value is NoteDisplayMode {
  return value === "normal" || value === "desktop" || value === "hover"
}

/** 鼠标感应不透明度百分比：整数、1–30，非法值回落默认 3。 */
export function clampHoverPct(value: number): number {
  if (!Number.isFinite(value)) return HOVER_PCT_DEFAULT
  return Math.min(HOVER_PCT_MAX, Math.max(HOVER_PCT_MIN, Math.round(value)))
}

/** 便签在“非激活”时的窗口透明度（0–1）。 */
export function inactiveAlpha(mode: NoteDisplayMode, userOpacity: number, pct: number): number {
  const base = Math.min(1, Math.max(0.05, Number.isFinite(userOpacity) ? userOpacity : 1))
  if (mode !== "hover") return base
  const ratio = clampHoverPct(pct) / 100
  return Math.min(1, Math.max(0.01, base * ratio))
}

/** 鼠标离开时是否允许淡出：只有感应模式、未贴边收起、没有在编辑/拖选/拖窗/开面板时。 */
export function shouldFadeOnLeave(input: {
  mode: NoteDisplayMode
  collapsed: boolean
  settingsOpen: boolean
  editing: boolean
  selecting: boolean
  dragging: boolean
}): boolean {
  if (input.mode !== "hover") return false
  if (input.collapsed || input.settingsOpen || input.editing || input.selecting || input.dragging) return false
  return true
}

/** 贴边自动收起是否应生效：开关关闭时任何情况都不收起。 */
export function canEdgeCollapse(enabled: boolean, mode: NoteDisplayMode): boolean {
  // 贴桌面模式不参与鼠标收边，避免和固定显示冲突
  return enabled && mode !== "desktop"
}

/** 右键菜单配色跟随便签纸色，保证在浅色纸上仍有足够对比度。 */
export function menuTheme(color: string): { bg: string; ink: string; dot: string } {
  const palette = NOTE_COLORS[color as NoteColor] ?? NOTE_COLORS.yellow
  return { bg: palette.paper, ink: palette.ink, dot: palette.dot }
}
