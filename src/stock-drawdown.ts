// Window lengths count completed trading bars, including the close being evaluated.
export const drawdownPeriods = [3, 5, 10, 30, 120, 250] as const
export type DrawdownPeriod = typeof drawdownPeriods[number]
export const defaultDrawdown: Record<DrawdownPeriod, number> = {
  3: 3, 5: 5, 10: 8, 30: 15, 120: 30, 250: 30,
}
