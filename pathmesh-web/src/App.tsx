import { useCallback, useEffect, useMemo, useState, type FormEvent } from 'react'
import {
  Activity, Check, ChevronDown, ChevronRight, CircleAlert, Clock3, Copy, Globe2,
  History, KeyRound, LoaderCircle, Network, Play, RefreshCw, Route, Settings,
  TerminalSquare, X,
} from 'lucide-react'
import { api } from './api'
import type { Agent, MeshTest, PingStats, ProbeKind, ProbeTask } from './types'

type RouteState = { agentId: string; task: ProbeTask }

function App() {
  const [token, setToken] = useState(() => localStorage.getItem('pathmesh-token') ?? '')
  const [tokenDraft, setTokenDraft] = useState(token)
  const [target, setTarget] = useState(() => new URLSearchParams(location.search).get('target') ?? '223.5.5.5')
  const [kind, setKind] = useState<ProbeKind>('ping')
  const [agents, setAgents] = useState<Agent[]>([])
  const [history, setHistory] = useState<MeshTest[]>([])
  const [test, setTest] = useState<MeshTest | null>(null)
  const [routeState, setRouteState] = useState<RouteState | null>(null)
  const [settingsOpen, setSettingsOpen] = useState(!token)
  const [historyOpen, setHistoryOpen] = useState(false)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState('')
  const [copied, setCopied] = useState(false)

  const loadOverview = useCallback(async () => {
    if (!token) return
    try {
      const [agentData, testData] = await Promise.all([api.agents(token), api.meshTests(token)])
      setAgents(agentData)
      setHistory(testData)
      setError('')
    } catch (reason) {
      setError(messageOf(reason))
    }
  }, [token])

  useEffect(() => {
    const initial = window.setTimeout(() => void loadOverview(), 0)
    return () => window.clearTimeout(initial)
  }, [loadOverview])

  useEffect(() => {
    if (!test) return
    const pending = test.tasks.some((task) => task.status === 'pending' || task.status === 'running')
    if (!pending) return
    const timer = window.setInterval(async () => {
      try {
        setTest(await api.meshTest(token, test.id))
      } catch (reason) {
        setError(messageOf(reason))
      }
    }, 2000)
    return () => window.clearInterval(timer)
  }, [test, token])

  useEffect(() => {
    if (!routeState || !['pending', 'running'].includes(routeState.task.status)) return
    const timer = window.setInterval(async () => {
      try {
        const task = await api.task(token, routeState.task.id)
        setRouteState((current) => current ? { ...current, task } : null)
      } catch (reason) {
        setError(messageOf(reason))
      }
    }, 2000)
    return () => window.clearInterval(timer)
  }, [routeState, token])

  const agentMap = useMemo(() => new Map(agents.map((agent) => [agent.id, agent])), [agents])
  const onlineCount = agents.filter((agent) => agent.online).length
  const completeCount = test?.tasks.filter((task) => ['completed', 'failed'].includes(task.status)).length ?? 0
  const avgLatency = useMemo(() => {
    const values = test?.tasks.flatMap((task) => task.result?.ping?.avg_ms ?? []) ?? []
    return values.length ? values.reduce((sum, value) => sum + value, 0) / values.length : null
  }, [test])

  async function startTest(event: FormEvent) {
    event.preventDefault()
    const query = target.trim()
    if (!query) return
    setLoading(true)
    setRouteState(null)
    try {
      const created = await api.createMeshTest(token, query, kind)
      setTest(created)
      setHistory((current) => [created, ...current.filter((item) => item.id !== created.id)])
      window.history.replaceState(null, '', `?target=${encodeURIComponent(query)}`)
      setError('')
    } catch (reason) {
      setError(messageOf(reason))
    } finally {
      setLoading(false)
    }
  }

  async function openRoute(agentId: string) {
    if (routeState?.agentId === agentId) {
      setRouteState(null)
      return
    }
    try {
      const task = await api.createTask(token, { agent_id: agentId, target: test!.target, kind: 'traceroute' })
      setRouteState({ agentId, task })
    } catch (reason) {
      setError(messageOf(reason))
    }
  }

  function openHistory(item: MeshTest) {
    setTest(item)
    setTarget(item.target)
    setKind(item.kind)
    setHistoryOpen(false)
    setRouteState(null)
    window.history.replaceState(null, '', `?target=${encodeURIComponent(item.target)}`)
  }

  function saveToken(event: FormEvent) {
    event.preventDefault()
    const next = tokenDraft.trim()
    localStorage.setItem('pathmesh-token', next)
    setToken(next)
    setSettingsOpen(false)
  }

  async function copyLink() {
    await navigator.clipboard.writeText(location.href)
    setCopied(true)
    window.setTimeout(() => setCopied(false), 1200)
  }

  return (
    <div className="mesh-app">
      <header className="mesh-header">
        <div className="mesh-header-inner">
          <div className="mesh-brand"><span><Network size={19} /></span><b>PathMesh</b><small>Distributed Network Observatory</small></div>
          <div className="header-actions">
            <span className="agent-health"><i />{onlineCount} / {agents.length} 节点在线</span>
            <button className="icon-btn" title="连接设置" onClick={() => setSettingsOpen(true)}><Settings size={18} /></button>
          </div>
        </div>
      </header>

      <main className="mesh-main">
        <section className="query-section">
          <div className="query-heading">
            <div><h1>从全球节点测试网络路径</h1><p>输入 IP 地址或域名，所有在线探针将同时执行测试。</p></div>
            <div className="history-wrap">
              <button className="button secondary" onClick={() => setHistoryOpen((value) => !value)}><History size={15} />历史记录<ChevronDown size={14} /></button>
              {historyOpen && <div className="history-menu">{history.length ? history.map((item) => <button key={item.id} onClick={() => openHistory(item)}><span>{item.target}</span><small>{item.kind === 'ping' ? 'PING' : 'TRACE'} · {formatDate(item.created_at)}</small></button>) : <div className="history-empty">暂无查询记录</div>}</div>}
            </div>
          </div>

          <form className="query-bar" onSubmit={startTest}>
            <div className="probe-tabs"><button type="button" className={kind === 'ping' ? 'active' : ''} onClick={() => setKind('ping')}><Activity size={15} />Ping</button><button type="button" className={kind === 'traceroute' ? 'active' : ''} onClick={() => setKind('traceroute')}><Route size={15} />Traceroute</button></div>
            <label className="target-input"><Globe2 size={18} /><input value={target} onChange={(event) => setTarget(event.target.value)} placeholder="IP 地址或域名" aria-label="目标地址" required /></label>
            <button className="button primary run-button" disabled={loading || onlineCount === 0}>{loading ? <LoaderCircle className="spin" size={17} /> : <Play size={16} fill="currentColor" />}开始测试</button>
          </form>
          {error && <div className="mesh-alert"><CircleAlert size={15} /><span>{error}</span><button onClick={() => setSettingsOpen(true)}>检查连接</button></div>}
        </section>

        {!test ? <section className="ready-state"><div className="radar"><span /><span /><Network size={28} /></div><h2>等待测试目标</h2><p>{onlineCount ? `${onlineCount} 个探针已就绪` : '当前没有在线探针'}</p></section> : <>
          <section className="target-summary">
            <div className="target-title"><span className="target-icon"><Globe2 size={20} /></span><div><small>正在观测</small><h2>{test.target}</h2></div></div>
            <div className="summary-stats"><div><small>探针</small><b>{completeCount} / {test.tasks.length}</b></div><div><small>平均延迟</small><b>{avgLatency === null ? '—' : `${avgLatency.toFixed(1)} ms`}</b></div><div><small>开始时间</small><b>{formatTime(test.created_at)}</b></div></div>
            <button className="icon-btn" title="复制结果链接" onClick={() => void copyLink()}>{copied ? <Check size={17} /> : <Copy size={17} />}</button>
          </section>

          <section className="results-panel">
            <div className="results-head"><div><h2>{test.kind === 'ping' ? 'Ping 结果' : '路由追踪结果'}</h2><p>{completeCount < test.tasks.length ? `正在等待 ${test.tasks.length - completeCount} 个节点返回` : '所有在线节点均已返回'}</p></div><button className="icon-btn" title="刷新" onClick={() => void api.meshTest(token, test.id).then(setTest)}><RefreshCw size={16} /></button></div>
            {test.kind === 'ping' ? <PingTable test={test} agentMap={agentMap} routeState={routeState} onRoute={openRoute} /> : <TraceTable test={test} agentMap={agentMap} />}
          </section>
          <footer className="evidence"><Clock3 size={13} />测试 ID {test.id} · {new Date(test.created_at).toISOString()}</footer>
        </>}
      </main>

      {settingsOpen && <div className="overlay centered"><form className="dialog" onSubmit={saveToken}><div className="dialog-icon"><KeyRound size={20} /></div><h2>连接主服务器</h2><p>输入管理员 Token 以读取节点并发起多点测试。</p><label>管理员 Token<input type="password" value={tokenDraft} onChange={(event) => setTokenDraft(event.target.value)} placeholder="PATHMESH_ADMIN_TOKEN" autoFocus required /></label><div className="dialog-actions">{token && <button type="button" className="button secondary" onClick={() => setSettingsOpen(false)}>取消</button>}<button className="button primary">保存并连接</button></div></form></div>}
    </div>
  )
}

function PingTable({ test, agentMap, routeState, onRoute }: { test: MeshTest; agentMap: Map<string, Agent>; routeState: RouteState | null; onRoute: (agentId: string) => void }) {
  return <div className="mesh-table-wrap"><table className="mesh-table"><thead><tr><th>地区 / GEO</th><th>ISP / 节点</th><th>丢包</th><th>发送</th><th>最近</th><th>平均</th><th>最佳</th><th>最差</th><th>抖动</th><th>MTR</th><th>延迟样本</th></tr></thead><tbody>{test.tasks.map((task) => {
    const agent = agentMap.get(task.agent_id)
    const stats = task.result?.ping
    const expanded = routeState?.agentId === task.agent_id
    return <FragmentRow key={task.id} task={task} agent={agent} stats={stats} expanded={expanded} routeTask={expanded ? routeState.task : null} onRoute={() => onRoute(task.agent_id)} />
  })}</tbody></table></div>
}

function FragmentRow({ task, agent, stats, expanded, routeTask, onRoute }: { task: ProbeTask; agent?: Agent; stats?: PingStats; expanded: boolean; routeTask: ProbeTask | null; onRoute: () => void }) {
  return <>
    <tr className="result-row"><td><div className="geo-cell"><span><Globe2 size={14} /></span><div><b>{agent?.location || 'Unknown'}</b><small>{agent?.platform || '—'}</small></div></div></td><td><div className="isp-cell"><b>{agent?.provider || agent?.name || 'Unknown'}</b><small>{agent?.name || task.agent_id.slice(0, 8)}</small></div></td><MetricCell value={stats ? `${stats.loss_percent.toFixed(1)}%` : undefined} tone={stats && stats.loss_percent > 0 ? 'bad' : 'good'} task={task} /><MetricCell value={stats ? String(stats.sent) : undefined} task={task} /><MetricCell value={ms(stats?.last_ms)} task={task} /><MetricCell value={ms(stats?.avg_ms)} tone={latencyTone(stats?.avg_ms)} task={task} /><MetricCell value={ms(stats?.best_ms)} task={task} /><MetricCell value={ms(stats?.worst_ms)} task={task} /><MetricCell value={ms(stats?.stddev_ms)} task={task} /><td><button className={expanded ? 'mtr-button active' : 'mtr-button'} onClick={onRoute}>{expanded ? <ChevronDown size={13} /> : <ChevronRight size={13} />}MTR</button></td><td><Sparkline stats={stats} pending={!stats && !['failed', 'completed'].includes(task.status)} /></td></tr>
    {expanded && <tr className="route-detail"><td colSpan={11}><div className="route-output"><div><TerminalSquare size={15} /><b>{agent?.location || agent?.name} → {task.target}</b><span>{routeTask ? statusLabel(routeTask) : '准备中'}</span><button className="icon-btn" title="关闭" onClick={onRoute}><X size={15} /></button></div><pre>{routeTask?.result?.output || routeTask?.result?.error || '路由追踪正在执行…'}</pre></div></td></tr>}
  </>
}

function TraceTable({ test, agentMap }: { test: MeshTest; agentMap: Map<string, Agent> }) {
  return <div className="trace-list">{test.tasks.map((task) => { const agent = agentMap.get(task.agent_id); return <article key={task.id}><header><div className="geo-cell"><span><Route size={14} /></span><div><b>{agent?.location || 'Unknown'}</b><small>{agent?.provider || agent?.name}</small></div></div><span className={`task-state ${task.status}`}>{statusLabel(task)}</span></header><pre>{task.result?.output || task.result?.error || '等待节点返回路由…'}</pre></article> })}</div>
}

function MetricCell({ value, tone, task }: { value?: string; tone?: string; task: ProbeTask }) {
  if (value !== undefined) return <td><span className={tone ? `metric-value ${tone}` : 'metric-value'}>{value}</span></td>
  return <td><span className={`row-status ${task.status}`}>{task.status === 'failed' ? '失败' : '…'}</span></td>
}

function Sparkline({ stats, pending }: { stats?: PingStats; pending: boolean }) {
  if (!stats) return <div className="sparkline empty">{pending ? <LoaderCircle className="spin" size={13} /> : '—'}</div>
  const max = Math.max(...stats.samples_ms.map((value) => value ?? 0), 1)
  return <div className="sparkline" title={stats.samples_ms.map((value) => value === null ? 'timeout' : `${value} ms`).join(', ')}>{stats.samples_ms.map((value, index) => <i key={index} className={value === null ? 'lost' : latencyTone(value)} style={{ height: value === null ? '100%' : `${Math.max(18, value / max * 100)}%` }} />)}</div>
}

function latencyTone(value?: number) { if (value === undefined) return ''; if (value < 80) return 'good'; if (value < 180) return 'warn'; return 'bad' }
function ms(value?: number) { return value === undefined ? '—' : `${value.toFixed(1)}` }
function statusLabel(task: ProbeTask) { return ({ pending: '等待中', running: '执行中', completed: '已完成', failed: '失败' } as const)[task.status] }
function messageOf(reason: unknown) { return reason instanceof Error ? reason.message : '请求失败' }
function formatTime(value: string) { return new Intl.DateTimeFormat('zh-CN', { hour: '2-digit', minute: '2-digit', second: '2-digit' }).format(new Date(value)) }
function formatDate(value: string) { return new Intl.DateTimeFormat('zh-CN', { month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' }).format(new Date(value)) }

export default App
