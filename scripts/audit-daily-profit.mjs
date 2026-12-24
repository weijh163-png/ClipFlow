// Read-only independent verification of the Rust offline selection_benchmark fixture.
// node --no-warnings scripts/audit-daily-profit.mjs <fixture>/<prefix>-market.json
import { DatabaseSync } from "node:sqlite"
import { createHash } from "node:crypto"
import { readFileSync } from "node:fs"
import { dirname, join } from "node:path"
import { inflateSync } from "node:zlib"
import assert from "node:assert/strict"

const path=process.argv[2]
assert(path,"需要传入选股回放的市场快照 JSON")
const snapshot=JSON.parse(readFileSync(path,"utf8"))
const open=name=>new DatabaseSync(join(dirname(path),"market-library",name+".sqlite3"),{readOnly:true})
const market=open("daily"), db=open("structures")
const version="day-8-patient"
const result=JSON.parse(db.prepare("SELECT summary FROM day_summary WHERE version=?").get(version).summary)
const recent=market.prepare("SELECT payload FROM bars WHERE code=? AND through=?")
const archive=market.prepare("SELECT payload FROM daily_archive WHERE code=? AND digest=? AND through=?")
const trades=[],patient=[]
const mean=xs=>xs.length?xs.reduce((s,x)=>s+x,0)/xs.length:null
function same(actual,expected,source) {
  assert(actual===expected || (Number.isFinite(actual) && Number.isFinite(expected) && Math.abs(actual-expected)<1e-10),source+" "+actual+" / "+expected)
}
const board=c=>c.startsWith("68")?"科创板":c.startsWith("30")?"创业板":c.startsWith("92")?"北交所":"主板"
let stocks=0
for(const {code,digest,samples} of db.prepare("SELECT code,digest,samples FROM day_replay WHERE version=? AND session=?").iterate(version,snapshot.session)){
  const data=JSON.parse(samples)
  stocks++
  if(!data.trades.length && !data.patient.length)continue
  const bytes=(archive.get(code,digest,snapshot.session)??recent.get(code,snapshot.session)).payload
  assert.equal(createHash("sha256").update(bytes).digest("hex"),digest)
  const bars=JSON.parse(inflateSync(bytes))
  const qty=code.startsWith("68")?200:100
  const pay=p=>p*qty*1.001+Math.max(5,p*qty*1.001*.0003)
  const receive=p=>p*qty*.999*.9995-Math.max(5,p*qty*.999*.0003)
  for(const [source,dest] of [[data.trades,trades],[data.patient,patient]]){
    const last=new Map()
    for(const {kind,date,horizon_end:end,replay:t} of source){
      const i=bars.findIndex(b=>b.time===date), entry=bars[i+1], exit=bars.find(b=>b.time===t.exited)
      assert(i>=59 && i+20<bars.length-1 && bars[i+20].time===end && end<snapshot.session)
      assert(entry.time===t.entered && entry.time<t.exited && t.exited<snapshot.session)
      assert(entry.volume>0 && entry.high>entry.low && exit.volume>0 && exit.high>exit.low)
      assert(!last.has(kind)||last.get(kind)<date)
      last.set(kind,t.exited)
      const fill=t.fill
      assert.equal(fill.shares,qty)
      same(fill.open,entry.open,code)
      // The simulator deliberately caps a favorable gap at the target.
      if(fill.exit<exit.low-1e-9)assert(t.reason.includes("按目标价保守退出"))
      assert(fill.exit<=exit.high+1e-9)
      if(fill.deferred)same(fill.exit,exit.open,code)
      if(dest===patient){
        assert(pay(entry.open)<=receive(bars[i].close)+1e-8)
        assert((pay(bars[i].close)-receive(bars[i].close))/(qty*bars[i].close)<=.01+1e-10)
      }
      const net=receive(fill.exit)/pay(entry.open)-1
      same(net,t.netReturn,code)
      dest.push({group:board(code)+" · "+kind,date,end,exit:t.exited,net,gross:fill.exit/entry.open-1,deferred:fill.deferred,reason:t.reason})
    }
  }
}
assert.equal(stocks,result.stocks)
assert.equal(trades.length,result.settled)
function checkGroup(rows,group,split){
  if(!split){
    const dates=[...new Set(rows.map(r=>r.date))].sort()
    split=dates[Math.floor(dates.length*.7)]??""
  }
  assert.equal(split,group.split)
  const train=rows.filter(r=>r.end<split && r.exit<split)
  const test=rows.filter(r=>r.date>=split)
  for(const [label,sample,expected] of [["history",train,group.historyDaily],["test",test,group.testDaily]]){
    const days=Object.values(Object.groupBy(sample,r=>r.date))
    assert.equal(sample.length,group[label].settled)
    same(mean(sample.map(r=>r.net)),group[label].mean,label)
    same(mean(sample.map(r=>r.gross)),group[label+"_gross"],label+" gross")
    same(mean(days.map(d=>mean(d.map(r=>r.net)))),expected,label+" per-day")
  }
  return {train,test}
}
const {test}=checkGroup(trades,result.baseline)
checkGroup(patient,result.patient,result.baseline.split)
// Counterfactual only. Hold the actual fills fixed to isolate fees and
// slippage. This never changes the application rating or the sample set.
const grossGroups=new Set()
const byDay=sample=>mean(Object.values(Object.groupBy(sample,r=>r.date)).map(day=>mean(day.map(r=>r.gross))))
for(const [key,rows] of Object.entries(Object.groupBy(trades,r=>r.group))){
  const group=result.groups[key]
  const windows=checkGroup(rows,group)
  if(group.history.settled>=60 && group.test.settled>=20 && group.dates>=30 &&
    group.history_gross>0 && group.test_gross>0 && byDay(windows.train)>0 && byDay(windows.test)>0){
    grossGroups.add(key)
  }
}
market.close()
db.close()
const filtered=snapshot.rows.filter(r=>r.buy&&!r.sell&&!/ST|退/i.test(r.name))
const tech=filtered.filter(r=>r.technical)
const passed=tech.filter(r=>r.buy.state==="日线通过")
for(const r of passed){
  const v=r.buy.screening.review
  assert(snapshot.fresh && v.training>=60 && v.holdout>=20 && v.days>=30)
  assert(v.testDayMean>0 && v.trainDayMean>0 && r.buy.statistics.mean>0 && r.buy.outOfSampleMean>0)
  assert(r.buy.statistics.tailDraw>=-.15 && r.buy.executable===false)
}
const count=(items,f)=>Object.fromEntries(Object.entries(Object.groupBy(items,f)).map(([key,list])=>[key,list.length]))
console.log(JSON.stringify({session:snapshot.session,fresh:snapshot.fresh,stocks,patterns:filtered.length,technical:tech.length,passed:passed.length,
  grossEligible:tech.filter(r=>grossGroups.has(r.buy.screening?.review?.group)).length,
  reasons:count(tech,r=>r.buy.reason),samples:trades.length,patient:patient.length,delayed:trades.filter(t=>t.deferred).length,exits:count(test,r=>r.reason),
  gross:result.baseline.test_gross,net:result.baseline.test.mean,stableDays:result.baseline.testDaily,patientReturn:result.patient.test.mean},null,2))
