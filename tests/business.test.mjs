import test from 'node:test'
import assert from 'node:assert/strict'
import { scoped, queryLinks, matcher, projectList, keyword, month, checkFiles, ordered, movePaths, conflicts } from '../src/lib/business.ts'

const a='安徽工业大学',b='合肥工业大学',c='安徽建筑大学',corp='某某教育发展有限公司'
const rel=(kind,name,other,scope='本机项目库',confirmed=true)=>({kind,name,other,scope,confirmed})
const links=[rel('项目简称',a,'安工大'),rel('项目简称',b,'合工大'),rel('付款单位',a,corp),rel('客商简称',corp,'某某教育')]
const list=[a,b,c]
test('跨账套查询时不会把甲公司的简称扩展到乙公司的同名项目',()=>{
 const rows=[rel('项目简称',a,'安工大','甲'),rel('付款单位',a+'项目',corp,'甲'),rel('付款单位',a,'其他单位','乙')]
 assert.deepEqual(queryLinks(rows,'安工大'),rows.slice(0,2))
})
test('粘贴 Excel 项目列与带序号多行文本，保持顺序',()=>{
 assert.deepEqual(projectList('序号\t项目名称\r\n1\t安徽工业大学\t3\r\n2. 合肥工业大学\n3、安徽建筑大学\n安徽工业大学'),list)
})
test('无历史数据也能识别安工大，推断须提示',()=>{
 const file='2026年9月安工大项目报表.xlsx'
 assert.equal(keyword(file),'安工大')
 assert.equal(matcher(list,[])(file).project,a)
 assert.match(matcher(list,[])(file).reason,/推测/)
 assert.match(matcher(list,links)(file).reason,/确认/)
 assert.equal(matcher([a,'安阳工学院大学'],[])(file).project,'')
})
test('用已确认项目简称、客商关系、客商简称匹配',()=>{
 const match=matcher(list,links)
 assert.equal(match(corp+'9月份结算单.pdf').project,a)
 assert.equal(match('某某教育发票.jpg').project,a)
 assert.equal(match('其他报表.pdf').project,'')
 assert.equal(matcher(['安工大项目'],links)(a+'发票.pdf').project,'安工大项目')
 assert.equal(matcher(list,[rel('供应商',a,corp,'本机项目库',false)])(corp+'.pdf').project,'')
})
test('多项目客商与冲突简称不自动分配，即使本次清单只列出一个项目',()=>{
 const rows=[...links,rel('供应商',b,corp),rel('项目简称',b,'安工大')]
 assert.ok(conflicts(rows)(links[2]))
 assert.equal(matcher([a],rows)(corp+'.pdf').project,'')
 assert.equal(matcher(list,rows)('安工大.pdf').project,'')
 assert.equal(matcher(list,rows)('某某教育.pdf').project,'')
})
test('账套分隔、共享与双向查询',()=>{
 const data=scoped([...links,rel('付款单位',c,corp,'乙公司'),rel('供应商',c,'共用单位','全局共享')],'本机项目库')
 assert.equal(data.length,5)
 assert.ok(queryLinks(data,'某某教育').some(l=>l.name===a))
 assert.ok(queryLinks(data,'安工大').some(l=>l.other===corp))
 assert.ok(queryLinks(data,a).some(l=>l.other===corp))
})
const files=['其他.docx','合工大回单.jpg','安工大结算单.xlsx','合工大发票.pdf','未识别.png'].map((name,i)=>({name,path:String(i),copies:i+1}))
test('跨格式稳定排序、按项目归组、手动多选移动保留份数',()=>{
 const match=matcher(list,links)
 const sorted=ordered(files,list,Object.fromEntries(files.map(f=>[f.path,match(f.name)])),['发票','回单'])
 assert.deepEqual(sorted.map(f=>f.copies),[3,4,2,1,5])
 assert.deepEqual(movePaths(sorted,new Set(['1','3']),'2',false).map(f=>f.copies),[4,2,3,1,5])
})
test('异常月份、完全重复、文件多版分别处理',()=>{
 const rows=['2026年9月安工大报表.xlsx','2026年9月安工大报表最终版2.xlsx','202608合工大.xlsx','2026-09其他.pdf'].map((name,i)=>({name,path:String(i)}))
 const {alerts,target}=checkFiles(rows,rows.map((f,i)=>({...f,modified:i,digest:i>1?'same':null})),'')
 assert.equal(month('2026年10月.xlsx'),'2026-10')
 assert.equal(target,'2026-09')
 assert.match(alerts.get('1').join(''),/最近修改/)
 assert.match(alerts.get('2').join(''),/内容相同/)
 assert.match(alerts.get('2').join(''),/月份/)
})
test('只有月没有年份时仅核对月份，不猜年份',()=>{
 const data=['8月安工大报表.xlsx','09月份合工大.xlsx','未标日期.pdf'].map((name,i)=>({name,path:String(i)}))
 assert.deepEqual([...checkFiles(data,[],'2026-09').alerts.keys()],['0'])
})

test('不预存简称也能从复杂文件名中提取项目并按清单归组',()=>{
 const order=[a,b,'中国科学技术大学','安徽建工集团股份有限公司']
 const names=['合工大2026年9月份工资表.xlsx','01-安工大物业服务费（盖章版）.pdf','安徽建工付款单.pdf','中科大项目收款明细表.pdf','未知单位.pdf']
 const items=names.map((name,i)=>({name,path:String(i)}))
 const find=matcher(order,[])
 const matches=Object.fromEntries(items.map(f=>[f.path,find(f.name)]))
 assert.deepEqual(Object.values(matches).map(m=>m.project),[b,a,order[3],order[2],''])
 assert.deepEqual(ordered(items,order,matches,[]).map(f=>f.path),['1','0','3','2','4'])
 assert.equal(matches['1'].clue,'安工大')
 assert.match(matches['1'].reason,/推测.*安工大 → 安徽工业大学/)
})
test('手工确认的简称优先于推测，关闭推测仍使用已确认关系',()=>{
 const other='安徽工程大学',items=[other,a]
 const file='安工大考勤表.xlsx'
 const known=[rel('项目简称',a,'安工大')]
 assert.equal(matcher(items,known)(file).project,a)
 assert.equal(matcher([other],known)(file).project,'')
 assert.equal(matcher(items,known,false)(file).project,a)
 assert.equal(matcher([a],[],false)(file).project,'')
 assert.equal(matcher([a],[],false)(a+'合同.xlsx').project,a)
})
test('不同学校、同校多项目和混合文件名存在歧义时列出候选',()=>{
 for(const projects of [[a,'安徽工程大学'],[a+'东校区',a+'西校区']]){
   const result=matcher(projects,[])('安工大月报.pdf')
   assert.equal(result.project,'')
   assert.deepEqual(result.candidates,projects)
 }
 for(const file of ['安工大、合工大汇总表.xlsx','安工大与合肥工业大学汇总表.xlsx']){
   const result=matcher(list,[])(file)
   assert.equal(result.project,'')
   assert.deepEqual(new Set(result.candidates),new Set([a,b]))
 }
})
test('清单里用简称、文件用全称时，保留记忆库的全称和简称方向',()=>{
 const result=matcher(['安工大','合工大'],[])('安徽工业大学项目报表.xlsx')
 assert.equal(result.project,'安工大')
 assert.equal(result.clue,'安工大')
 assert.equal(result.full,a)
})
test('不将过短、错序或其他学校的名字强行配给唯一项目',()=>{
 const find=matcher([a],[])
 for(const file of ['工大.xlsx','工安大.pdf','西安工大回单.jpg','安徽工程大学审批表.xlsx','安工大厦费用.docx','安工大附属医院结算单.xlsx'])assert.equal(find(file).project,'',file)
})

test('可识别空格分隔的简称和明确校区，不把大厦误判为大学',()=>{
 assert.equal(matcher(list,[])('附件 5 - 安 工 大 9月报表.xlsx').project,a)
 assert.equal(matcher([a+'西校区',a+'东校区'],[])('安工大东校区报表.xlsx').project,a+'东校区')
 assert.equal(matcher([a+'西校区'],[])('安工大东校区报表.xlsx').project,'')
 assert.equal(matcher(list,links)('安工大厦费用.xlsx').project,'')
})
