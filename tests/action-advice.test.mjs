import test from "node:test"
import assert from "node:assert/strict"
import { normalizeActionAdvice } from "../src/lib/action-advice.ts"

test("缺少优先行动时不展示空白建议", () => {
  assert.equal(normalizeActionAdvice(null), null)
  assert.equal(normalizeActionAdvice({ now: "  " }), null)
})

test("有效建议保留重点，最多显示三条后续行动", () => {
  const result = normalizeActionAdvice({ now: "  核对流水  ", next: ["核对台账", null, "联系客户", "反馈领导", "多余步骤"], risk: "尚未核实" })
  assert.equal(result.now, "核对流水")
  assert.deepEqual(result.next, ["核对台账", "联系客户", "反馈领导"])
  assert.equal(result.risk, "尚未核实")
  assert.equal(result.todo, "")
})
