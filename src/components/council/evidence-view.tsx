import { useEffect, useState } from "react"
import { Calculator, FileCheck2, Plus, ShieldQuestion, Upload, Send, GlobeOff } from "lucide-react"
import { STATUS_TEXT, STATUS_TONE, api, type Bundle, type OutboundPreview, type SearchCapability } from "./api"

type Props = {
  bundle: Bundle
  onAdd: (payload: Record<string, any>) => void
  onMark: (id: string, note: string) => void
  onCalc: (expression: string, label: string) => void
  notify: (text: string, tone?: "info" | "error" | "ok") => void
}

export function EvidenceView({ bundle, onAdd, onMark, onCalc, notify }: Props) {
  const [open, setOpen] = useState(false)
  const [title, setTitle] = useState("")
  const [content, setContent] = useState("")
  const [source, setSource] = useState("")
  const [url, setUrl] = useState("")
  const [date, setDate] = useState("")
  const [expression, setExpression] = useState("")
  const [calcLabel, setCalcLabel] = useState("")
  const [markingId, setMarkingId] = useState<string | null>(null)
  const [note, setNote] = useState("")
  const [preview, setPreview] = useState<OutboundPreview | null>(null)
  const [capability, setCapability] = useState<SearchCapability | null>(null)
  const [previewing, setPreviewing] = useState(false)

  const summary = bundle.evidence_summary
  const noEvidence = bundle.evidence.length === 0

  // 检索能力是静态事实：只查一次，明确告诉用户能不能联网。
  useEffect(() => {
    void api.searchCapability().then(setCapability).catch(() => undefined)
  }, [])

  const loadPreview = async () => {
    setPreviewing(true)
    try {
      setPreview(await api.previewOutbound(bundle.session.id))
    } catch (error) {
      notify(`外发预览失败：${String(error)}`, "error")
    } finally {
      setPreviewing(false)
    }
  }

  return (
    <div className="space-y-3">
      <div className="cv-card">
        <div className="flex items-start justify-between gap-3">
          <div>
            <p className="cv-eyebrow">证据状态</p>
            <p className="cv-sub">
              共 {summary.total} 条 · 已核验 {summary.verified} · 未核验 {summary.unverified} · 冲突 {summary.conflicted}
            </p>
          </div>
          <span className="cv-chip">未配置联网检索</span>
        </div>
        {capability && !capability.available && (
          <p className="mt-1.5 flex items-start gap-1 text-[10.5px] leading-relaxed text-muted-foreground">
            <GlobeOff className="mt-0.5 h-3 w-3 shrink-0" />
            <span>
              {capability.note}
              {capability.fallback ? ` ${capability.fallback}` : ""}
            </span>
          </p>
        )}
        <div className="mt-2 grid grid-cols-4 gap-2 text-[10.5px]">
          <StatusTile label="已取得" value={countBy(bundle, "SOURCE_PRESENT")} />
          <StatusTile label="来源已核对" value={countBy(bundle, "SOURCE_CHECKED")} />
          <StatusTile label="计算已验算" value={countBy(bundle, "CALC_VERIFIED")} />
          <StatusTile label="未核验 / 冲突" value={countBy(bundle, "UNVERIFIED") + countBy(bundle, "CONFLICTED")} />
        </div>
        <p className="mt-2 text-[10px] leading-relaxed text-muted-foreground">
          规则：<b>来源已核对</b> 只能由你点「标记已核对」产生，<b>计算已验算</b> 只能由下方本地计算器产生。
          多个 AI 意见一致不构成证据；AI 也不能自行把状态改上去。
        </p>
      </div>

      <div className="cv-grid2">
        <div className="cv-card">
          <div className="cv-h"><Calculator className="h-3 w-3" /> 本地确定性计算（金额 / 税率 / 百分比）</div>
          <div className="flex gap-2">
            <input
              className="cv-input cv-mono"
              placeholder="例如 (200000)/(0.55) 或 1000000*0.13-72000"
              value={expression}
              onChange={event => setExpression(event.target.value)}
              onKeyDown={event => {
                if (event.key === "Enter" && expression.trim()) {
                  onCalc(expression.trim(), calcLabel.trim())
                  setExpression("")
                  setCalcLabel("")
                }
              }}
            />
            <button
              className="cv-btn cv-btn-primary"
              disabled={!expression.trim()}
              onClick={() => { onCalc(expression.trim(), calcLabel.trim()); setExpression(""); setCalcLabel("") }}
            >
              验算
            </button>
          </div>
          <input
            className="cv-input mt-1.5"
            placeholder="这一步算什么？（可选，例如：盈亏平衡营业额）"
            value={calcLabel}
            onChange={event => setCalcLabel(event.target.value)}
          />
          <p className="mt-1.5 text-[10px] leading-relaxed text-muted-foreground">
            由本机 Rust 计算器验算，不经模型心算；结果会登记为「计算已验算」证据供全体专家引用。
          </p>
        </div>

        <div className="cv-card">
          <div className="flex items-center justify-between">
            <div className="cv-h mb-0"><Plus className="h-3 w-3" /> 补充资料</div>
            <button className="cv-btn cv-btn-ghost" onClick={() => setOpen(value => !value)}>
              {open ? "收起" : "展开"}
            </button>
          </div>
          {open ? (
            <div className="mt-2 space-y-1.5">
              <input className="cv-input" placeholder="资料名称（必填）" value={title} onChange={event => setTitle(event.target.value)} />
              <textarea
                className="cv-textarea"
                placeholder="资料内容或关键数据（会进入证据包）"
                value={content}
                onChange={event => setContent(event.target.value)}
              />
              <div className="flex gap-1.5">
                <input className="cv-input" placeholder="来源（谁提供/哪个系统）" value={source} onChange={event => setSource(event.target.value)} />
                <input className="cv-input" placeholder="资料日期 2026-10-01" value={date} onChange={event => setDate(event.target.value)} />
              </div>
              <input className="cv-input" placeholder="网址（可选，仅记录不抓取）" value={url} onChange={event => setUrl(event.target.value)} />
              <button
                className="cv-btn cv-btn-primary"
                disabled={!title.trim() || (!content.trim() && !url.trim())}
                onClick={() => {
                  onAdd({ title: title.trim(), content, source, source_date: date, url })
                  setTitle(""); setContent(""); setSource(""); setUrl(""); setDate("")
                  notify("已加入证据包（状态：用户自述 / 未核验）")
                }}
              >
                <Upload className="h-3 w-3" /> 加入证据包
              </button>
            </div>
          ) : (
            <p className="mt-1.5 text-[10.5px] leading-relaxed text-muted-foreground">
              粘贴客户资料、银行流水摘要、政策条款等。系统只登记内容与来源，不做任何自动改写；
              要不要新增证据由你决定，AI 只能提出核验请求。
            </p>
          )}
        </div>
      </div>

      {/* 外发预览：开始讨论前先看清将要交给免费模型的内容（V6.1 P1） */}
      <div className="cv-card">
        <div className="flex items-center justify-between">
          <div className="cv-h mb-0"><Send className="h-3 w-3" /> 外发预览（将要发送给免费模型的内容）</div>
          <button className="cv-btn cv-btn-ghost" onClick={loadPreview} disabled={previewing}>
            {previewing ? "生成中…" : preview ? "重新生成" : "生成预览"}
          </button>
        </div>
        {!preview ? (
          <p className="mt-1.5 text-[10.5px] leading-relaxed text-muted-foreground">
            讨论会把证据包文本发给 OpenRouter 免费模型。先生成预览，逐条看清摘录与脱敏情况再决定是否开始。
          </p>
        ) : (
          <div className="mt-2 space-y-2">
            <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[10px] text-muted-foreground">
              <span>服务商 {preview.provider}</span>
              <span>证据 {preview.evidence_count} 条</span>
              <span>外发 {preview.total_chars} 字符</span>
              <span>脱敏后 {preview.redacted_chars} 字符</span>
              {preview.redaction_notes.length > 0 && (
                <span style={{ color: "var(--destructive)" }}>已掩码：{preview.redaction_notes.join("、")}</span>
              )}
            </div>
            <p className="text-[10px] leading-relaxed text-muted-foreground">{preview.consent_hint}</p>
            <div className="max-h-64 overflow-auto rounded-lg border border-border/60">
              <table className="cv-table">
                <thead>
                  <tr>
                    <th style={{ width: 74 }}>编号</th>
                    <th>将要外发的摘录</th>
                    <th style={{ width: 96 }}>状态</th>
                  </tr>
                </thead>
                <tbody>
                  {preview.items.map(item => (
                    <tr key={item.id}>
                      <td className="cv-mono text-[10px]">{item.id.slice(0, 10)}</td>
                      <td>
                        <p className="text-[10.5px] leading-relaxed">{item.preview || "（无正文）"}</p>
                        <p className="mt-0.5 text-[9.5px] text-muted-foreground">
                          {item.chars} 字符
                          {item.source_date ? ` · 来源日期 ${item.source_date}` : ""}
                          {item.effective_date ? ` · 生效 ${item.effective_date}` : ""}
                          {item.applies_to ? ` · 适用 ${item.applies_to}` : ""}
                        </p>
                      </td>
                      <td><span className={STATUS_TONE[item.status] || ""}>{item.status_label}</span></td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>
        )}
      </div>

      <div className="cv-card">
        <div className="cv-h"><FileCheck2 className="h-3 w-3" /> 证据清单</div>
        {noEvidence ? (
          <p className="cv-sub cv-muted">
            本场还没有证据。这意味着所有结论都只能算假设与推论 —— 建议先补 1~2 条关键数据再讨论。
          </p>
        ) : (
          <table className="cv-table">
            <thead>
              <tr>
                <th style={{ width: 78 }}>编号</th>
                <th>内容 / 摘要</th>
                <th style={{ width: 92 }}>状态</th>
                <th style={{ width: 130 }}>来源</th>
                <th style={{ width: 96 }}>操作</th>
              </tr>
            </thead>
            <tbody>
              {bundle.evidence.map(item => (
                <tr key={item.id}>
                  <td className="cv-mono">{item.id}</td>
                  <td>
                    <p className="font-medium">{item.title}</p>
                    {item.content && <p className="mt-0.5 line-clamp-2 text-[10.5px] leading-relaxed text-muted-foreground">{item.content}</p>}
                    {item.limitations && <p className="mt-0.5 text-[9.5px] leading-relaxed text-muted-foreground/80">局限：{item.limitations}</p>}
                    {item.url && <p className="mt-0.5 text-[9.5px] text-muted-foreground/80">网址：{item.url}</p>}
                  </td>
                  <td>
                    <span className={`council-badge ${STATUS_TONE[item.status] || ""}`}>{STATUS_TEXT[item.status] || item.status}</span>
                  </td>
                  <td className="text-[10px] cv-muted">{item.source || "未标注"}<br />{item.source_date || ""}</td>
                  <td>
                    {item.status === "CALC_VERIFIED" ? (
                      <span className="text-[10px] text-muted-foreground">工具验算</span>
                    ) : markingId === item.id ? (
                      <div className="space-y-1">
                        <input className="cv-input" placeholder="核对说明" value={note} onChange={event => setNote(event.target.value)} />
                        <div className="flex gap-1">
                          <button
                            className="cv-btn cv-btn-primary"
                            onClick={() => { onMark(item.id, note); setMarkingId(null); setNote("") }}
                          >
                            确认
                          </button>
                          <button className="cv-btn cv-btn-ghost" onClick={() => setMarkingId(null)}>取消</button>
                        </div>
                      </div>
                    ) : (
                      <button className="cv-btn cv-btn-ghost" onClick={() => setMarkingId(item.id)}>
                        <ShieldQuestion className="h-3 w-3" /> 标记已核对
                      </button>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>
    </div>
  )
}

function countBy(bundle: Bundle, status: string): number {
  return bundle.evidence.filter(item => item.status === status).length
}

function StatusTile({ label, value }: { label: string; value: number }) {
  return (
    <div className="rounded-lg border border-border/60 bg-secondary/25 px-2 py-1">
      <p className="text-muted-foreground">{label}</p>
      <p className="cv-num text-[14px] font-semibold leading-tight">{value}</p>
    </div>
  )
}
