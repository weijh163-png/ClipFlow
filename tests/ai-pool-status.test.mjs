import assert from 'node:assert/strict'
import { test } from 'node:test'
import { normalizePoolStatus, poolScoreLabel } from '../src/lib/ai-pool-status.ts'

test('reproduces both old white-screen exceptions and safely reads the refresh result', () => {
  const refresh = { entries: [{ model_id: 'sample:free', state: 'QUALIFIED', precision: '1.000', recall: '0.950' }], required: ['primary:free'], qualified: ['sample:free'], auto_follow: true }
  assert.throws(() => refresh.fallback_pool.length, TypeError)
  assert.throws(() => refresh.entries[0].precision.toFixed(2), TypeError)
  const pool = normalizePoolStatus(refresh)
  assert.equal(pool.fallback_pool.length, 0)
  assert.equal(pool.required.join(' → '), 'primary:free')
  assert.equal(poolScoreLabel(pool.entries[0].precision), '1.00')
  assert.equal(poolScoreLabel(pool.entries[0].recall), '0.95')
})
test('uncompleted scores stay unknown and zero scores remain visible', () => {
  for (const value of ['n/a', '', ' ', null, undefined, NaN, Infinity, {}, true, -1, 2]) assert.equal(poolScoreLabel(value), '未完成')
  assert.equal(poolScoreLabel('0.000'), '0.00')
  assert.equal(poolScoreLabel(0), '0.00')
  assert.equal(poolScoreLabel(0.958), '0.96')
})
test('missing and malformed collection fields cannot crash list rendering', () => {
  for (const value of [null, undefined, {}, [], { entries: [null, false, {}, { model_id: 'partial:free', precision: 'n/a' }], required: null, fallback_pool: {}, qualified: 'wrong' }]) {
    const pool = normalizePoolStatus(value)
    assert.doesNotThrow(() => [pool.required.join(' → '), pool.fallback_pool.length, ...pool.entries.map(entry => `${entry.model_id}:${poolScoreLabel(entry.precision)}/${poolScoreLabel(entry.recall)}`)])
  }
})
test('completed response retains actual runtime fallbacks and switches', () => {
  const pool = normalizePoolStatus({ fallback_pool: ['usable:free', null], entries: [], auto_follow: true, auto_discover: false, min_precision: '0.95', min_recall: '0.90' })
  assert.deepEqual(pool.fallback_pool, ['usable:free'])
  assert.equal(pool.auto_follow, true)
  assert.equal(pool.auto_discover, false)
  assert.equal(pool.min_precision, 0.95)
  assert.equal(pool.min_recall, 0.9)
})
