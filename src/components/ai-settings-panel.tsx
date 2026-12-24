import { useState, useEffect } from 'react'
import { AnimatePresence, motion, useReducedMotion } from 'framer-motion'
import { invoke } from '@tauri-apps/api/core'
import { Save, TestTube, CheckCircle, XCircle, Loader2, Settings, RefreshCw, ShieldCheck, Sparkles } from 'lucide-react'
import { normalizePoolStatus, poolScoreLabel, type PoolStatus } from '@/lib/ai-pool-status'

interface AIConfig {
  provider: string
  api_key: string
  base_url: string
  model: string
}

interface ProviderPreset {
  id: string
  label: string
  group: string
  base_url: string
  default_model: string
  models: string[]
  editable_base_url: boolean
  editable_model: boolean
  note: string
}

// 仅作后端命令不可用时的最小兜底；完整列表由 ai_provider_presets 提供。
const FALLBACK_PRESETS: ProviderPreset[] = [
  { id: 'openrouter', group: '免费 / 默认', label: 'OpenRouter · 免费模型自动切换（默认）', base_url: 'https://openrouter.ai/api/v1', default_model: 'nvidia/nemotron-3-ultra-550b-a55b:free', models: ['nvidia/nemotron-3-ultra-550b-a55b:free'], editable_base_url: false, editable_model: false, note: '仅使用零价免费模型；失败不会自动切换到收费服务。' },
  { id: 'deepseek', group: '厂商官方直连', label: 'DeepSeek 深度求索', base_url: 'https://api.deepseek.com', default_model: 'deepseek-flash', models: ['deepseek-flash', 'deepseek-v4-pro'], editable_base_url: false, editable_model: false, note: '默认 Flash；Pro 仅手动选择。' },
]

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


interface QuickReplyConfig {
  mode: string
  model: string
  backup_model: string
  backup_model_2: string
  auto_failover: boolean
  timeout_secs: number
  max_output_tokens: number
}

interface FastAiConfig {
  provider: string
  enabled: boolean
  model: string
  backup_a: string
  backup_b: string
  streaming: boolean
  auto_failover: boolean
  timeout_quick_reply_secs: number
  timeout_note_secs: number
  timeout_summary_secs: number
  timeout_title_secs: number
}

interface QuickReplyCandidate {
  id: string
  label: string
  available: boolean
  note: string
  reasoning_mandatory?: boolean
}

interface QuickReplyTestResult {
  success: boolean
  model: string
  mode: string
  latency_ms: number
  error?: string | null
}

const STATE_LABEL: Record<string, string> = {
  DISCOVERED: '已发现',
  PROBING: '探针中',
  QUALIFYING: '待盲测',
  QUALIFIED: '合格可接替',
  COOLDOWN: '临时故障',
  QUARANTINED: '不达标隔离',
  RETIRED: '已下架',
}

export function AISettingsPanel({ open, onClose }: AISettingsPanelProps) {
  const reducedMotion = useReducedMotion()
  const [config, setConfig] = useState<AIConfig>({ provider: 'openrouter', api_key: '', base_url: 'https://openrouter.ai/api/v1', model: 'nvidia/nemotron-3-ultra-550b-a55b:free' })
  const [presets, setPresets] = useState<ProviderPreset[]>(FALLBACK_PRESETS)
  const [profiles, setProfiles] = useState<Record<string, AIConfig>>({})
  const [switching, setSwitching] = useState(false)
  const [saving, setSaving] = useState(false)
  const [testing, setTesting] = useState(false)
  const [testResult, setTestResult] = useState<TestResult | null>(null)
  const [saved, setSaved] = useState(false)
  // V5.0 §11：候补清单与两个开关
  const [pool, setPool] = useState<PoolStatus | null>(null)
  const [poolBusy, setPoolBusy] = useState(false)
  const [poolMsg, setPoolMsg] = useState('')
  // AI 快捷回复独立配置（与其他 AI 模块完全隔离）
  const [qr, setQr] = useState<QuickReplyConfig>({ mode: 'model', model: 'nvidia/nemotron-3.5-lightning:free', backup_model: 'nvidia/nemotron-3-ultra-550b-a55b:free', backup_model_2: 'nvidia/nemotron-3.5-super-vl:free', auto_failover: true, timeout_secs: 8, max_output_tokens: 2000 })
  const [qrCandidates, setQrCandidates] = useState<QuickReplyCandidate[]>([])
  const [qrTesting, setQrTesting] = useState(false)
  const [qrTest, setQrTest] = useState<QuickReplyTestResult | null>(null)
  const [qrMsg, setQrMsg] = useState('')
  const [fast, setFast] = useState<FastAiConfig>({ provider: 'openrouter', enabled: true, model: 'nvidia/nemotron-3.5-lightning:free', backup_a: 'nvidia/nemotron-3-ultra-550b-a55b:free', backup_b: 'nvidia/nemotron-3.5-super-vl:free', streaming: true, auto_failover: true, timeout_quick_reply_secs: 8, timeout_note_secs: 12, timeout_summary_secs: 15, timeout_title_secs: 8 })
  const activePreset = presets.find(p => p.id === config.provider) ?? FALLBACK_PRESETS[0]
  const [fastModels, setFastModels] = useState<QuickReplyCandidate[]>([])
  const [fastMsg, setFastMsg] = useState('')
  const [modelsRefreshing, setModelsRefreshing] = useState(false)
  const refreshModels = async () => {
    setModelsRefreshing(true)
    try {
      const models = await invoke<QuickReplyCandidate[]>('quick_reply_refresh_candidates')
      setFastModels(models); setQrCandidates(models)
      setFastMsg(`已刷新 ${models.length} 个免费候选（目录可见不代表已实测）`)
    } catch (error) { setFastMsg(`免费模型目录读取失败：${String(error)}`) }
    finally { setModelsRefreshing(false) }
  }

  const saveFast = async (next: FastAiConfig) => {
    setFast(next); setFastMsg('')
    try {
      setFast(await invoke<FastAiConfig>('fast_ai_save_config', { config: next }))
      setFastMsg('已保存')
      setTimeout(() => setFastMsg(''), 1600)
    } catch (e) { setFastMsg(`保存失败：${String(e)}`) }
  }

  const loadQr = () => {
    invoke<QuickReplyConfig>('quick_reply_load_config').then(setQr).catch(() => {})
    invoke<QuickReplyCandidate[]>('quick_reply_list_candidates').then(setQrCandidates).catch(() => setQrCandidates([]))
  }

  const loadFast = () => {
    invoke<FastAiConfig>('fast_ai_load_config').then(setFast).catch(() => {})
    invoke<QuickReplyCandidate[]>('quick_reply_list_candidates').then(setFastModels).catch(e => { setFastModels([]); setFastMsg(`免费模型目录读取失败：${String(e)}`) })
  }

  /** 快捷回复配置改动即存（所有设置项真实生效，不出现假配置）。 */
  const saveQr = async (next: QuickReplyConfig) => {
    setQr(next)
    setQrMsg('')
    try {
      const saved = await invoke<QuickReplyConfig>('quick_reply_save_config', { config: next })
      setQr(saved)
      setQrMsg('已保存')
      setTimeout(() => setQrMsg(''), 1600)
    } catch (e) {
      setQrMsg(`保存失败：${String(e)}`)
    }
  }

  const testQr = async () => {
    setQrTesting(true); setQrTest(null)
    try {
      const r = await invoke<QuickReplyTestResult>('quick_reply_test_connection')
      setQrTest(r)
    } catch (e) { setQrTest({ success: false, model: '', mode: '', latency_ms: 0, error: String(e) }) }
    setQrTesting(false)
  }

  const loadPool = () => {
    invoke<unknown>('ai_free_pool_status').then(value => setPool(normalizePoolStatus(value))).catch(() => setPool(null))
  }

  useEffect(() => {
    if (open) {
      invoke<ProviderPreset[]>('ai_provider_presets').then(list => { if (list.length) setPresets(list) }).catch(() => {})
      invoke<AIConfig>('ai_load_config').then(c => setConfig(c)).catch(() => {})
      setProfiles({})
      setTestResult(null)
      setSaved(false)
      setPoolMsg('')
      setQrTest(null); setQrMsg('')
      loadPool()
      loadQr()
      loadFast()
    }
  }, [open])

  const togglePool = async (key: 'auto_discover' | 'auto_follow', value: boolean) => {
    try {
      const next = await invoke<unknown>('ai_free_pool_configure', { [key]: value } as any)
      setPool(normalizePoolStatus(next))
      setPoolMsg(key === 'auto_follow'
        ? (value ? '已开启自动接替：合格候补可在主备失效时接管' : '已关闭自动接替：主备失效即停止，不会请求候补模型')
        : (value ? '已开启自动发现：每天最多刷新一次目录' : '已关闭自动发现：不再自动连接目录'))
    } catch (e) { setPoolMsg(String(e)) }
  }

  const detectPool = async () => {
    setPoolBusy(true); setPoolMsg('正在检测：先做连通性探针，再用合成财务样例盲测；全程只用虚构数据，不发送本机流水。')
    try {
      const next = await invoke<unknown>('ai_free_pool_refresh', { force: true })
      setPool(normalizePoolStatus(next))
      const tested = next && typeof next === 'object' && 'tested' in next && Array.isArray(next.tested) ? next.tested : []
      setPoolMsg(tested && tested.length
        ? `检测完成：${tested.length} 个候选，合格 ${tested.filter(t => t.state === 'QUALIFIED').length} 个。`
        : '检测完成：目录里没有新的可评测免费候选。')
    } catch (e) { setPoolMsg(String(e)) }
    finally { setPoolBusy(false) }
  }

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
            {[...new Set(presets.map(p => p.group))].map(group => <optgroup key={group} label={group}>
              {presets.filter(p => p.group === group).map(p => <option key={p.id} value={p.id}>{p.label}</option>)}
            </optgroup>)}
          </select>
          <p style={{ fontSize: 13, lineHeight: 1.6, color: '#4B5563', marginBottom: 14 }}>
            {config.provider === 'openrouter'
              ? '主备固定为 Ultra → Lightning：首选 Ultra，不可用时回退 Lightning；主备都不可用时，才会轮到下方"合格候补"里通过全部测试的免费模型。每次调用都核验 prompt/completion/request/image 全部为零价并遵循账户隐私设置。云端容量不足时最多拆成 3 片，超出容量会明确留下未完成记录；本地核对不分片。'
              : config.provider === 'deepseek'
                ? '使用 DeepSeek 官方 API，默认服务模型为 Flash。决策委员会可以完整测试官方目录，但方案只使用你在下方明确选择的模型；未选择 Pro 时，Pro 不会自动参与讨论或候补。测试和讨论会按你的 DeepSeek 账户计费。'
                : activePreset.note}
          </p>
          {config.provider === 'openrouter' && <label style={{display:'block',fontSize:13,marginBottom:12}}>免费模型队列
            <select aria-label="免费模型策略" value={config.model} disabled={switching || testing || saving} onChange={e=>setConfig(c=>({...c,model:e.target.value}))} style={{width:'100%',padding:10,marginTop:6}}>
              <option value="nvidia/nemotron-3-ultra-550b-a55b:free">Ultra → Lightning（全程零价格）</option>
            </select>
          </label>}
          {config.provider === 'deepseek' && <label style={{display:'block',fontSize:13,marginBottom:12}}>DeepSeek 使用模型
            <select aria-label="DeepSeek 使用模型" value={config.model} disabled={switching || testing || saving} onChange={e=>setConfig(c=>({...c,model:e.target.value}))} style={{width:'100%',padding:10,marginTop:6}}>
              <option value="deepseek-flash">DeepSeek Flash（默认；委员会全部角色使用）</option>
              <option value="deepseek-v4-pro">DeepSeek V4 Pro（仅手动选择后使用）</option>
            </select>
          </label>}
          {activePreset.editable_model && <label style={{display:'block',fontSize:13,marginBottom:12}}>模型 ID
            <input aria-label="模型 ID" list="ai-model-suggestions" value={config.model} disabled={switching || testing || saving}
              onChange={e => setConfig(c => ({ ...c, model: e.target.value }))}
              placeholder={activePreset.default_model || '中转站支持的模型 ID，如 moonshot-v1-8k'}
              style={{ width: '100%', padding: 10, marginTop: 6, border: '1px solid #E5E7EB', borderRadius: 8, fontSize: 13, boxSizing: 'border-box' }} />
            <datalist id="ai-model-suggestions">{activePreset.models.map(id => <option key={id} value={id} />)}</datalist>
          </label>}
          {/* V5.0 §11：合格候补（只增必要设置） */}
          {config.provider === 'openrouter' && pool && (
            <div style={{ border: '1px solid var(--fin-border, #deded8)', borderRadius: 10, padding: '10px 12px', marginBottom: 14, background: '#fafaf7' }}>
              <div style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 12, fontWeight: 600, marginBottom: 8 }}>
                <ShieldCheck size={14} color="var(--fin-accent, #315f59)" />
                合格候补池
                <span style={{ marginLeft: 'auto', fontWeight: 400, color: '#6B7280', fontSize: 11 }}>
                  门槛 精度≥{Math.round(pool.min_precision * 100)}% · 召回≥{Math.round(pool.min_recall * 100)}%
                </span>
              </div>
              <div style={{ fontSize: 11, color: '#4B5563', lineHeight: 1.7, marginBottom: 8 }}>
                <div>主备：{pool.required.join(' → ')}</div>
                <div>自动接替中：{pool.fallback_pool.length ? pool.fallback_pool.join(' → ') : '暂无（主备失效即停止，不会随机找模型）'}</div>
              </div>
              {pool.entries.length > 0 && (
                <div style={{ maxHeight: 116, overflowY: 'auto', border: '1px solid #E5E7EB', borderRadius: 8, background: '#fff', padding: '6px 8px', marginBottom: 8 }}>
                  {pool.entries.map(e => (
                    <div key={e.model_id} style={{ fontSize: 11, lineHeight: 1.6, display: 'flex', gap: 6 }}>
                      <span style={{ color: e.state === 'QUALIFIED' ? '#059669' : e.state === 'QUARANTINED' ? '#B45309' : '#6B7280', minWidth: 68 }}>
                        {STATE_LABEL[e.state] ?? e.state}
                      </span>
                      <span style={{ flex: 1, wordBreak: 'break-all' }}>{e.model_id}</span>
                      <span style={{ color: '#6B7280' }}>{poolScoreLabel(e.precision)}/{poolScoreLabel(e.recall)}</span>
                    </div>
                  ))}
                </div>
              )}
              <div style={{ display: 'flex', gap: 12, fontSize: 11, marginBottom: 8 }}>
                <label style={{ display: 'flex', alignItems: 'center', gap: 4, cursor: 'pointer' }}>
                  <input type="checkbox" checked={pool.auto_discover} disabled={poolBusy}
                    onChange={e => togglePool('auto_discover', e.target.checked)} />
                  自动发现免费模型
                </label>
                <label style={{ display: 'flex', alignItems: 'center', gap: 4, cursor: 'pointer' }}>
                  <input type="checkbox" checked={pool.auto_follow} disabled={poolBusy}
                    onChange={e => togglePool('auto_follow', e.target.checked)} />
                  自动接替
                </label>
              </div>
              <button onClick={detectPool} disabled={poolBusy}
                style={{ width: '100%', padding: '6px 0', border: '1px solid #E5E7EB', borderRadius: 8, background: '#fff', fontSize: 11, fontWeight: 600, color: '#374151', cursor: poolBusy ? 'not-allowed' : 'pointer', display: 'flex', alignItems: 'center', justifyContent: 'center', gap: 5 }}>
                {poolBusy ? <Loader2 size={12} className="animate-spin" /> : <RefreshCw size={12} />}
                立即检测免费候补
              </button>
              {poolMsg && <div style={{ fontSize: 11, color: '#4B5563', lineHeight: 1.5, marginTop: 6 }}>{poolMsg}</div>}
              {!poolMsg && pool.last_refresh && <div style={{ fontSize: 10, color: '#9CA3AF', marginTop: 6 }}>上次自动刷新：{new Date(pool.last_refresh).toLocaleString('zh-CN')}</div>}
              <div style={{ fontSize: 10, color: '#9CA3AF', marginTop: 4 }}>资格测试只用虚构财务样例，不发送本机任何流水；未通过测试的模型不会处理真实数据。</div>
            </div>
          )}
          {config.provider === 'deepseek' && (
            <div style={{ padding: '10px 12px', borderRadius: 8, background: '#FFF7ED', border: '1px solid #FDBA74', marginBottom: 14, fontSize: 11, color: '#9A3412', lineHeight: 1.6 }}>
              <strong>正在使用 DeepSeek 官方 API（收费）。</strong>这是手动选项，不会在 OpenRouter 免费模型失败后自动切换过来。默认仅使用 Flash；只有你在上方明确改为 Pro 并保存后，委员会才会使用 Pro，Flash 失败也不会自动切换到 Pro。决策委员会中，只有你主动点击“测试全部官方模型”或开始已应用的 DeepSeek 方案后才会产生费用。
            </div>
          )}
          {activePreset.editable_model && (
            <div style={{ padding: '10px 12px', borderRadius: 8, background: '#FFF7ED', border: '1px solid #FDBA74', marginBottom: 14, fontSize: 11, color: '#9A3412', lineHeight: 1.6 }}>
              <strong>正在使用「{activePreset.label}」（按所选服务计费）。</strong>
              这是你手动选择的 OpenAI 兼容服务；不会在 OpenRouter 免费模型失败后自动切换过来，也不会附加免费候补池。测试连接与正式调用都会向该地址发送本次内容并按服务商规则计费。
            </div>
          )}
          {[
            { label: 'API 地址', key: 'base_url', placeholder: activePreset.editable_base_url ? 'https://your-relay.example.com/v1' : activePreset.base_url },
            { label: 'API Key', key: 'api_key', placeholder: 'sk-...', type: 'password' },
          ].map(field => (
            <div key={field.key} style={{ marginBottom: 12 }}>
              <label style={{ display: 'block', fontSize: 11, fontWeight: 600, color: '#6B7280', marginBottom: 4 }}>{field.label}</label>
              <input
                type={(field as any).type || 'text'}
                readOnly={field.key === 'base_url' && !activePreset.editable_base_url}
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
          {/* 普通功能极速 AI：与财务对账和决策委员会配置隔离 */}
          <div style={{ border: '1px solid var(--fin-border, #deded8)', borderRadius: 10, padding: '12px 14px', marginBottom: 14, background: '#fafaf7' }}>
            <div style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 13, fontWeight: 600, marginBottom: 4 }}>
              <Sparkles size={14} color="var(--fin-accent, #315f59)" /> 普通 AI 极速模式
              {fastMsg && <span style={{ marginLeft: 'auto', fontWeight: 400, fontSize: 11, color: fastMsg.startsWith('保存失败') || fastMsg.startsWith('免费模型目录读取失败') ? '#DC2626' : '#059669' }}>{fastMsg}</span>}
            </div>
            <p style={{ fontSize: 11, color: '#6B7280', lineHeight: 1.6, marginBottom: 10 }}>只供便签、剪贴板等普通 AI 功能使用；银行对账和 AI 决策委员会不读取这套配置。</p>
            <label style={{ display: 'block', fontSize: 11, fontWeight: 600, color: '#6B7280', marginBottom: 8 }}>普通 AI 服务来源
              <select aria-label="普通 AI 服务来源" value={fast.provider} onChange={e => void saveFast({ ...fast, provider: e.target.value })} style={{ width: '100%', padding: 7, marginTop: 4, border: '1px solid #E5E7EB', borderRadius: 7, fontSize: 11 }}>
                <option value="openrouter">OpenRouter 免费模型队列（零费用上限）</option>
                <option value="default">跟随全软件默认 AI 服务（Kimi / 中转站 / DeepSeek）</option>
              </select>
            </label>
            {fast.provider === 'default' && config.provider !== 'openrouter'
              ? <p style={{ fontSize: 11, color: '#9A3412', lineHeight: 1.6, marginBottom: 10 }}>便签与剪贴板普通 AI 现使用「{activePreset.label}」的 {config.model || '（未填写模型 ID）'}，按该服务计费；快捷回复仍独立使用免费队列。</p>
              : <>
            <button type="button" disabled={modelsRefreshing} onClick={() => void refreshModels()} style={{ fontSize: 11, marginBottom: 10 }}>{modelsRefreshing ? '正在读取免费目录…' : '刷新免费模型目录（不调用模型）'}</button>
            <label style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 11, marginBottom: 10 }}><input type="checkbox" checked={fast.enabled} onChange={e => void saveFast({ ...fast, enabled: e.target.checked })} /> 极速路由（延迟优先）</label>
            {([['主模型', 'model'], ['候补 A', 'backup_a'], ['候补 B', 'backup_b']] as const).map(([label, key]) => (
              <label key={key} style={{ display: 'block', fontSize: 11, fontWeight: 600, color: '#6B7280', marginBottom: 8 }}>{label}
                <select aria-label={`极速 AI ${label}`} value={fast[key]} onChange={e => void saveFast({ ...fast, [key]: e.target.value })} style={{ width: '100%', padding: 7, marginTop: 4, border: '1px solid #E5E7EB', borderRadius: 7, fontSize: 11 }}>
                  {[...new Set([fast[key], ...fastModels.map(c => c.id)])].map(id => {
                    const model = fastModels.find(c => c.id === id)
                    return <option key={id} value={id}>{model?.label ?? id}{model?.reasoning_mandatory ? ' · 必须推理（手动选择）' : ''}</option>
                  })}
                </select>
              </label>
            ))}</>}
            <div style={{ display: 'flex', alignItems: 'center', gap: 12, flexWrap: 'wrap', fontSize: 11, marginBottom: 8 }}>
              <label style={{ display: 'flex', alignItems: 'center', gap: 4 }}><input type="checkbox" checked={fast.streaming} onChange={e => void saveFast({ ...fast, streaming: e.target.checked })} /> 流式响应</label>
              <label style={{ display: 'flex', alignItems: 'center', gap: 4 }}><input type="checkbox" checked={fast.auto_failover} onChange={e => void saveFast({ ...fast, auto_failover: e.target.checked })} /> 自动切换候补</label>
            </div>
            <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 7, fontSize: 10, color: '#6B7280' }}>
              {([['快捷回复', 'timeout_quick_reply_secs'], ['便签处理', 'timeout_note_secs'], ['文章摘要', 'timeout_summary_secs'], ['自动标题', 'timeout_title_secs']] as const).map(([label, key]) => <label key={key}>{label}超时（秒）<input aria-label={`${label}超时`} type="number" min={3} max={60} value={fast[key]} onChange={e => void saveFast({ ...fast, [key]: Math.max(3, Math.min(60, Number(e.target.value) || 8)) })} style={{ width: '100%', padding: '5px 6px', marginTop: 3, border: '1px solid #E5E7EB', borderRadius: 6, boxSizing: 'border-box' }} /></label>)}
            </div>
            <div style={{ fontSize: 10, color: '#6B7280', marginTop: 7 }}>开启自动切换后，配置的候补不可用时可补充当前目录中能力符合的免费模型，最多尝试 3 个。单次超时按上方设置，总等待上限为其 2 倍（最长 60 秒，含目录读取）。无法关闭推理的模型会保留默认推理。</div>
          </div>
          {/* AI 快捷回复独立配置（与普通 AI 其余模块也各自保存） */}
          <div style={{ border: '1px solid var(--fin-border, #deded8)', borderRadius: 10, padding: '12px 14px', marginBottom: 14, background: '#fafaf7' }}>
            <div style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 13, fontWeight: 600, marginBottom: 4 }}>
              <Sparkles size={14} color="var(--fin-accent, #315f59)" />
              AI 快捷回复
              {qrMsg && <span style={{ marginLeft: 'auto', fontWeight: 400, fontSize: 11, color: qrMsg.startsWith('保存失败') ? '#DC2626' : '#059669' }}>{qrMsg}</span>}
            </div>
            <p style={{ fontSize: 11, color: '#6B7280', lineHeight: 1.6, marginBottom: 10 }}>
              仅作用于剪贴板 / Alt+Z 的「生成回复」；它的模型与普通 AI 默认模型独立保存。
            </p>
            <label style={{ display: 'block', fontSize: 11, fontWeight: 600, color: '#6B7280', marginBottom: 4 }}>主模型</label>
            <select aria-label="快捷回复主模型" value={qr.model}
              onChange={e => { void saveQr({ ...qr, mode: 'model', model: e.target.value }) }}
              style={{ width: '100%', padding: 8, fontSize: 12, marginBottom: 10, border: '1px solid #E5E7EB', borderRadius: 8, boxSizing: 'border-box' }}>
              {qr.model && !qrCandidates.some(c => c.id === qr.model) && <option value={qr.model}>{qr.model}（目录中未找到，请刷新或更换）</option>}
              {qrCandidates.map(c => (
                <option key={c.id} value={c.id} disabled={!c.available}>
                  {c.label}{c.reasoning_mandatory ? '（必须推理）' : ''}{c.available ? '' : '（当前不可用）'}
                </option>
              ))}
            </select>
            {qr.mode === 'model' && (() => {
              const picked = qrCandidates.find(c => c.id === qr.model)
              return picked && !picked.available
                ? <p style={{ fontSize: 11, color: '#B45309', marginBottom: 10 }}>{picked.note}</p>
                : null
            })()}
            <label style={{ display: 'block', fontSize: 11, fontWeight: 600, color: '#6B7280', marginBottom: 4 }}>备用模型 A（可选）</label>
            <select aria-label="快捷回复备用模型" value={qr.backup_model}
              onChange={e => void saveQr({ ...qr, backup_model: e.target.value })}
              style={{ width: '100%', padding: 8, fontSize: 12, marginBottom: 10, border: '1px solid #E5E7EB', borderRadius: 8, boxSizing: 'border-box' }}>
              <option value="">不使用备用模型</option>
              {qr.backup_model && !qrCandidates.some(c => c.id === qr.backup_model) && <option value={qr.backup_model}>{qr.backup_model}（目录中未找到）</option>}
              {qrCandidates.filter(c => c.available).map(c => <option key={c.id} value={c.id}>{c.label}</option>)}
            </select>
            <label style={{ display: 'block', fontSize: 11, fontWeight: 600, color: '#6B7280', marginBottom: 4 }}>备用模型 B（可选）</label>
            <select aria-label="快捷回复第二备用模型" value={qr.backup_model_2}
              onChange={e => void saveQr({ ...qr, backup_model_2: e.target.value })}
              style={{ width: '100%', padding: 8, fontSize: 12, marginBottom: 10, border: '1px solid #E5E7EB', borderRadius: 8, boxSizing: 'border-box' }}>
              <option value="">不使用第二备用</option>
              {qr.backup_model_2 && !qrCandidates.some(c => c.id === qr.backup_model_2) && <option value={qr.backup_model_2}>{qr.backup_model_2}（目录中未找到）</option>}
              {qrCandidates.filter(c => c.available).map(c => <option key={c.id} value={c.id}>{c.label}{c.reasoning_mandatory ? '（必须推理）' : ''}</option>)}
            </select>
            <div style={{ display: 'flex', alignItems: 'center', gap: 12, marginBottom: 10, flexWrap: 'wrap' }}>
              <label style={{ display: 'flex', alignItems: 'center', gap: 4, cursor: 'pointer', fontSize: 11 }}>
                <input type="checkbox" checked={qr.auto_failover} onChange={e => void saveQr({ ...qr, auto_failover: e.target.checked })} />
                自动故障切换
              </label>
              <label style={{ display: 'flex', alignItems: 'center', gap: 4, fontSize: 11 }}>
                回复超时
                <input type="number" min={3} max={60} value={qr.timeout_secs}
                  onChange={e => void saveQr({ ...qr, timeout_secs: Math.max(3, Math.min(60, Number(e.target.value) || 8)) })}
                  style={{ width: 52, padding: '4px 6px', border: '1px solid #E5E7EB', borderRadius: 6, fontSize: 11 }} />
                秒
              </label>
            </div>
            {!qr.auto_failover && <p style={{ fontSize: 11, color: '#92400e' }}>自动切换已关闭：主模型不可用时会直接报错。开启后可使用免费候补。</p>}
            <p style={{ fontSize: 10, color: '#6B7280' }}>超时按每个模型计算；本次总等待最长 {Math.min(qr.timeout_secs * 2, 60)} 秒（含目录读取）。开启故障切换后，候补失效时可尝试目录中的其他免费文本模型，最多 3 个。</p>
            <button onClick={testQr} disabled={qrTesting}
              style={{ width: '100%', padding: '6px 0', border: '1px solid #E5E7EB', borderRadius: 8, background: '#fff', fontSize: 11, fontWeight: 600, color: '#374151', cursor: qrTesting ? 'not-allowed' : 'pointer', display: 'flex', alignItems: 'center', justifyContent: 'center', gap: 5 }}>
              {qrTesting ? <Loader2 size={12} className="animate-spin" /> : <TestTube size={12} />}
              测试快捷回复模型
            </button>
            {qrTest && (
              <div style={{ marginTop: 8, fontSize: 11, color: qrTest.success ? '#059669' : '#DC2626', lineHeight: 1.5 }}>
                {qrTest.success
                  ? `连接成功：${qrTest.model || '原有模型队列'}${qrTest.latency_ms ? ` · 延迟 ${qrTest.latency_ms}ms` : ''}`
                  : `连接失败：${qrTest.error ?? '未知错误'}`}
              </div>
            )}
            <div style={{ fontSize: 10, color: '#9CA3AF', marginTop: 6, wordBreak: 'break-all' }}>
              当前生效：{qr.model} → {qr.backup_model || '无候补 A'} → {qr.backup_model_2 || '无候补 B'}；全程零价封顶，绝不调用收费模型。
            </div>
          </div>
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
