import test from "node:test"
import assert from "node:assert/strict"
import {
  buildNoteMenu, clampNoteMenu, dynamicMenuSlot, menuStateFor, rangeTaskIds, selectedTaskBlocks, NOTE_MENU_TEXT,
} from "../src/lib/note-menu.ts"
import { parseNote } from "../src/lib/note-markdown.ts"

const blocks = parseNote([
  "普通开头",
  "- [ ] 买胡萝卜",
  "- [ ] 买西瓜",
  "中间一段文字",
  "- [x] 买鸡蛋",
  "![图](data:image/png;base64,AA)",
  "- [ ] 准备材料",
].join("\n"))

const tasks = blocks.filter(block => block.kind === "task")
const taskIds = tasks.map(block => block.id)
const items = (entries) => entries.filter(entry => entry.kind === "item")

test("菜单靠近窗口右下角时保持在可视区域，过高时贴顶", () => {
  assert.deepEqual(clampNoteMenu(365, 620, 186, 300, 380, 650), { x: 190, y: 346 })
  assert.deepEqual(clampNoteMenu(10, 620, 186, 900, 380, 650), { x: 10, y: 4 })
  assert.deepEqual(clampNoteMenu(-30, -20, 186, 200, 380, 650), { x: 4, y: 4 })
})

test("原版「格式」9 项与「文本」3 项完整保留且顺序不变", () => {
  const menu = buildNoteMenu({ selectedTaskCount: 0, contextInSelection: false })
  const labels = items(menu).map(entry => entry.label)
  assert.deepEqual(labels.slice(0, 9), [
    NOTE_MENU_TEXT.bold, NOTE_MENU_TEXT.italic, NOTE_MENU_TEXT.strike, NOTE_MENU_TEXT.heading,
    NOTE_MENU_TEXT.quote, NOTE_MENU_TEXT.list, NOTE_MENU_TEXT.code, NOTE_MENU_TEXT.link, NOTE_MENU_TEXT.image,
  ])
  assert.deepEqual(labels.slice(-3), [NOTE_MENU_TEXT.copy, NOTE_MENU_TEXT.paste, NOTE_MENU_TEXT.selectAll])
  assert.deepEqual(menu.filter(entry => entry.kind === "header").map(entry => entry.label),
    [NOTE_MENU_TEXT.format, NOTE_MENU_TEXT.text])
  assert.equal(menu.filter(entry => entry.kind === "separator").length, 1)
  assert.equal(items(menu).length, 13)
})

test("未选中完整任务时，动态槽位显示“插入待办任务”", () => {
  const slot = dynamicMenuSlot({ selectedTaskCount: 0, contextInSelection: false })
  assert.equal(slot.action, "insertTask")
  assert.equal(slot.label, NOTE_MENU_TEXT.insertTask)
})

test("选中 1 项或多项完整任务时，同一位置变成“加入小秘书待办提醒”", () => {
  for (const count of [1, 2, 5]) {
    const slot = dynamicMenuSlot({ selectedTaskCount: count, contextInSelection: true })
    assert.equal(slot.action, "addTodo")
    assert.equal(slot.label, NOTE_MENU_TEXT.addTodo)
  }
})

test("任何状态下都只有一个动态槽位，不会同时出现两项", () => {
  const states = [
    { selectedTaskCount: 0, contextInSelection: false },
    { selectedTaskCount: 0, contextInSelection: true },
    { selectedTaskCount: 1, contextInSelection: true },
    { selectedTaskCount: 3, contextInSelection: false },
  ]
  for (const state of states) {
    const menu = buildNoteMenu(state)
    const dynamic = items(menu).filter(entry => entry.dynamic)
    assert.equal(dynamic.length, 1)
    const labels = items(menu).map(entry => entry.label)
    assert.equal(labels.includes(NOTE_MENU_TEXT.insertTask) && labels.includes(NOTE_MENU_TEXT.addTodo), false)
  }
})

test("右键落在选中集合之外时按“未选中”处理，且不改动选择", () => {
  const selected = new Set([taskIds[0], taskIds[1]])
  const before = [...selected]
  const outside = menuStateFor(blocks, selected, taskIds[2])
  assert.equal(outside.contextInSelection, false)
  assert.equal(dynamicMenuSlot(outside).action, "insertTask")
  // 选择集合本身不受右键影响
  assert.deepEqual([...selected], before)
  assert.equal(selectedTaskBlocks(blocks, selected).length, 2)
})

test("右键落在选中的某个任务上时，沿用整组选中做批量", () => {
  const selected = new Set([taskIds[0], taskIds[2]])
  const state = menuStateFor(blocks, selected, taskIds[2])
  assert.equal(state.contextInSelection, true)
  assert.equal(state.selectedTaskCount, 2)
  assert.equal(dynamicMenuSlot(state).action, "addTodo")
})

test("普通文字、图片、空白都不会被算成任务项", () => {
  const nonTaskIds = blocks.filter(block => block.kind !== "task").map(block => block.id)
  const selected = new Set(nonTaskIds)
  assert.equal(selectedTaskBlocks(blocks, selected).length, 0)
  const state = menuStateFor(blocks, selected, nonTaskIds[0])
  assert.equal(state.contextInSelection, false)
  assert.equal(dynamicMenuSlot(state).action, "insertTask")
})

test("Shift 连选只收集区间内的完整任务，跳过中间普通段落", () => {
  const ids = rangeTaskIds(blocks, taskIds[0], taskIds[2])
  assert.deepEqual(ids, [taskIds[0], taskIds[1], taskIds[2]])
  const backwards = rangeTaskIds(blocks, taskIds[2], taskIds[0])
  assert.deepEqual(backwards, ids)
})

test("只选中部分文字（无任务行）时仍是“插入待办任务”", () => {
  const state = menuStateFor(blocks, new Set(), null)
  assert.deepEqual(state, { selectedTaskCount: 0, contextInSelection: false })
  assert.equal(dynamicMenuSlot(state).action, "insertTask")
})
