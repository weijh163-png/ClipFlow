import assert from 'node:assert/strict'
import { test } from 'node:test'
import { shortcutIcon, dockEdge, fitPanel } from '../src/lib/quick-access-geometry.ts'

test('restore disconnected monitor position into visible work area', () => {
  const area = { x: 0, y: 0, width: 1920, height: 1040 }
  assert.deepEqual(fitPanel(3800, -500, area, 1), { x: 1620, y: 0, width: 300, height: 400 })
})
test('all four edge tabs stay visible on a negative-origin high-DPI display', () => {
  const area = { x: -2560, y: -100, width: 2560, height: 1400 }
  for (const [edge, x, y] of [['left', -2560, 0], ['right', -450, 0], ['top', -2000, -100], ['bottom', -2000, 700]]) {
    const panel = fitPanel(x, y, area, 1.5)
    assert.equal(dockEdge(panel, area, 1.5), edge)
    const tab = shortcutIcon(panel, area, 1.5)
    assert.ok(tab.x >= area.x && tab.y >= area.y)
    assert.ok(tab.x + tab.width <= area.x + area.width)
    assert.ok(tab.y + tab.height <= area.y + area.height)
  }
  assert.equal(dockEdge(fitPanel(-1800, 100, area, 1.5), area, 1.5), null)
  assert.equal(shortcutIcon(fitPanel(-1800, 100, area, 1.5), area, 1.5).width, 72)
})
