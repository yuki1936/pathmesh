export type ProbeKind = 'ping' | 'traceroute'
export type TaskStatus = 'pending' | 'running' | 'completed' | 'failed'

export interface Agent {
  id: string
  name: string
  version: string
  platform: string
  location?: string
  provider?: string
  capabilities: ProbeKind[]
  last_seen: string
  online: boolean
}

export interface ProbeResult {
  success: boolean
  output: string
  error?: string
  duration_ms: number
  ping?: PingStats
}

export interface PingStats {
  sent: number
  received: number
  loss_percent: number
  last_ms?: number
  avg_ms?: number
  best_ms?: number
  worst_ms?: number
  stddev_ms?: number
  samples_ms: Array<number | null>
}

export interface ProbeTask {
  id: string
  agent_id: string
  target: string
  kind: ProbeKind
  options: { count: number; timeout_secs: number; max_hops: number }
  status: TaskStatus
  created_at: string
  started_at?: string
  finished_at?: string
  result?: ProbeResult
}

export interface MeshTest {
  id: string
  target: string
  kind: ProbeKind
  created_at: string
  tasks: ProbeTask[]
}
