import assert from "node:assert/strict"
import test from "node:test"
import { chartPoints, chartRangeIndexes, changeLabel, minuteSessions, percentChange, sessionBase, sessionPlot } from "../src/stock-chart-data.ts"

const point = (time,close) => ({time,close,open:close,low:close,high:close,volume:1})
const bars = [10,11,9.9,9.9,10].map((price,i)=>point("2026-12-0"+(i+1),price))

test("按上根收盘计算，首根和无效基准不猜涨幅",()=>{
  const rows = chartPoints(bars,0,4,1)
  assert.deepEqual(rows.map(row=>changeLabel(row.change)),["—","+10.00%","-10.00%","0.00%","+1.01%"])
  for(const base of [0,-1,NaN,undefined,Infinity]) assert.equal(percentChange(10,base),null)
  assert.equal(changeLabel(-0.004),"0.00%")
})

test("缩放仍取视窗外的前收，全景按区间首根之前至末根计算",()=>{
  const view = {from:bars[1].time,through:bars[3].time}
  for(const input of [bars,[...bars,point("2026-12-06",12)]]) {
    const {startIndex,endIndex} = chartRangeIndexes(input,"valueDay",view)
    assert.deepEqual([startIndex,endIndex],[1,3])
    const [first,next] = chartPoints(input,startIndex,endIndex,2)
    assert.equal(first.base,10)
    assert.equal(changeLabel(first.change),"-1.00%")
    assert.equal(first.volume,2)
    assert.equal(next.base,9.9)
  }
})

test("分时按交易日拆分，剔除午休、未来分钟，保留断档，自动更新不混入上一日",()=>{
  const minutes = ["2026-12-01 15:00","2026-12-02 09:31","2026-12-02T11:30:00","2026-12-02 12:30","2026-12-02 13:01","2026-12-02 13:02"].map((time,i)=>point(time,10+i))
  const sessions=minuteSessions(minutes,"2026-12-02T13:01:00+08:00")
  assert.equal(sessions.size,2)
  const today=sessions.get("2026-12-02")
  assert.deepEqual(today.map(p=>p.close),[11,12,14])
  const plot=sessionPlot(today)
  assert.equal(plot.find(p=>p.minute===2).close,undefined)
  assert.equal(plot.find(p=>p.minute===122).close,14)
  assert.equal(minuteSessions(minutes,"2026-12-02 13:02").get("2026-12-02").length,4)
})

test("分时优先使用同日报价的昨收，回看历史只能取对应日期的不复权前收",()=>{
  const quote={provider_time:"2026-12-03 11:30:02",last_close:10.88}
  assert.equal(sessionBase("2026-12-03",quote,bars),10.88)
  assert.equal(sessionBase("2026-12-02",quote,bars),10)
  assert.equal(sessionBase("2026-12-01",quote,bars),undefined)
  assert.equal(sessionBase("2026-12-09",quote,bars),undefined)
})
