export type SimpleStatus = "buy" | "sell" | "wait"

export type SimplePlan = {
  ceiling: number
  target: number
  stop: number
  net: number
  position: number
}

export type SimpleDecision = {
  status: SimpleStatus
  reason: string
  plan?: SimplePlan
  validation?: {
    training: number
    holdout: number
    trainMean?: number | null
    testMean?: number | null
    trainDayMean?: number | null
    testDayMean?: number | null
    win?: number | null
    split: string
  }
}

export type SimpleHolding = { session: string; stop: number; target: number }

export const simpleLabels = { buy: "B 买入机会", sell: "S 卖出提醒", wait: "等待" }

// A recorded plan is frozen when the user elects to follow it. Later signals
// cannot move its original target or loss limit. All comparisons are on close.
export function simpleDecision(
  row: {price:number; simple?:SimpleDecision | null} | undefined,
  ready: boolean,
  fresh: boolean,
  holding?: SimpleHolding,
): SimpleDecision {
  if (!row || !fresh) return {status:"wait",reason:"等待最新收盘行情"}
  const validHolding = holding && Number.isFinite(holding.stop) && Number.isFinite(holding.target)
    && holding.stop > 0 && holding.target > holding.stop
  if (validHolding) {
    if (row.price <= holding.stop) return {status:"sell",reason:"收盘已跌破原计划失效价"}
    if (row.price >= holding.target) return {status:"sell",reason:"收盘已达到原计划目标价"}
  }
  if (!ready) return {status:"wait",reason:"正在核验买卖规则"}
  if (row.simple?.status==="sell") return row.simple
  if (validHolding) return {status:"wait",reason:"已跟踪买入计划，等待卖点"}
  return row.simple ?? {status:"wait",reason:"暂无确认的止跌企稳信号"}
}
