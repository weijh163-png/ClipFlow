import test from "node:test"
import assert from "node:assert/strict"
import {
  blockTitle, combineDateTime, continuationOf, defaultReminderTime, formatReminderLabel,
  itemKeysIn, newItemKey, parseInline, parseNote, serializeNote,
} from "../src/lib/note-markdown.ts"

const roundTrip = (content) => serializeNote(parseNote(content))

test("已有便签的正文原样写回，不做 Markdown 改写", () => {
  const plain = "提取里面位逸辰的借书证，格式和大小不变，排版成a4打印的，能排多少个排多少个，成一页PDF文档"
  assert.equal(roundTrip(plain), plain)
  assert.equal(roundTrip(""), "")
  assert.equal(roundTrip("第一行\n第二行\n\n第四行"), "第一行\n第二行\n\n第四行")
})

test("清单、编号、标题和图片混合时保持结构与顺序", () => {
  const content = [
    "# 采购清单",
    "",
    "- [ ] 买胡萝卜",
    "- [x] 买西瓜",
    "",
    "1. 准备材料",
    "2) 出门",
    "",
    "普通文字与 **重点** 混排",
    "![小票](data:image/png;base64,AAAA)",
    "- [ ] 买鸡蛋",
  ].join("\n")
  assert.equal(roundTrip(content), content)
})

test("容易被误判成列表的普通文字仍是段落", () => {
  assert.equal(roundTrip("1.5 万元已到账"), "1.5 万元已到账")
  assert.equal(roundTrip("-5 度"), "-5 度")
  assert.equal(roundTrip("#标签不是标题"), "#标签不是标题")
  const blocks = parseNote("1.5 万元已到账\n-5 度")
  assert.deepEqual(blocks.map(block => block.kind), ["paragraph", "paragraph"])
})

test("勾选状态写回标准任务列表语法", () => {
  const blocks = parseNote("- [ ] 买鸡蛋\n- [x] 买西瓜")
  assert.equal(blocks[0].kind, "task")
  assert.equal(blocks[0].checked, false)
  assert.equal(blocks[1].checked, true)
  blocks[0].checked = true
  assert.equal(serializeNote(blocks), "- [x] 买鸡蛋\n- [x] 买西瓜")
})

test("旧的方框符号迁移为标准 Markdown 任务列表", () => {
  const blocks = parseNote("☐ 交房租\n☑ 交水费\n✅ 交电费")
  assert.deepEqual(blocks.map(block => block.kind), ["task", "task", "task"])
  assert.deepEqual(blocks.map(block => block.checked), [false, true, true])
  assert.equal(serializeNote(blocks), "- [ ] 交房租\n- [x] 交水费\n- [x] 交电费")
})

test("来源关联标识随行移动，排序后不会串到别的项目", () => {
  const content = "- [ ] 买鸡蛋 <!--nk:aaaaaaaa-->\n- [ ] 买西瓜 <!--nk:bbbbbbbb-->"
  const blocks = parseNote(content)
  assert.deepEqual(blocks.map(block => block.marker), ["aaaaaaaa", "bbbbbbbb"])
  assert.deepEqual(blocks.map(blockTitle), ["买鸡蛋", "买西瓜"])
  assert.equal(serializeNote([blocks[1], blocks[0]]),
    "- [ ] 买西瓜 <!--nk:bbbbbbbb-->\n- [ ] 买鸡蛋 <!--nk:aaaaaaaa-->")
  assert.equal(itemKeysIn(content).size, 2)
  assert.equal(itemKeysIn("- [ ] 没有关联").size, 0)
})

test("修改清单项文字后关联标识仍跟着同一行", () => {
  const blocks = parseNote("- [ ] 买鸡蛋 <!--nk:aaaaaaaa-->")
  blocks[0].text = "买两斤鸡蛋"
  assert.equal(serializeNote(blocks), "- [ ] 买两斤鸡蛋 <!--nk:aaaaaaaa-->")
})

test("回车续行沿用清单类型，编号顺延且不继承勾选状态", () => {
  const [task] = parseNote("- [x] 买鸡蛋")
  const nextTask = continuationOf(task)
  assert.equal(nextTask.kind, "task")
  assert.equal(nextTask.checked, false)
  assert.equal(serializeNote([nextTask]), "- [ ] ")
  const [ordered] = parseNote("3. 第三步")
  const nextOrdered = continuationOf(ordered)
  assert.equal(nextOrdered.kind, "ordered")
  assert.equal(nextOrdered.number, 4)
})

test("默认提醒时间随本机时刻切换当天或次日 17:15", () => {
  const morning = defaultReminderTime(new Date(2026, 9, 24, 10, 25, 0))
  assert.equal(morning.getDate(), 24)
  assert.equal(morning.getHours(), 17)
  assert.equal(morning.getMinutes(), 15)
  const exact = defaultReminderTime(new Date(2026, 9, 24, 17, 15, 0))
  assert.equal(exact.getDate(), 25)
  const evening = defaultReminderTime(new Date(2026, 9, 24, 17, 16, 0))
  assert.equal(evening.getDate(), 25)
  assert.equal(evening.getHours(), 17)
})

test("提醒时间提示明确显示今天、明天或具体日期", () => {
  const now = new Date(2026, 9, 24, 10, 0, 0)
  assert.equal(formatReminderLabel(new Date(2026, 9, 24, 17, 15), now), "今天 17:15")
  assert.equal(formatReminderLabel(new Date(2026, 9, 25, 9, 5), now), "明天 09:05")
  assert.equal(formatReminderLabel(new Date(2026, 9, 27, 8, 0), now), "2026-10-27 08:00")
})

test("日期与时间输入合成本地时间并拒绝非法值", () => {
  const value = combineDateTime("2026-10-24", "17:15")
  assert.equal(value.getFullYear(), 2026)
  assert.equal(value.getMonth(), 9)
  assert.equal(value.getDate(), 24)
  assert.equal(value.getHours(), 17)
  assert.equal(combineDateTime("2026-02-30", "09:00"), null)
  assert.equal(combineDateTime("2026-10-24", "24:00"), null)
  assert.equal(combineDateTime("2026-10-24", "17:15:00").getMinutes(), 15)
  assert.equal(combineDateTime("", ""), null)
})

test("行内 Markdown 只影响展示，不改动正文", () => {
  assert.deepEqual(parseInline("**加粗**与*斜体*"), [
    { kind: "bold", text: "加粗" },
    { kind: "text", text: "与" },
    { kind: "italic", text: "斜体" },
  ])
  assert.deepEqual(parseInline("`金额` 见 [明细](https://example.com)"), [
    { kind: "code", text: "金额" },
    { kind: "text", text: " 见 " },
    { kind: "link", text: "明细", href: "https://example.com" },
  ])
  assert.deepEqual(parseInline("普通文字"), [{ kind: "text", text: "普通文字" }])
})

test("关联标识是 8 位小写十六进制，便于写进正文且不冲突", () => {
  for (let index = 0; index < 20; index += 1) {
    assert.match(newItemKey(), /^[0-9a-f]{8}$/)
  }
})
