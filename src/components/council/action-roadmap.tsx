import { useMemo, useState } from "react"
import { ArrowRight, GitBranch, ListChecks } from "lucide-react"

type NodeType = "action" | "decision" | "continue" | "pause" | "adjust" | "stop"
type RoadNode = {
  id: string; title: string; type: NodeType; action: string; prerequisite: string
  outcome: string; checkpoint: string; risk: string; stopCondition: string; evidence: string
  sourceMessageIds: string[]
}
type RoadEdge = { from: string; to: string; condition: string }

const TYPES: Record<NodeType, string> = {
  action: "行动", decision: "判断", continue: "继续", pause: "暂停", adjust: "调整", stop: "终止",
}
const validType = (value: unknown): NodeType =>
  typeof value === "string" && value in TYPES ? value as NodeType : "action"
const clean = (value: unknown): string => typeof value === "string" ? value.trim() : ""

export function roadmapFromReport(payload: any): { nodes: RoadNode[]; edges: RoadEdge[]; source: "structured" | "steps" } {
  const source = payload?.action_flow || payload?.recommendation?.action_flow
  if (Array.isArray(source?.nodes)) {
    const nodes: RoadNode[] = []
    const ids = new Set<string>()
    for (const raw of source.nodes.slice(0, 18)) {
      const id = clean(raw?.id)
      const title = clean(raw?.title)
      if (!id || !title || ids.has(id)) continue
      ids.add(id)
      nodes.push({
        id, title, type: validType(raw.type), action: clean(raw.action),
        prerequisite: clean(raw.prerequisite), outcome: clean(raw.outcome),
        checkpoint: clean(raw.checkpoint), risk: clean(raw.risk),
        stopCondition: clean(raw.stop_condition), evidence: clean(raw.evidence),
        sourceMessageIds: Array.isArray(raw.source_message_ids) ? raw.source_message_ids.filter((id: unknown) => typeof id === "string" && id.trim()) : [],
      })
    }
    if (nodes.length > 0) {
      const order = new Map(nodes.map((node, index) => [node.id, index]))
      const edges: RoadEdge[] = Array.isArray(source.edges) ? source.edges.slice(0, 30)
        .filter((edge: any) => typeof edge?.from === "string" && typeof edge?.to === "string" && edge.from !== edge.to
          && (order.get(edge.from) ?? -1) >= 0 && (order.get(edge.to) ?? -1) >= 0)
        .map((edge: any) => ({ from: edge.from, to: edge.to, condition: clean(edge.condition) })) : []
      return { nodes, edges, source: "structured" }
    }
  }
  const steps: any[] = Array.isArray(payload?.recommendation?.steps) ? payload.recommendation.steps : []
  const nodes: RoadNode[] = steps.slice(0, 18).filter(step => clean(step?.action)).map((step, index) => ({
    id: `step-${index + 1}`, title: clean(step.title) || clean(step.action), type: "action",
    action: clean(step.action), prerequisite: clean(step.prerequisite), outcome: clean(step.outcome),
    checkpoint: clean(step.checkpoint), risk: clean(step.risk), stopCondition: clean(step.stop_condition),
    evidence: clean(step.evidence), sourceMessageIds: [],
  }))
  return { nodes, edges: nodes.slice(1).map((node, index) => ({ from: nodes[index].id, to: node.id, condition: "" })), source: "steps" }
}

export function ActionRoadmap({ payload, onTraceMessage }: { payload: any; onTraceMessage?: (messageId: string) => void }) {
  const graph = useMemo(() => roadmapFromReport(payload), [payload])
  const [selectedId, setSelectedId] = useState("")
  const selected = graph.nodes.find(node => node.id === selectedId) || graph.nodes[0]
  if (!selected) return null

  const depths = new Map(graph.nodes.map((node, index) => [node.id, graph.source === "steps" ? index : 0]))
  if (graph.source === "structured") {
    const order = new Map(graph.nodes.map((node, index) => [node.id, index]))
    for (const edge of graph.edges) if ((order.get(edge.to) || 0) > (order.get(edge.from) || 0)) {
      depths.set(edge.to, Math.max(depths.get(edge.to) || 0, (depths.get(edge.from) || 0) + 1))
    }
  }
  const rows = new Map<number, number>()
  const positions = new Map(graph.nodes.map(node => {
    const depth = depths.get(node.id) || 0
    const row = rows.get(depth) || 0
    rows.set(depth, row + 1)
    return [node.id, { x: 24 + depth * 238, y: 24 + row * 116 }] as const
  }))
  const width = Math.max(250, 24 + (Math.max(...depths.values()) + 1) * 238)
  const height = Math.max(130, 24 + Math.max(...rows.values()) * 116)

  return <section className="cv-roadmap" aria-label="行动路线图">
    <div className="cv-roadmap-head"><div><span><GitBranch size={15} /> 行动路线图</span><p>根据本版报告生成。点击节点查看怎么做；图中步骤尚未代表现实执行完成。</p></div>
      <span className="cv-roadmap-count">{graph.nodes.length} 个节点</span></div>
    <div className="cv-roadmap-canvas-scroll"><div className="cv-roadmap-canvas" style={{ width, height }}>
      <svg width={width} height={height} aria-hidden="true"><defs><marker id="cv-road-arrow" markerWidth="7" markerHeight="7" refX="6" refY="3.5" orient="auto"><path d="M0 0 L7 3.5 L0 7" fill="none" stroke="currentColor" /></marker></defs>
        {graph.edges.map((edge, index) => {
          const from = positions.get(edge.from), to = positions.get(edge.to)
          if (!from || !to) return null
          const x1 = from.x + 196, y1 = from.y + 38, x2 = to.x - 7, y2 = to.y + 38
          const backward = x2 <= x1
          const bend = backward ? Math.max(y1, y2) + 42 : y1
          const path = backward
            ? `M${x1} ${y1} C${x1 + 30} ${bend}, ${x2 - 30} ${bend}, ${x2} ${y2}`
            : `M${x1} ${y1} C${x1 + 18} ${y1}, ${x2 - 18} ${y2}, ${x2} ${y2}`
          return <g className={backward ? "is-return" : ""} key={`${edge.from}-${edge.to}-${index}`}><path d={path} markerEnd="url(#cv-road-arrow)" />
            {edge.condition && <text x={(x1 + x2) / 2} y={(y1 + y2) / 2 - 7} textAnchor="middle">{edge.condition.slice(0, 10)}</text>}</g>
        })}
      </svg>
      {graph.nodes.map((node, index) => {
        const pos = positions.get(node.id)!
        return <button key={node.id} className={`cv-roadmap-node is-${node.type} ${selected.id === node.id ? "is-active" : ""}`}
          style={{ left: pos.x, top: pos.y }} onClick={() => setSelectedId(node.id)} aria-pressed={selected.id === node.id}>
          <span>{String(index + 1).padStart(2, "0")} · {TYPES[node.type]}</span><strong>{node.title}</strong>
        </button>
      })}
    </div></div>
    <div className="cv-roadmap-detail"><div><p className="cv-eyebrow">所选节点 · {TYPES[selected.type]}</p><h3>{selected.title}</h3></div>
      <Detail label="具体怎么做" value={selected.action} />
      <div className="cv-roadmap-detail-grid"><Detail label="前置条件" value={selected.prerequisite} /><Detail label="预期成果" value={selected.outcome} />
        <Detail label="完成标准" value={selected.checkpoint} /><Detail label="主要风险" value={selected.risk} />
        <Detail label="暂停或停止条件" value={selected.stopCondition} /><Detail label="关联证据" value={selected.evidence} /></div>
      {selected.sourceMessageIds.length > 0 && <div className="cv-roadmap-sources"><span>结论来自</span>{selected.sourceMessageIds.map((messageId, index) =>
        <button key={messageId} onClick={() => onTraceMessage?.(messageId)}>发言 {index + 1}</button>)}</div>}
      {graph.edges.filter(edge => edge.from === selected.id).map((edge, index) => <p className="cv-roadmap-next" key={index}>
        <ArrowRight size={13} /> {edge.condition ? `${edge.condition}：` : "完成后："}{graph.nodes.find(node => node.id === edge.to)?.title}
      </p>)}
      <p className="cv-roadmap-note"><ListChecks size={13} /> 未写明的条件保持空缺，不推断为已完成或已核实。</p>
    </div>
  </section>
}

function Detail({ label, value }: { label: string; value: string }) {
  return <div className="cv-roadmap-field"><span>{label}</span><p>{value || "本版报告未注明"}</p></div>
}
