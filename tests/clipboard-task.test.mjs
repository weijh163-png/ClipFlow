import test from "node:test"
import assert from "node:assert/strict"
import { suggestClipboardTask, clipboardTaskKey } from "../src/lib/clipboard-task.ts"

const copiedAt = new Date("2026-10-12T09:00:00+08:00").getTime()
const source = (content, type = "text") => ({ id: crypto.randomUUID(), content, type, timestamp: copiedAt })

test("only a keyword, shared document and actionable deadline produce a suggestion", () => {
  assert.equal(suggestClipboardTask(source("9月收入数据已更新")).suggested, false)
  assert.equal(suggestClipboardTask(source("请于10月15日前核对收入")).suggested, false)
  assert.equal(suggestClipboardTask(source("请核对收入 https://docs.qq.com/sheet/abc")).suggested, false)
  assert.equal(suggestClipboardTask(source("请于10月15日前核对收入 https://docs.qq.com/sheet/abc")).suggested, true)
  assert.equal(suggestClipboardTask(source("请于10月15日前核对收入 https://example.com/news")).suggested, false)
  assert.equal(suggestClipboardTask(source("请于10月15日前核对收入 https://docs.qq.com/")).suggested, false)
  assert.equal(suggestClipboardTask(source("请于10月15日前核对收入 https://docs.qq.com/help/news")).suggested, false)
})

test("accounting periods and ambiguous or invalid dates are not deadlines", () => {
  for (const content of [
    "2026年9月收入明细 https://docs.qq.com/sheet/abc",
    "请于2月30日前核对收入 https://docs.qq.com/sheet/abc",
    "请于10月15日或10月16日前提交收入 https://docs.qq.com/sheet/abc",
    "本周收入数据请处理 https://docs.qq.com/sheet/abc",
  ]) assert.equal(suggestClipboardTask(source(content)).suggested, false, content)
})

test("copy-time is used for relative deadlines, with no time invented in display", () => {
  const result = suggestClipboardTask(source("请于本周五前提交收入 https://docs.qq.com/sheet/abc"))
  assert.equal(result.suggested, true)
  assert.equal(result.dateOnly, true)
  assert.equal(result.deadline?.getDate(), 16)
})

test("identical content and paths have stable keys across clipboard records", async () => {
  assert.equal(await clipboardTaskKey(source("核对收入")), await clipboardTaskKey(source("核对收入")))
  assert.equal(await clipboardTaskKey({ ...source("C:/a.xls", "file"), filePath: "C:/a.xls" }), await clipboardTaskKey({ ...source("C:/a.xls", "file"), filePath: "C:/a.xls" }))
  assert.notEqual(await clipboardTaskKey(source("核对收入")), await clipboardTaskKey(source("核对发票")))
})
