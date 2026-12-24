import test from "node:test"
import assert from "node:assert/strict"
import { parseNote, pasteNoteText, serializeNote, splitNoteImage } from "../src/lib/note-markdown.ts"

test("多行粘贴替换选区，保留前后文字和最后一行的光标", () => {
  const [row] = parseNote("甲中间乙")
  const { rows, focus } = pasteNoteText(row, 1, 3, "123\r\n456")
  assert.equal(serializeNote(rows), "甲123\n456乙")
  assert.equal(rows[0].id, row.id)
  assert.deepEqual(focus, { id: rows[1].id, caret: 3 })
  assert.equal(serializeNote(pasteNoteText(row, 1, 3, "一\n").rows), "甲一\n乙")
  assert.equal(serializeNote(pasteNoteText(row, 1, 3, "").rows), "甲乙")
})

test("空白行可粘贴清单，已有任务不会丢失链接", () => {
  const [blank] = parseNote("")
  const { rows } = pasteNoteText(blank, 0, 0, "- [ ] 项目一\n- [x] 项目二")
  assert.deepEqual(rows.map(r => r.kind), ["task", "task"])
  assert.equal(rows[1].checked, true)
  const [task] = parseNote("- [x] ABC <!--nk:0123abcd-->")
  assert.equal(serializeNote(pasteNoteText(task, 1, 2, "D\nEF").rows), "- [x] AD <!--nk:0123abcd-->\nEFC")
})

test("按光标插图保留后半句，文件名含方括号也能再读回", () => {
  const url = "data:image/png;base64,AA"
  const { rows, focus } = splitNoteImage(parseNote("前后")[0], 1, 1, url, "图[1].png")
  assert.equal(parseNote(serializeNote(rows))[1].src, url)
  assert.equal(rows[0].text, "前")
  assert.equal(rows[2].text, "后")
  assert.deepEqual(focus, { id: rows[2].id, caret: 0 })
  assert.equal(splitNoteImage(parseNote("")[0], 0, 0, url, "原图").rows.length, 2)
})
