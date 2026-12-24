import assert from "node:assert/strict"
import test from "node:test"
import { defaults, flow, scan } from "../src/stock-etf-engine.ts"

const dates = ["2026-12-09", "2026-12-10", "2026-12-11"]
const times = ["0930","0931","0932","0933","0934","0935","0936","0937","0938","0939","0940","0941","0942"]
const ticks = (n) => times.map((t,i)=>[t,4,1e8+i*n])
function fixture() {
  return {
    dates, previous:{[dates[2]]:dates[1],[dates[1]]:dates[0]},
    series:{a:{[dates[0]]:ticks(4e6),[dates[1]]:ticks(4e6),[dates[2]]:ticks(2e7)}},
    shares:{a:{[dates[1]]:20000,[dates[2]]:25000}},
    groups:[{name:"示例", codes:["a"],index:"",industry:false}]
  }
}
const analyze = tape=>scan(tape,dates[2],false,defaults)

test("5-minute deltas compare the same clocks, require three consecutive windows and cool down",()=>{
  const result = analyze(fixture())
  assert.deepEqual(result.events.map(e=>[e.time,e.amount,e.multiple]),[["0942",1,5],["0937",1,5]])
  assert.equal(result.overlap.length,1)
  assert.equal(result.both.length,0)
  assert.equal(result.groups[0].points.at(-1).avg,1.48)
})

test("no alerts with a single prior session or across lunch or a missing minute",()=>{
  const t=fixture()
  delete t.series.a[dates[0]]
  assert.equal(analyze(t).tested,0)
  for(const date of dates) {
    t.series.a[date]=ticks(date===dates[2]?2e7:4e6).slice(0,9)
    t.series.a[date].splice(6,1)
  }
  assert.equal(analyze(t).events.length,0)
  for(const day of dates) t.series.a[day].splice(6,2,["1300",4,4e8],["1301",4,6e8])
  assert.equal(analyze(t).events.length,0)
})

test("only adjacent published sessions with a closing tick count, with correct units and sign",()=>{
  const t=fixture()
  assert.equal(flow(t,"a",dates[2]),null)
  t.series.a[dates[2]].push(["1500",4,5e8])
  assert.equal(analyze(t).net,2)
  assert.equal(analyze(t).both.length,1)
  t.shares.a[dates[2]]=15000
  assert.equal(analyze(t).net,-2)
  assert.equal(analyze(t).both.length,0)
  t.shares.a[dates[2]]=20000
  assert.equal(analyze(t).net,0)
  delete t.previous[dates[2]]
  assert.equal(analyze(t).net,null)
})

test("stale quotes and uncompleted minutes do not create cross confirmations",()=>{
  const t=fixture()
  t.updated=dates[2]+" 09:36:55"
  assert.equal(analyze(t).events.length,0)
  t.series.a[dates[2]].push(["1500",4,5e8])
  t.fresh=["b"]
  const result=analyze(t)
  assert.equal(result.amount,null)
  assert.equal(result.daily[0].net,null)
  assert.equal(result.covered,0)
})

test("simultaneous alerts across funds count once per code",()=>{
  const t=fixture()
  t.series.b=t.series.a
  t.groups[0].codes.push("b")
  assert.equal(analyze(t).overlap.length,2)
  assert.equal(analyze(t).groups[0].points.at(-1).current,6.8)
})
