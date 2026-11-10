import assert from 'node:assert/strict'
import { test } from 'node:test'
import { loadQuickAccessItems, readDesktopSettings, ITEMS_KEY, SETTINGS_KEY } from '../src/lib/quick-access.ts'

test('existing shortcuts survive loading; broken records are ignored', () => {
  const oldStorage = globalThis.localStorage
  const entry = { id: 'saved-folder', kind: 'folder', path: 'E:\\资料', name: '资料', addedAt: 5, lastOpenedAt: 10 }
  globalThis.localStorage = { getItem: key => key === ITEMS_KEY ? JSON.stringify([entry, null, { id: 'bad' }]) : null }
  try { assert.deepEqual(loadQuickAccessItems(), [entry]) }
  finally { globalThis.localStorage = oldStorage }
})
test('desktop settings default off and constrain opacity without changing saved shortcuts', () => {
  const oldStorage = globalThis.localStorage
  let value = null
  globalThis.localStorage = { getItem: key => key === SETTINGS_KEY ? value : null }
  try {
    assert.deepEqual(readDesktopSettings(), { enabled: false, opacity: 65, autoHide: true })
    value = JSON.stringify({ enabled: true, opacity: -100, autoHide: false })
    assert.deepEqual(readDesktopSettings(), { enabled: true, opacity: 20, autoHide: false })
    value = '{broken'
    assert.equal(readDesktopSettings().enabled, false)
  } finally { globalThis.localStorage = oldStorage }
})
