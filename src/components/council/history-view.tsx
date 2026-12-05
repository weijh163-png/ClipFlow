import { useCallback, useEffect, useState } from "react"
import {
  BookOpen, ChevronDown, ChevronRight, Loader2, ShieldAlert, ShieldCheck,
  History, RefreshCw, Info, Gavel,
} from "lucide-react"
import { api, type HistoryCase, type HistoryResult, type HistoryState } from "./api"

// ── 「历史抉择镜鉴」V6.2 前端视图 ───────────────────────────────
//
// 设计要点（对应口令 §2 / §4 / §6）：
// - **独立子区域**，不新增应用主入口；
// - 核验状态用**颜色 + 图标 + 文字**三重标识，不靠颜色单独承载信息；
// - 原文片段按**纯文本**渲染（React 默认转义），杜绝脚本注入；
// - 重点结论默认简洁，完整出处/原文/对照可展开；
// - 明确提示「历史类比不是现代事实验证」。

const VERIFY_META: Record<string, { label: string; tone: string; icon: typeof ShieldCheck; note: string }> = {
  VERIFIED: {
    label: "已核验原文",
    tone: "is-verified",
    icon: ShieldCheck,
    note: "已实际抓取来源页面并逐字比对命中，附可访问链接与片段哈希。",
  },
  PENDING: {
    label: "待核验",
    tone: "is-pending",
    icon: Info,
    note: "尚未完成原文核对，不能作为已证实史料引用。",
  },
  NOT_FOUND: {
    label: "未定位到原文",
    tone: "is-missing",
    icon: ShieldAlert,
    note: "候选地址未能定位到该引文，按规则保留为待核验，不生成貌似准确的引文与篇卷。",
  },
  DEGRADED: {
    label: "未完成原文核对",
    tone: "is-missing",
    icon: ShieldAlert,
    note: "本次未完成原文核对，以下内容为模型记忆提供的候选与启发，不得视为已核验历史案例。",
  },
}

type Props = {
  sessionId: string | null
  issueText?: string
  onToast?: (text: string, tone?: "info" | "error" | "ok") => void
}

export function HistoryLensView({ sessionId, issueText, onToast }: Props) {
  const [mode, setMode] = useState<"auto" | "on" | "off">("auto")
  const [state, setState] = useState<HistoryState | null>(null)
  const [cases, setCases] = useState<HistoryCase[]>([])
  const [result, setResult] = useState<HistoryResult | null>(null)
  const [busy, setBusy] = useState(false)
  const [expanded, setExpanded] = useState<Record<string, boolean>>({})
  const [reviewing, setReviewing] = useState(false)

  const notify = useCallback(
    (text: string, tone: "info" | "error" | "ok" = "info") => onToast?.(text, tone),
    [onToast],
  )

  const loadState = useCallback(async () => {
    if (!sessionId) return
    try {
      const s = await api.historyState(sessionId)
      setState(s)
      setMode((s.mode as "auto" | "on" | "off") || "auto")
    } catch (error) {
      notify(`读取历史镜鉴状态失败：${String(error)}`, "error")
    }
  }, [sessionId, notify])

  const loadCases = useCallback(async () => {
    if (!sessionId) return
    try {
      const r = await api.historyCases(sessionId)
      setCases(r.cases || [])
    } catch (error) {
      notify(`读取历史案例失败：${String(error)}`, "error")
    }
  }, [sessionId, notify])

  useEffect(() => {
    void loadState()
    void loadCases()
  }, [loadState, loadCases])

  const changeMode = async (next: "auto" | "on" | "off") => {
    if (!sessionId) return
    try {
      const s = await api.historySetMode(sessionId, next)
      setState(s)
      setMode(next)
      const label = next === "auto" ? "自动判定" : next === "on" ? "强制开启" : "强制关闭"
      notify(`历史镜鉴已切换为「${label}」`, "ok")
    } catch (error) {
      notify(`切换历史镜鉴模式失败：${String(error)}`, "error")
    }
  }

  const run = async () => {
    if (!sessionId) return
    const issue = (issueText || "").trim()
    if (!issue) {
      notify("当前会话还没有议题文本，无法进行历史镜鉴分析", "error")
      return
    }
    setBusy(true)
    try {
      const r = await api.historyRun(sessionId, issue)
      setResult(r)
      if (!r.enabled) {
        notify(`本次未启用历史镜鉴：${r.reason || "自动判定不适用"}`, "info")
      } else if (r.degraded) {
        notify("历史镜鉴已完成，但本次未完成原文核对 —— 已如实标记为未核验", "error")
      } else {
        notify(`历史镜鉴完成，共 ${r.cases?.length || 0} 个历史候选`, "ok")
      }
      await loadCases()
      await loadState()
    } catch (error) {
      notify(`历史镜鉴分析失败：${String(error)}`, "error")
    } finally {
      setBusy(false)
    }
  }

  const reverify = async (caseId: string) => {
    if (!sessionId) return
    setBusy(true)
    try {
      const r = await api.historyReverify(sessionId, caseId)
      notify(
        r.state === "VERIFIED"
          ? "已重新核验：逐字命中"
          : `已重新核验：${r.detail || r.state}`,
        r.state === "VERIFIED" ? "ok" : "error",
      )
      await loadCases()
    } catch (error) {
      notify(`重新核验失败：${String(error)}`, "error")
    } finally {
      setBusy(false)
    }
  }

  const toggle = (id: string) =>
    setExpanded((prev) => ({ ...prev, [id]: !prev[id] }))

  /** 委员会审查：证据核验官 → 监察官/质疑官 → 议长结论。 */
  const review = async () => {
    if (!sessionId) return
    const issue = (issueText || "").trim()
    if (!issue) {
      notify("当前会话还没有议题文本，无法审查历史案例", "error")
      return
    }
    setReviewing(true)
    try {
      const r = await api.historyReview(sessionId, issue)
      await loadCases()
      const flagged = (r.verdicts || []).filter(
        (v) => (v.verdict || "").toUpperCase() !== "PASS",
      ).length
      notify(
        `委员会已审查 ${r.reviewed || 0} 个历史案例，提出 ${flagged} 条异议`,
        flagged > 0 ? "info" : "ok",
      )
    } catch (error) {
      notify(`委员会审查失败：${String(error)}`, "error")
    } finally {
      setReviewing(false)
    }
  }

  const shown = result?.cases?.length ? result.cases : cases
  const enabled = result?.enabled ?? true

  return (
    <section className="council-history">
      <header className="council-history-head">
        <div className="council-history-title">
          <History size={16} />
          <strong>历史抉择镜鉴</strong>
          <span className="council-history-sub">
            从《史记》《资治通鉴》中寻找结构性类比
          </span>
        </div>
        <div className="council-history-modes" role="group" aria-label="历史镜鉴模式">
          {([
            ["auto", "自动"],
            ["on", "开启"],
            ["off", "关闭"],
          ] as const).map(([value, label]) => (
            <button
              key={value}
              type="button"
              className={`council-history-mode ${mode === value ? "is-active" : ""}`}
              onClick={() => void changeMode(value)}
              aria-pressed={mode === value}
            >
              {label}
            </button>
          ))}
        </div>
        <button
          type="button"
          className="council-history-run"
          onClick={() => void run()}
          disabled={busy || !sessionId}
        >
          {busy ? <Loader2 size={14} className="spin" /> : <BookOpen size={14} />}
          {busy ? "分析中…" : "运行历史镜鉴"}
        </button>
        <button
          type="button"
          className="council-history-review"
          onClick={() => void review()}
          disabled={reviewing || busy || !sessionId || shown.length === 0}
          title="证据核验官独立检查引用 → 监察官/质疑官定向质疑 → 议长结论"
        >
          {reviewing ? <Loader2 size={14} className="spin" /> : <Gavel size={14} />}
          {reviewing ? "审查中…" : "委员会审查"}
        </button>
      </header>

      {state?.last_decision?.reason && (
        <p className="council-history-reason">
          <Info size={13} />
          <span>
            自动判定：{state.last_decision.enabled ? "适用" : "不适用"} —{" "}
            {state.last_decision.reason}
          </span>
        </p>
      )}

      {result && !result.enabled && (
        <p className="council-history-note">
          本次议题未启用历史镜鉴。历史视角只对人生选择、职业变动、创业合伙、
          权衡进退、领导用人、竞争谈判、组织治理类议题有价值；
          财务对账、Excel 故障、纯代码调试类议题默认不启用。
          你可以手动切到「开启」强制运行。
        </p>
      )}

      {result?.degraded && (
        <p className="council-history-note is-warning">
          <ShieldAlert size={13} />
          <span>{result.degraded_reason}</span>
        </p>
      )}

      <p className="council-history-disclaimer">
        历史类比<strong>不是</strong>现代事实验证。它提供的是规律、盲点与风险提醒，
        不改变任何现代证据的核验状态；出现冲突时以现代证据为准，最终由你审批。
      </p>

      {shown.length === 0 ? (
        <p className="council-history-empty">
          还没有历史案例。点击「运行历史镜鉴」后，系统会先提炼决策内核，
          再提出 2—4 个候选，并<strong>实际抓取原文逐字核对</strong>；
          相关性不足时会如实报告「无足够匹配案例」，不会凑数。
        </p>
      ) : (
        <ul className="council-history-list">
          {shown.map((c) => {
            const meta = VERIFY_META[c.quote_verification_state] || VERIFY_META.PENDING
            const Icon = meta.icon
            const open = !!expanded[c.case_id]
            return (
              <li key={c.case_id} className="council-history-card">
                <div className="council-history-card-head">
                  <button
                    type="button"
                    className="council-history-toggle"
                    onClick={() => toggle(c.case_id)}
                    aria-expanded={open}
                  >
                    {open ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
                    <span className="council-history-card-title">{c.title || "（未命名案例）"}</span>
                  </button>
                  <span className={`council-history-verify ${meta.tone}`}>
                    <Icon size={13} />
                    {meta.label}
                  </span>
                </div>

                {c.canon_scope && (
                  <span
                    className={`council-badge ${c.canon_scope === "shiji_tongjian" ? "border-sky-200 bg-sky-50 text-sky-800" : "border-stone-200 bg-stone-50 text-stone-600"}`}
                    title={c.canon_scope === "shiji_tongjian"
                      ? "来源指向《史记》或《资治通鉴》，但原文尚未逐字核验，不得当作已核验史料"
                      : "来自两书以外的其他史书，只能作为独立扩展候选，不得说成《史记》《资治通鉴》的内容"}
                  >
                    {c.canon_scope === "shiji_tongjian" ? "两书史料候选" : "扩展候选（非两书）"}
                  </span>
                )}

                <div className="council-history-card-meta">
                  <span>{c.work_title || "作品未定位"}</span>
                  <span>·</span>
                  <span>{c.volume_or_chapter || "篇卷待定位"}</span>
                  {c.characters && (
                    <>
                      <span>·</span>
                      <span>{c.characters}</span>
                    </>
                  )}
                  {c.event_period && (
                    <>
                      <span>·</span>
                      <span>{c.event_period}</span>
                    </>
                  )}
                </div>

                {open ? (
                  <div className="council-history-card-body">
                    <p className="council-history-verify-note">{meta.note}</p>

                    {c.exact_quote && (
                      <section className="history-block is-source">
                        <h5>原文引句</h5>
                        <blockquote>{c.exact_quote}</blockquote>
                      </section>
                    )}

                    {c.source_url && (
                      <section className="history-block">
                        <h5>出处与定位</h5>
                        <ul className="history-meta-list">
                          {c.source_url && (
                            <li>
                              <span className="history-meta-key">来源</span>
                              <a href={c.source_url} target="_blank" rel="noreferrer noopener">
                                {c.source_url}
                              </a>
                            </li>
                          )}
                          {c.quote_location && (
                            <li>
                              <span className="history-meta-key">章节定位</span>
                              <span>{c.quote_location}</span>
                            </li>
                          )}
                          {c.retrieval_time && (
                            <li>
                              <span className="history-meta-key">访问时间</span>
                              <span>{c.retrieval_time}</span>
                            </li>
                          )}
                          {c.edition_note && (
                            <li>
                              <span className="history-meta-key">底本说明</span>
                              <span>{c.edition_note}</span>
                            </li>
                          )}
                        </ul>
                      </section>
                    )}

                    {c.historical_context && (
                      <section className="history-block is-source">
                        <h5>当时处境</h5>
                        <p>{c.historical_context}</p>
                      </section>
                    )}

                    {c.information_available_at_decision_time && (
                      <section className="history-block is-source">
                        <h5>决策当时可知的信息</h5>
                        <p>{c.information_available_at_decision_time}</p>
                      </section>
                    )}

                    {c.actual_choice && (
                      <section className="history-block is-interpretation">
                        <h5>实际选择</h5>
                        <p>{c.actual_choice}</p>
                      </section>
                    )}

                    {c.observed_outcome && (
                      <section className="history-block is-source">
                        <h5>后续结果</h5>
                        <p>{c.observed_outcome}</p>
                      </section>
                    )}

                    {c.mechanism_similarity && (
                      <section className="history-block is-interpretation">
                        <h5>相似机制（推论）</h5>
                        <p>{c.mechanism_similarity}</p>
                      </section>
                    )}

                    {c.material_differences && (
                      <section className="history-block is-interpretation">
                        <h5>关键差异</h5>
                        <p>{c.material_differences}</p>
                      </section>
                    )}

                    {c.alternative_counterfactuals && (
                      <section className="history-block is-counterfactual">
                        <h5>反事实设想（历史未发生）</h5>
                        <p>{c.alternative_counterfactuals}</p>
                      </section>
                    )}

                    {c.transferable_lessons && (
                      <section className="history-block is-interpretation">
                        <h5>可迁移启发</h5>
                        <p>{c.transferable_lessons}</p>
                      </section>
                    )}

                    {c.warnings && (
                      <section className="history-block is-advice">
                        <h5>风险与不可套用之处</h5>
                        <p>{c.warnings}</p>
                      </section>
                    )}

                    {c.confidence_notes && (
                      <section className="history-block">
                        <h5>把握说明</h5>
                        <p>{c.confidence_notes}</p>
                      </section>
                    )}

                    {(c.conflict_note || c._conflict_note) && (
                      <section className="history-block is-warning">
                        <h5>两来源冲突</h5>
                        <p>{c.conflict_note || c._conflict_note}</p>
                      </section>
                    )}

                    {c.review_note && (
                      <section className="history-block is-review">
                        <h5>委员会审查</h5>
                        <p>{c.review_note}</p>
                      </section>
                    )}

                    <div className="council-history-card-actions">
                      <button
                        type="button"
                        className="council-history-reverify"
                        onClick={() => void reverify(c.case_id)}
                        disabled={busy}
                      >
                        <RefreshCw size={13} />
                        重新核验原文
                      </button>
                    </div>
                  </div>
                ) : (
                  <p className="council-history-card-brief">
                    {c.transferable_lessons || c.mechanism_similarity || "展开查看原文出处与古今差异"}
                  </p>
                )}
              </li>
            )
          })}
        </ul>
      )}
    </section>
  )
}
