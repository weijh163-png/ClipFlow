import assert from 'node:assert/strict'
import test from 'node:test'
import { bankBalanceSummary } from '../src/bank-balance-summary.ts'

test('removes bank channel metadata while preserving real payment notes', () => {
  assert.equal(bankBalanceSummary('某大学', 'BEPS102301000165 2026113086093740 | 20261117_01_18066_4830报加班餐费 | beps.121.001.01 A100 某银行支行', true),
    '某大学 · 报加班餐费')
  assert.equal(bankBalanceSummary('某工程服务部', 'OBSS004988165497GIRO000000000000 | 7月水电费 | 7月水电费 | ibps.101 C20002001S', true),
    '某工程服务部 · 7月水电费')
  assert.equal(bankBalanceSummary('某商户', '冲正115636004235/OBSS004957797197GIRO000000000000 | 转账 | 转账115636004', true),
    '某商户 · 冲正')
})

test('keeps meaningful dates, amounts and names from ledger notes', () => {
  assert.equal(bankBalanceSummary('甲公司', '甲公司-开票所属期2026-11', false),
    '甲公司 · 开票所属期2026-11')
  assert.equal(bankBalanceSummary('', '能源费（合同号KQCY2023-FHT206/2026年7月水电费，预提34448.7元）', false),
    '能源费（2026年7月水电费，预提34448.7元）')
})
