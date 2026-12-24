import assert from "node:assert/strict"
import test from "node:test"
import {buildPool,failedGroups,reviewLines,reviewSummary,priceStatus,setupName,limit,mergeSignals,orderRows,priceSelection} from "../src/stock-selection-engine.ts"
import {simpleDecision} from "../src/stock-simple.ts"

test("极简模式使用当前已验证信号，持仓计划目标与失效优先，过期行情等待",()=>{
  const row={price:10,simple:{status:"buy",reason:"通过"}}
  const holding={session:"2026-12-21",target:12,stop:9}
  assert.equal(simpleDecision(row,true,true).status,"buy")
  assert.equal(simpleDecision(row,false,true).status,"wait")
  assert.equal(simpleDecision(row,true,false).status,"wait")
  assert.equal(simpleDecision(row,true,true,holding).status,"wait")
  assert.equal(simpleDecision({...row,price:12},true,true,holding).status,"sell")
  assert.equal(simpleDecision({...row,price:9},true,true,holding).status,"sell")
  assert.equal(simpleDecision({...row,price:9},true,false,holding).status,"wait")
  assert.equal(simpleDecision({...row,simple:{status:"sell",reason:"风险"}},true,true,holding).status,"sell")
  const old=[{code:"1",price:10,simple:row.simple}]
  assert.equal(mergeSignals(old,[])[0].simple,undefined)
})

const sample=(code,odds,extra={})=>({code,name:code,odds,price:10,target:11,downside:8,cost:.002,stop:8,...extra})

test("值博率含边界，低吸取消下限时包含缺值，排序不改变原始记录",()=>{
  const rows=[sample("03",1.5),sample("04",null),sample("02",1.5),sample("01",1.499999)]
  assert.deepEqual(priceSelection(rows,1.5).matches.map(r=>r.code),["02","03"])
  assert.equal(priceSelection(rows,0).matches.length,3)
  assert.deepEqual(priceSelection(rows,0,true).matches.map(r=>r.code),["02","03","01","04"])
  assert.deepEqual(orderRows(rows,"odds",false,120).map(r=>r.code),["01","02","03","04"])
  assert.equal(rows[0].code,"03")
})

test("排除风险标识只影响买方，卖点与风险仍然保留",()=>{
  const rows=[sample("01",1,{name:"*ST 测试",sell:{level:"风险"}}),
    sample("02",2,{name:"退市",sell:{level:"S+"}}),
    sample("03",2,{buy:{level:"B+",state:"日线通过"}})]
  const pool=buildPool(rows,true)
  assert.equal(pool.valid,1)
  assert.deepEqual(pool.matches.buy,[rows[2]])
  assert.deepEqual(pool.matches.strong,[rows[2]])
  assert.deepEqual(pool.matches.sell,[rows[1]])
  assert.deepEqual(pool.matches.risk,[rows[0]])
})

test("五只待到价股票与全排序相同，同差距顺序稳定，排除卖出和跌破止损的记录",()=>{
  const rows=Array.from({length:500},(_,i)=>sample(String(i),.3,{target:10.2+i%9*.18,stop:i%5===3?9.99:8,sell:i%7===0?{level:"S"}:undefined}))
  const expected=rows.flatMap(r=>{
    const cap=limit(r,1.5)
    return !r.sell && cap && cap<r.price?[{r,cap,gap:1-cap/r.price}]:[]
  }).sort((a,b)=>a.gap-b.gap).slice(0,5)
  assert.deepEqual(priceSelection(rows,1.5).waiting,expected)
})

test("同一批收盘价重新核验时保留未变化的引用，撤回旧信号并更新新信号",()=>{
  const rows=[sample("01",2,{buy:{level:"B"}}),sample("02",1),sample("03",3)]
  assert.equal(mergeSignals(rows,[structuredClone(rows[0])]),rows)
  const next=mergeSignals(rows,[sample("02",1,{sell:{level:"风险"}})])
  assert.equal(next[0].buy,undefined)
  assert.equal(next[1].sell.level,"风险")
  assert.equal(next[2],rows[2])
  assert.equal(rows[0].buy.level,"B")
})

test("六个周期合并筛选与逐步计算一致，切换快照不会沿用旧名单",()=>{
  const rows=Array.from({length:900},(_,i)=>sample(String(i),i%8===0?null:(i%100)/50,
    Object.fromEntries([3,5,10,30,120,250].map(n=>["d"+n,i%17===0?null:(i*n%67)/100]))))
  const pool=buildPool(rows,false)
  for(const n of [3,5,10,30,120,250])for(const drop of [0,3,30,30.00000001,100])for(const min of [0,.9,1.45]){
    const expected=priceSelection(rows.filter(r=>r["d"+n]!=null && r["d"+n]*100+1e-9>=drop),min,true)
    assert.deepEqual(pool.dip(min,n,drop),expected)
  }
  const old=pool.odds(1.9)
  assert.equal(pool.odds(1.9),old)
  assert.equal(buildPool([],false).odds(1.9).matches.length,0)
  assert.ok(old.matches.length)
  assert.equal(pool.signal("risk"),pool.signal("risk"))
})

test("形态与正式评级分开，撤回技术候选后不残留核价",()=>{
  const rows=["超跌低吸","二买","突破回踩"].map((kind,i)=>sample(String(i),2,{
    technical:true,target:15,buy:{kind,state:"回放未通过",level:"观察",stop:9,ceiling:10.3}
  }))
  const {matches}=buildPool(rows,true)
  const cross=sample("04",2,{buy:{kind:"均线收复",state:"观察"}})
  assert.deepEqual(buildPool([cross],true).matches.recovery,[cross])
  assert.equal(setupName(cross.buy.kind),"B2 均线收复")
  assert.deepEqual(matches.technical,rows)
  assert.equal(matches.buy.length,0)
  assert.equal(reviewSummary(rows),"3 只同类回放未通过")
  assert.deepEqual([matches.dipBuy,matches.recovery,matches.breakout],rows.map(row=>[row]))
  assert.deepEqual(rows.map(r=>setupName(r.buy.kind)),["B1 超跌低吸","B2 企稳回升","B3 突破回踩"])
  assert.equal(priceStatus(rows[0],1.5),"价格达标")
  assert.equal(priceStatus(rows[0],3),"等到 9.73 元再核对")
  assert.equal(priceStatus(rows[0],8),"到价前会先失效")
  assert.equal(priceStatus({...rows[0],stop:10},1.5),"已触及失效价")
  const changed=mergeSignals(rows,[{...rows[0],technical:false}])
  assert.equal(priceStatus(changed[0],1.5),"")
  assert.equal(buildPool(changed,true).matches.technical.length,0)
})

test("合并K线的结构、技术达标和正式评级独立计数，卖出冲突优先",()=>{
  const kinds=["回踩抬高","底部背驰","中枢回踩","回踩突破","二买","均线收复","超跌低吸"]
  const rows=kinds.map((kind,i)=>sample(String(i),7-i,{technical:i>=3,
    buy:{kind,level:i===4?"B":"观察",state:i===4?"日线通过":"观察",screening:{priority:i===5}},
    sell:i===6?{level:"S"}:undefined}))
  const pool=buildPool(rows,true)
  assert.deepEqual(pool.matches.pattern,rows.slice(0,6))
  assert.deepEqual(pool.matches.technical,rows.slice(3,6))
  assert.deepEqual(pool.matches.buy,[rows[4]])
  assert.deepEqual(pool.matches.dipBuy,[rows[1]])
  assert.deepEqual(pool.matches.breakout,[rows[2]])
  assert.deepEqual(pool.matches.recovery,[rows[0],rows[3],rows[4],rows[5]])
  assert.deepEqual(pool.matches.sell,[rows[6]])
  assert.deepEqual(pool.signal("pattern").map(r=>r.code),["4","5","3","0","1","2"])
})

test("盈利验证逐项展示失败原因，按笔、按日和费用不混用",()=>{
  const row={technical:true,buy:{state:"回放未通过",reason:"前段不足 60 笔",
    statistics:{mean:-.011},outOfSampleMean:.003,screening:{shares:200,patientBid:9.81,
      review:{group:"科创板 · 二买",split:"2026-08-21",training:44,holdout:20,days:32,
        trainDayMean:-.02,testDayMean:-.01,trainGross:-.003,testGross:.008}}}}
  assert.equal(reviewSummary([row]),"1 只前段不足 60 笔")
  const lines=reviewLines(row.buy)
  assert.match(lines[0],/科创板.*44 笔.*20 笔.*32 个信号日/)
  assert.match(lines[1],/-0.30%.*-1.10%.*-2.00%/)
  assert.match(lines[2],/0.80%.*0.30%.*-1.00%/)
  assert.match(lines[3],/200 股.*0.50 个百分点/)
  assert.match(lines[4],/9.81 元/)
  assert.deepEqual(reviewLines({}),[])
})

test("空结果按板块和形态归因，不把卖出、结构观察或已通过信号计入",()=>{
  const one={technical:true,buy:{state:"回放未通过",screening:{review:{group:"主板 · 二买"}}}}
  const two={technical:true,buy:{state:"回放未通过",screening:{review:{group:"科创板 · 二买"}}}}
  const items=failedGroups([two,one,{...one,technical:false},{...one,sell:{}},{...one,buy:{...one.buy,state:"日线通过"}},one])
  assert.deepEqual(items.map(r=>[r.name,r.count]),[["主板 · 二买",2],["科创板 · 二买",1]])
})
