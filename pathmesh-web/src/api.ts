import type { Agent, MeshTest, ProbeKind, ProbeTask } from './types'

async function request<T>(path: string, token: string, init?: RequestInit): Promise<T> {
  const response = await fetch(`/api/v1${path}`, {
    ...init,
    headers: {
      Authorization: `Bearer ${token}`,
      'Content-Type': 'application/json',
      ...init?.headers,
    },
  })
  if (!response.ok) {
    const body = await response.json().catch(() => ({ error: response.statusText }))
    throw new Error(body.error || `HTTP ${response.status}`)
  }
  return response.json() as Promise<T>
}

export const api = {
  agents: (token: string) => request<Agent[]>('/agents', token),
  tasks: (token: string) => request<ProbeTask[]>('/tasks?limit=50', token),
  task: (token: string, id: string) => request<ProbeTask>(`/tasks/${id}`, token),
  createTask: (token: string, data: { agent_id: string; target: string; kind: ProbeKind }) =>
    request<ProbeTask>('/tasks', token, {
      method: 'POST',
      body: JSON.stringify({ ...data, options: { count: 4, timeout_secs: 5, max_hops: 30 } }),
    }),
  meshTests: (token: string) => request<MeshTest[]>('/mesh-tests?limit=20', token),
  meshTest: (token: string, id: string) => request<MeshTest>(`/mesh-tests/${id}`, token),
  createMeshTest: (token: string, target: string, kind: ProbeKind) =>
    request<MeshTest>('/mesh-tests', token, {
      method: 'POST',
      body: JSON.stringify({ target, kind }),
    }),
}
