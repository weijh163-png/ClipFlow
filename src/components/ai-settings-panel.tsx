import { useState, useEffect } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { Save, TestTube, CheckCircle, XCircle, Loader2, Settings } from 'lucide-react'

interface AIConfig {
  provider: string
  api_key: string
  base_url: string
  model: string
}

interface TestResult {
  success: boolean
  model?: string
  latency_ms?: number
  error?: string
}

interface AISettingsPanelProps {
  open: boolean
  onClose: () => void
}

export function AISettingsPanel({ open, onClose }: AISettingsPanelProps) {
  const [config, setConfig] = useState<AIConfig>({ provider: 'deepseek', api_key: '', base_url: 'https://api.deepseek.com', model: 'deepseek-chat' })
  const [saving, setSaving] = useState(false)
  const [testing, setTesting] = useState(false)
  const [testResult, setTestResult] = useState<TestResult | null>(null)
  const [saved, setSaved] = useState(false)

  useEffect(() => {
    if (open) {
      invoke<AIConfig>('ai_load_config').then(c => setConfig(c)).catch(() => {})
      setTestResult(null)
      setSaved(false)
    }
  }, [open])

  const handleSave = async () => {
    setSaving(true); setSaved(false)
    try {
      await invoke('ai_save_config', { config })
      await invoke('ai_write_log', { level: 'INFO', module: 'settings', message: 'AI配置已保存' })
      setSaved(true)
      setTimeout(() => setSaved(false), 2000)
    } catch (e) { console.error('[AI设置] 保存失败:', e) }
    setSaving(false)
  }

  const handleTest = async () => {
    setTesting(true); setTestResult(null)
    try {
      // 先保存当前配置
      await invoke('ai_save_config', { config })
      const r = await invoke<TestResult>('ai_test_connection')
      setTestResult(r)
    } catch (e) { setTestResult({ success: false, error: String(e) }) }
    setTesting(false)
  }

  if (!open) return null

  return (
    <div style={{ position: 'fixed', inset: 0, zIndex: 1000, display: 'flex', alignItems: 'center', justifyContent: 'center' }}>
      {/* 遮罩 */}
      <div onClick={onClose} style={{ position: 'absolute', inset: 0, background: 'rgba(0,0,0,0.4)', backdropFilter: 'blur(4px)' }} />
      {/* 面板 */}
      <div style={{ position: 'relative', background: '#fff', borderRadius: 16, boxShadow: '0 20px 60px rgba(0,0,0,0.15)', width: 420, padding: 0, overflow: 'hidden' }}>
        {/* 头部 */}
        <div style={{ padding: '16px 20px', borderBottom: '1px solid #f3f4f6', display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            <Settings size={16} color="#6366f1" />
            <span style={{ fontWeight: 600, fontSize: 14, color: '#111827' }}>AI 设置</span>
          </div>
          <button onClick={onClose} style={{ background: 'none', border: 'none', cursor: 'pointer', fontSize: 18, color: '#9CA3AF' }}>✕</button>
        </div>
        {/* 表单 */}
        <div style={{ padding: '16px 20px' }}>
          {[
            { label: 'AI 服务商', key: 'provider', placeholder: 'deepseek' },
            { label: '模型名称', key: 'model', placeholder: 'deepseek-chat' },
            { label: 'API 地址', key: 'base_url', placeholder: 'https://api.deepseek.com' },
            { label: 'API Key', key: 'api_key', placeholder: 'sk-...', type: 'password' },
          ].map(field => (
            <div key={field.key} style={{ marginBottom: 12 }}>
              <label style={{ display: 'block', fontSize: 11, fontWeight: 600, color: '#6B7280', marginBottom: 4 }}>{field.label}</label>
              <input
                type={(field as any).type || 'text'}
                value={(config as any)[field.key] || ''}
                onChange={e => setConfig(prev => ({ ...prev, [field.key]: e.target.value }))}
                placeholder={field.placeholder}
                style={{ width: '100%', padding: '8px 12px', border: '1px solid #E5E7EB', borderRadius: 8, fontSize: 12, outline: 'none', boxSizing: 'border-box' }}
                onFocus={e => (e.target.style.borderColor = '#6366f1')}
                onBlur={e => (e.target.style.borderColor = '#E5E7EB')}
              />
            </div>
          ))}
          {/* 测试结果 */}
          {testResult && (
            <div style={{ padding: '10px 12px', borderRadius: 8, background: testResult.success ? '#ECFDF5' : '#FEF2F2', border: `1px solid ${testResult.success ? '#059669' : '#DC2626'}`, marginBottom: 12, fontSize: 11 }}>
              {testResult.success ? (
                <div style={{ color: '#059669', display: 'flex', alignItems: 'center', gap: 6 }}>
                  <CheckCircle size={14} /> 连接成功
                  <span style={{ marginLeft: 'auto', color: '#6B7280' }}>模型: {testResult.model} | 延迟: {testResult.latency_ms}ms</span>
                </div>
              ) : (
                <div style={{ color: '#DC2626' }}>
                  <div style={{ display: 'flex', alignItems: 'center', gap: 6, marginBottom: 4 }}>
                    <XCircle size={14} /> 连接失败
                  </div>
                  <div style={{ color: '#991B1B', lineHeight: 1.4 }}>{testResult.error}</div>
                </div>
              )}
            </div>
          )}
          {saved && <div style={{ fontSize: 11, color: '#059669', marginBottom: 8 }}>✅ 配置已保存</div>}
        </div>
        {/* 底部按钮 */}
        <div style={{ padding: '12px 20px', borderTop: '1px solid #f3f4f6', display: 'flex', gap: 8 }}>
          <button onClick={handleTest} disabled={testing}
            style={{ flex: 1, padding: '8px 0', border: '1px solid #E5E7EB', borderRadius: 8, background: '#fff', fontSize: 12, fontWeight: 600, cursor: testing ? 'not-allowed' : 'pointer', display: 'flex', alignItems: 'center', justifyContent: 'center', gap: 6, color: '#374151' }}>
            {testing ? <Loader2 size={14} className="animate-spin" /> : <TestTube size={14} />}
            测试连接
          </button>
          <button onClick={handleSave} disabled={saving}
            style={{ flex: 1, padding: '8px 0', border: 'none', borderRadius: 8, background: '#6366f1', color: '#fff', fontSize: 12, fontWeight: 600, cursor: saving ? 'not-allowed' : 'pointer', display: 'flex', alignItems: 'center', justifyContent: 'center', gap: 6 }}>
            {saving ? <Loader2 size={14} className="animate-spin" /> : <Save size={14} />}
            保存
          </button>
        </div>
      </div>
    </div>
  )
}
