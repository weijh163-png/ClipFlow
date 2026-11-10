import test from 'node:test'
import assert from 'node:assert/strict'
import { noteDisplayTitle, noteTextOnly, suggestNoteTitle } from '../src/lib/note-title.ts'

test('便签文字预览和 AI 输入不包含图片数据或内部任务标记', () => {
  assert.equal(noteTextOnly('核对流水\n![截图](data:image/png;base64,ABC123)\n- [ ] 跟进 <!--nk:1234abcd-->'), '核对流水\n\n- [ ] 跟进')
  assert.equal(noteTextOnly('![图](data:image/png;base64,ABC123)'), '')
  assert.equal(suggestNoteTitle('![图](data:image/png;base64,ABC123)\n核对流水'), '核对流水')
})

test('unnamed notes use a short meaningful sentence from the body', () => {
  assert.equal(suggestNoteTitle('2026-10-23\n- 下周完成收入对账。附件待收'), '下周完成收入对账')
  assert.equal(suggestNoteTitle('- [ ] 买鸡蛋\n- [x] 买西瓜'), '买鸡蛋')
  assert.equal(suggestNoteTitle('☑ 交水费'), '交水费')
  assert.equal(suggestNoteTitle('  \n'), '便签')
  assert.equal(suggestNoteTitle('核对'.repeat(20)), `${'核对'.repeat(12)}…`)
})

test('manual titles remain intact and an old placeholder becomes automatic', () => {
  assert.equal(noteDisplayTitle({ title: '发票清单', content: '其他正文' }), '发票清单')
  assert.equal(noteDisplayTitle({ title: '未命名便签', content: '本月申报资料已齐。' }), '本月申报资料已齐')
})
