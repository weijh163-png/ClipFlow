// 2026 年度官方精确申报纳税截止日字典
// 严格依据《税总办征科函〔2025〕64号》
// 规则：纳税期内有连续3日以上法定休假日的，按休假日天数顺延
const TAX_DEADLINES_2026: Record<number, { day: number; desc: string }> = {
  1:  { day: 20, desc: "元旦放假3天，顺延5天" },
  2:  { day: 24, desc: "春节放假9天，叠加周日顺延9天" },
  3:  { day: 16, desc: "15日为星期日，顺延1天" },
  4:  { day: 20, desc: "清明节放假3天，顺延5天" },
  5:  { day: 22, desc: "劳动节放假5天，顺延7天" },
  6:  { day: 15, desc: "无节假日影响，基准日申报" },
  7:  { day: 15, desc: "无节假日影响，基准日申报" },
  8:  { day: 17, desc: "15日为星期六，顺延2天" },
  9:  { day: 15, desc: "无节假日影响，基准日申报" },
  10: { day: 26, desc: "国庆节放假7天，顺延11天" },
  11: { day: 16, desc: "15日为星期日，顺延1天" },
  12: { day: 15, desc: "无节假日影响，基准日申报" },
}

// 降级兜底：通用周末顺延（用于 2027+ 等无官方字典的年份）
function getWeekendAdjustedDeadline(year: number, month: number, baseDay: number): number {
  const d = new Date(year, month - 1, baseDay)
  while (d.getDay() === 0 || d.getDay() === 6) {
    d.setDate(d.getDate() + 1)
  }
  return d.getDate()
}

export async function getTaxDeadline(year: number, month: number): Promise<Date> {
  let day: number
  if (year === 2026 && TAX_DEADLINES_2026[month]) {
    day = TAX_DEADLINES_2026[month].day
  } else if (year === 2025) {
    // 2025 年使用周末顺延兜底
    day = getWeekendAdjustedDeadline(year, month, 15)
  } else {
    // 2027+ 降级为纯周末顺延
    day = getWeekendAdjustedDeadline(year, month, 15)
  }
  return new Date(year, month - 1, day, 17, 0, 0, 0)
}

export function getTaxId(year: number, month: number): string {
  return `tax-${year}-${String(month).padStart(2, "0")}`
}

export function getTaxTitle(month: number): string {
  return `申报 ${month} 月增值税/附加税及相关合规填报`
}

// ═══════════════════════════════════════════
// 年度专项大征期节点
// ═══════════════════════════════════════════

export interface AnnualTaxNode {
  title: string
  day: number
  hour: number
  badgeText: string
  uniqueKey: string
}

// 2026 年度特定大征期节点字典（锁死截止日）
const ANNUAL_TAX_NODES_2026: Record<number, AnnualTaxNode[]> = {
  3: [
    { title: "【年度大征期】2025年度 经营所得个税汇算清缴截止", day: 31, hour: 17, badgeText: "个税汇算", uniqueKey: "annual-tax-geren-business-2025" },
  ],
  5: [
    { title: "【年度大征期】2025年度 企业所得税年度汇算清缴及财务年报同步截止", day: 31, hour: 17, badgeText: "企所得税年报", uniqueKey: "annual-tax-qiye-huan-2025" },
  ],
  6: [
    { title: "【年度大征期】2025年度 综合所得个税汇算清缴截止", day: 30, hour: 17, badgeText: "个税汇算", uniqueKey: "annual-tax-geren-zonghe-2025" },
  ],
  12: [
    { title: "【年度大征期】房产税（从价计征）、城镇土地使用税申报截止", day: 31, hour: 17, badgeText: "财产税", uniqueKey: "annual-tax-fangchan-2026" },
    { title: "【年度大征期】2026年度 车船税本年度集中申报纳税截止", day: 31, hour: 17, badgeText: "车船税", uniqueKey: "annual-tax-chechuan-2026" },
  ],
}

export function getAnnualTaxNodes(year: number, month: number): AnnualTaxNode[] {
  if (year === 2026 && ANNUAL_TAX_NODES_2026[month]) {
    return ANNUAL_TAX_NODES_2026[month]
  }
  return []
}

export function getAnnualTaxDeadline(year: number, month: number, node: AnnualTaxNode): Date {
  return new Date(year, month - 1, node.day, node.hour, 0, 0, 0)
}
