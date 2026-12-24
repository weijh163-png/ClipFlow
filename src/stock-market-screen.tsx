import { useState } from "react"
import { ClosingOdds, OddsAmount, useClosingOdds } from "./stock-odds"
import { invoke } from "@tauri-apps/api/core"
import { save } from "@tauri-apps/plugin-dialog"

export type MarketMode = "saved" | "local" | "update" | "archive"
export type MarketScope = "market" | "decline"
export type MarketProgress = {
  kind: "market_progress"; stage?:string; completed: number; total: number; downloaded: number; failed: number; session: string
}
type MarketRow = {
  code: string; name: string; market: string; date: string; price: number; target: number; downside: number
  stop: number; net: number; ceiling: number; targetBasis: string; downsideBasis: string; decline10?:number
}
export type MarketResult = {
  session?: string | null; total: number; cached: number; current: number; scored: number; qualified: number; riskMarked: number
  source: string; minimum: number; seconds: number; createdAt: string; rows: MarketRow[]
  scope?:MarketScope; comparisonDay?:string|null; scopeCount?:number; declineMeasured?:number
  coverage: Record<string, { total: number; cached: number; current: number; rosterDate: string }>
  update?: { downloaded: number; failed: number; warning?: string } | null
}

export function MarketScreen({ result, active, progress, notice, scope, onCancel, openStock, stockBusy, configured }: {
  result?: MarketResult | null; active?: MarketMode; progress?: MarketProgress; notice: string
  scope:MarketScope; onCancel: () => void
  openStock: (code: string, mode: "local"|"quick") => void; stockBusy: boolean; configured: boolean
}) {
  const [page, setPage] = useState(0)
  const [exportNotice, setExportNotice] = useState("")
  const pageSize = 40
  const pages = Math.max(1, Math.ceil((result?.rows.length ?? 0)/pageSize))
  const index = Math.min(page,pages-1)
  const closing=useClosingOdds(result?.rows.slice(index*pageSize,(index+1)*pageSize).map(row=>row.code)??[],result?.createdAt)
  const number = (n:number) => n.toFixed(2)
  const count = (n:number) => n.toLocaleString("zh-CN")
  const decline = scope==="decline"
  async function exportRows() {
    if (!result?.rows.length) return
    try {
      const path = await save({defaultPath: `${decline?"近十日急跌":"全A股"}净值博率_${result.session}.xlsx`,filters:[{name:"Excel 工作簿",extensions:["xlsx"]}]})
      if (!path) return
      const rows = result.rows.map(row => [row.code,row.name,number(row.price),number(row.ceiling),number(row.price-row.ceiling),
        String(row.net),number(row.target),number(row.downside),"公告和估值待复核",
        row.decline10==null?"日线初筛":`近十日下跌 ${number(row.decline10*100)}%`,row.date])
      await invoke("stock_screen_export",{path,rows})
      setExportNotice(`已导出 ${count(rows.length)} 只初筛候选。`)
    } catch (reason) {setExportNotice(String(reason))}
  }
  return <div className="sr-market-scan" aria-label="全 A 股扫描">
    <div className="sr-actions">
      {active && active!=="saved" && <button className="sr-button" onClick={onCancel}>停止扫描</button>}
      <button className="sr-button" disabled={!result?.rows.length} onClick={()=>void exportRows()}>导出候选</button>
    </div>
    <p className="sr-meta">覆盖沪、深、北普通 A 股。用波段日线估算，涨跌各 50%，扣除双向 0.2% 成本。</p>
    {active && <div className="sr-market-progress" role="status">
      {active==="saved" ? "读取上次扫描" : active==="local" ? "正在用本地日线重算" : progress
        ? <>{progress.stage??"收盘日线"} · 已处理 {count(progress.completed)} / {count(progress.total)} · 新更新 {count(progress.downloaded)} · 待补 {count(progress.failed)}
            <progress max={progress.total || 1} value={progress.completed} aria-label="全市场更新进度" /></>
        : active==="archive"?"正在准备历史日线，支持停止后续传":"核对交易所名录和最近已完成交易日"}
    </div>}
    {(notice || exportNotice) && <p className="sr-meta" role="status">{notice || exportNotice}</p>}
    {result ? <>
      <p className="sr-meta">{result.session ? `按 ${result.session} 收盘价` : "本地还没有完整的交易日"}
        {" · "}名单 {count(result.total)} 只 · 已缓存 {count(result.cached)} 只 · 可计算 {count(result.scored)} 只
        {" · "}净值博率高于 {result.minimum} 倍 {count(result.qualified)} 只
        {" · "}本轮耗时 {result.seconds} 秒</p>
      {decline && <p className="sr-meta">{result.comparisonDay
        ? `与 ${result.comparisonDay} 收盘价相比，已核算 ${count(result.declineMeasured ?? 0)} 只，其中跌幅超过 30% 的有 ${count(result.scopeCount ?? 0)} 只。`
        : "缺少用于对比的交易日，请点「更新行情并筛选」补齐。"} </p>}
      {result.update?.warning && <p className="sr-value-warn">{result.update.warning}</p>}
      {result.session && result.current<result.total && <p className="sr-meta">仍有 {count(result.total-result.current)} 只缺本轮日线或未更新。再次更新可补齐。</p>}
      <details className="sr-market-coverage"><summary>查看三地覆盖和数据日期</summary>
        <p className="sr-meta">{result.source} · 本轮日期 {result.session || "待建立"} · 扫描时间 {result.createdAt.slice(0,19).replace("T"," ")}</p>
        <ul>{Object.entries(result.coverage).map(([key,item])=><li key={key}>
          {{SH:"上交所",SZ:"深交所",BJ:"北交所"}[key] || key} · 名录 {item.rosterDate} · 本轮行情 {count(item.current)} / {count(item.total)} · 已缓存 {count(item.cached)}
        </li>)}</ul>
        <p className="sr-meta">范围内有日线但价位依据不足或带风险警示的股票共 {count((result.scopeCount ?? result.current)-result.scored)} 只，其中简称风险警示 {count(result.riskMarked)} 只。</p>
      </details>
      {result.rows.length > 0 ? <>
        <div className="sr-value-table"><table>
          <thead><tr><th>股票</th><th>参考价</th><th>买入上限</th><th>净值博率</th>{decline && <th>近 10 日跌幅</th>}<th>目标价 / 下行价</th><th>复核</th></tr></thead>
          <tbody>{result.rows.slice(index*pageSize,(index+1)*pageSize).map(row=><tr key={row.code}>
            <th scope="row">{row.name} <small>{row.code}</small></th>
            <td>{number(row.price)} 元</td><td>{number(row.ceiling)} 元</td>
            <td><OddsAmount value={row.net}/><br/>{closing?.error || <ClosingOdds basis={closing?.value} row={closing?.value?.rows[row.code]}/>}</td>
            {decline && <td>{row.decline10==null?"—":`−${number(row.decline10*100)}%`}</td>}
            <td title={`${row.targetBasis}\n${row.downsideBasis}`}>{number(row.target)} / {number(row.downside)} 元</td>
            <td><div className="sr-screen-links">
              <button disabled={stockBusy} onClick={()=>openStock(row.code,"local")}>个股复核</button>
              {configured && <button disabled={stockBusy} onClick={()=>openStock(row.code,"quick")}>AI 复核</button>}
            </div></td>
          </tr>)}</tbody>
        </table></div>
        {pages > 1 && <div className="sr-actions">
          <button className="sr-button" disabled={!index} onClick={()=>setPage(index-1)}>上一页</button>
          <span>{index+1} / {pages} 页</span>
          <button className="sr-button" disabled={index>=pages-1} onClick={()=>setPage(index+1)}>下一页</button>
        </div>}
        <p className="sr-meta">点击个股复核可刷新报价和公告，核对上限与风险线。</p>
      </> : <p className="sr-meta">{result.cached ? "本轮已完成计算的股票中没有达标候选，待补数据见覆盖明细。" : "先更新行情建立本地日线库。首次可分次完成。"}</p>}
    </> : !active && <p className="sr-meta">有本地日线时直接筛选。首次需要下载日线，进度会随下载保存。</p>}
  </div>
}
