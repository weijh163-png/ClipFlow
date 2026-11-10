export type Area = { x: number; y: number; width: number; height: number }
export type Edge = 'left' | 'right' | 'top' | 'bottom'

export function fitPanel(x: number, y: number, area: Area, scale: number): Area {
  const width = Math.min(Math.round(300 * scale), area.width)
  const height = Math.min(Math.round(400 * scale), area.height)
  return { x: Math.round(Math.max(area.x, Math.min(x, area.x + area.width - width))), y: Math.round(Math.max(area.y, Math.min(y, area.y + area.height - height))), width, height }
}

export function dockEdge(panel: Area, area: Area, scale: number): Edge | null {
  const distances: [Edge, number][] = [['left', Math.abs(panel.x - area.x)], ['right', Math.abs(panel.x + panel.width - area.x - area.width)], ['top', Math.abs(panel.y - area.y)], ['bottom', Math.abs(panel.y + panel.height - area.y - area.height)]]
  distances.sort((a, b) => a[1] - b[1])
  return distances[0][1] <= 24 * scale ? distances[0][0] : null
}

export function shortcutIcon(panel: Area, area: Area, scale: number): Area {
  const edge = dockEdge(panel, area, scale)
  const size = Math.min(Math.round(48 * scale), area.width, area.height)
  const strip = Math.min(Math.round(28 * scale), size)
  return { x: edge === 'right' ? area.x + area.width - strip : panel.x, y: edge === 'bottom' ? area.y + area.height - strip : panel.y,
    width: edge === 'left' || edge === 'right' ? strip : size, height: edge === 'top' || edge === 'bottom' ? strip : size }
}
