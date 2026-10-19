import { useState, useEffect } from 'react'
import { AnimatePresence, motion, useReducedMotion } from 'framer-motion'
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
  const reducedMotion = useReducedMotion()
  const [config, setConfig] = useState<AIConfig>({ provider: 'openrouter', api_key: '', base_url: 'https://openrouter.ai/api/v1', model: 'nvidia/nemotron-3-ultra-550b-a55b:free' })
  const [profiles, setProfiles] = useState<Record<string, AIConfig>>({})
  const [switching, setSwitching] = useState(false)
  const [saving, setSaving] = useState(false)
  const [testing, setTesting] = useState(false)
  const [testResult, setTestResult] = useState<TestResult | null>(null)
  const [saved, setSaved] = useState(false)

  useEffect(() => {
    if (open) {
      invoke<AIConfig>('ai_load_config').then(c => setConfig(c)).catch(() => {})
      setProfiles({})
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
    } catch (e) { setTestResult({ success: false, error: String(e) }) }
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

  const switchProvider = async (provider: string) => {
    setSwitching(true); setTestResult(null); setSaved(false)
    try {
      setProfiles(prev => ({ ...prev, [config.provider]: config }))
      const next = profiles[provider] ?? await invoke<AIConfig>('ai_load_provider_config', { provider })
      setConfig(next)
    } catch (e) { setTestResult({ success: false, error: String(e) }) }
    finally { setSwitching(false) }
  }

  return (
    <AnimatePresence>
    {open && <motion.div key="ai-settings" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.16 }} style={{ position: 'fixed', inset: 0, zIndex: 1000, display: 'flex', alignItems: 'center', justifyContent: 'center' }}>
      {/* 遮罩 */}
      <div onClick={onClose} style={{ position: 'absolute', inset: 0, background: 'rgba(0,0,0,0.4)', backdropFilter: 'blur(4px)' }} />
      {/* 面板 */}
      <motion.div initial={{ y: reducedMotion ? 0 : 6, scale: reducedMotion ? 1 : 0.985 }} animate={{ y: 0, scale: 1 }} transition={{ duration: reducedMotion ? 0.12 : 0.22, ease: [0.25, 1, 0.5, 1] }} style={{ position: 'relative', background: 'var(--fin-card, #fffefa)', color: 'var(--fin-ink, #26322f)', borderRadius: 12, boxShadow: '0 20px 60px rgba(31,47,43,0.15)', width: 'min(420px, calc(100vw - 24px))', maxHeight: 'calc(100vh - 24px)', padding: 0, overflowY: 'auto' }}>
        {/* 头部 */}
        <div style={{ padding: '16px 20px', borderBottom: '1px solid var(--fin-border, #deded8)', display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            <Settings size={16} color="var(--fin-accent, #315f59)" />
            <span style={{ fontWeight: 600, fontSize: 14, color: 'var(--fin-ink, #26322f)' }}>AI 设置</span>
          </div>
          <button onClick={onClose} style={{ background: 'none', border: 'none', cursor: 'pointer', fontSize: 18, color: '#9CA3AF' }}>✕</button>
        </div>
        {/* 表单 */}
        <div style={{ padding: '16px 20px' }}>
          <label style={{ display: 'block', fontSize: 14, marginBottom: 8 }}>全软件默认 AI 服务</label>
          <select aria-label="AI 服务商" value={config.provider} disabled={switching || testing || saving} onChange={e => switchProvider(e.target.value)} style={{ width: '100%', padding: 10, fontSize: 14, marginBottom: 12 }}>
            <option value="openrouter">OpenRouter · 免费模型自动切换（默认）</option>
            <option value="deepseek">DeepSeek Flash · 收费备用</option>
          </select>
          <p style={{ fontSize: 13, lineHeight: 1.6, color: '#4B5563', marginBottom: 14 }}>
            {config.provider === 'openrouter' ? '优先 Ultra → Lightning → Inkling；不可用时依次切换，最后尝试零价格 Flash。每次核验免费价格并遵循账户隐私设置。云端优先整表提交给支持 1M 上下文的模型，只有超出容量才拆分，整次核对最多 3 片（每个文件不超过 3 片），仍超限明确提示；本地核对不分片。' : '仅使用 deepseek-flash，按 DeepSeek 官方价格收费。保存后所有 AI 功能使用此备用服务。'}
          </p>
          {config.provider === 'openrouter' && <label style={{display:'block',fontSize:13,marginBottom:12}}>模型策略
            <select aria-label="免费模型策略" value={config.model} disabled={switching || testing || saving} onChange={e=>setConfig(c=>({...c,model:e.target.value}))} style={{width:'100%',padding:10,marginTop:6}}>
              <option value="nvidia/nemotron-3-ultra-550b-a55b:free">Ultra → Lightning → Inkling → Flash</option>
              <option value="free-flash-auto">小数据优先 Flash，失败后使用免费队列</option>
            </select>
          </label>}
          {[
            { label: 'API 地址', key: 'base_url', placeholder: 'https://api.deepseek.com' },
            { label: 'API Key', key: 'api_key', placeholder: 'sk-...', type: 'password' },
          ].map(field => (
            <div key={field.key} style={{ marginBottom: 12 }}>
              <label style={{ display: 'block', fontSize: 11, fontWeight: 600, color: '#6B7280', marginBottom: 4 }}>{field.label}</label>
              <input
                type={(field as any).type || 'text'}
                readOnly={field.key !== 'api_key'}
                disabled={switching || testing || saving}
                value={(config as any)[field.key] || ''}
                onChange={e => setConfig(prev => ({ ...prev, [field.key]: e.target.value }))}
                placeholder={field.placeholder}
                style={{ width: '100%', padding: '8px 12px', border: '1px solid #E5E7EB', borderRadius: 8, fontSize: 12, outline: 'none', boxSizing: 'border-box' }}
                onFocus={e => (e.target.style.borderColor = 'var(--fin-accent, #315f59)')}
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
        <div style={{ padding: '12px 20px', borderTop: '1px solid var(--fin-border, #deded8)', display: 'flex', gap: 8 }}>
          <button onClick={handleTest} disabled={testing || saving || switching}
            style={{ flex: 1, padding: '8px 0', border: '1px solid #E5E7EB', borderRadius: 8, background: '#fff', fontSize: 12, fontWeight: 600, cursor: testing ? 'not-allowed' : 'pointer', display: 'flex', alignItems: 'center', justifyContent: 'center', gap: 6, color: '#374151' }}>
            {testing ? <Loader2 size={14} className="animate-spin" /> : <TestTube size={14} />}
            测试连接
          </button>
          <button onClick={handleSave} disabled={saving || testing || switching}
            style={{ flex: 1, padding: '8px 0', border: 'none', borderRadius: 8, background: 'var(--fin-accent, #315f59)', color: '#fff', fontSize: 12, fontWeight: 600, cursor: saving ? 'not-allowed' : 'pointer', display: 'flex', alignItems: 'center', justifyContent: 'center', gap: 6 }}>
            {saving ? <Loader2 size={14} className="animate-spin" /> : <Save size={14} />}
            保存
          </button>
        </div>
      </motion.div>
    </motion.div>}
    </AnimatePresence>
  )
}
