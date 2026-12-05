import test from "node:test"
import assert from "node:assert/strict"
import {
  canEdgeCollapse, clampHoverPct, inactiveAlpha, isDisplayMode, menuTheme, shouldFadeOnLeave,
  HOVER_PCT_DEFAULT, HOVER_PCT_MAX, HOVER_PCT_MIN,
} from "../src/lib/note-display.ts"

test("鼠标感应不透明度限制在 1%–30%，默认 3%", () => {
  assert.equal(HOVER_PCT_DEFAULT, 3)
  assert.equal(HOVER_PCT_MIN, 1)
  assert.equal(HOVER_PCT_MAX, 30)
  assert.equal(clampHoverPct(0), 1)
  assert.equal(clampHoverPct(1), 1)
  assert.equal(clampHoverPct(3), 3)
  assert.equal(clampHoverPct(30), 30)
  assert.equal(clampHoverPct(31), 30)
  assert.equal(clampHoverPct(2.6), 3)
  assert.equal(clampHoverPct(Number.NaN), 3)
})

test("只有鼠标感应模式会在离开时降低不透明度", () => {
  assert.equal(inactiveAlpha("hover", 1, 3), 0.03)
  assert.equal(inactiveAlpha("hover", 0.8, 3), 0.024)
  assert.equal(inactiveAlpha("hover", 1, 1), 0.01)
  assert.equal(inactiveAlpha("normal", 1, 3), 1)
  assert.equal(inactiveAlpha("desktop", 0.85, 3), 0.85)
})

test("编辑、拖选、拖窗、开设置面板或已贴边收起时不淡出", () => {
  const base = { mode: "hover", collapsed: false, settingsOpen: false, editing: false, selecting: false, dragging: false }
  assert.equal(shouldFadeOnLeave(base), true)
  for (const key of ["collapsed", "settingsOpen", "editing", "selecting", "dragging"]) {
    assert.equal(shouldFadeOnLeave({ ...base, [key]: true }), false, key)
  }
  assert.equal(shouldFadeOnLeave({ ...base, mode: "normal" }), false)
  assert.equal(shouldFadeOnLeave({ ...base, mode: "desktop" }), false)
})

test("贴边自动收起默认关闭，关闭时任何模式都不收边", () => {
  assert.equal(canEdgeCollapse(false, "normal"), false)
  assert.equal(canEdgeCollapse(false, "hover"), false)
  assert.equal(canEdgeCollapse(true, "normal"), true)
  assert.equal(canEdgeCollapse(true, "hover"), true)
  assert.equal(canEdgeCollapse(true, "desktop"), false)
})

test("右键菜单配色跟随便签纸色", () => {
  const yellow = menuTheme("yellow")
  assert.equal(yellow.bg, "#fff8dd")
  assert.equal(yellow.ink, "#423a26")
  const blue = menuTheme("blue")
  assert.notEqual(blue.bg, yellow.bg)
  // 未知颜色回落到默认纸色，不会出现空配色
  assert.equal(menuTheme("unknown").bg, yellow.bg)
})

test("显示模式只接受三种合法值", () => {
  assert.equal(isDisplayMode("normal"), true)
  assert.equal(isDisplayMode("hover"), true)
  assert.equal(isDisplayMode("desktop"), true)
  assert.equal(isDisplayMode("always"), false)
  assert.equal(isDisplayMode(undefined), false)
})
