use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentHeartbeat {
    pub id: Uuid,
    pub name: String,
    pub version: String,
    pub platform: String,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub capabilities: Vec<ProbeKind>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentInfo {
    pub id: Uuid,
    pub name: String,
    pub version: String,
    pub platform: String,
    pub location: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
    pub capabilities: Vec<ProbeKind>,
    pub last_seen: DateTime<Utc>,
    pub online: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeKind {
    Ping,
    Traceroute,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateTaskRequest {
    pub agent_id: Uuid,
    pub target: String,
    pub kind: ProbeKind,
    #[serde(default)]
    pub options: ProbeOptions,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeOptions {
    #[serde(default = "default_count")]
    pub count: u8,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u8,
    #[serde(default = "default_hops")]
    pub max_hops: u8,
}

impl Default for ProbeOptions {
    fn default() -> Self {
        Self {
            count: default_count(),
            timeout_secs: default_timeout(),
            max_hops: default_hops(),
        }
    }
}

fn default_count() -> u8 {
    4
}
fn default_timeout() -> u8 {
    5
}
fn default_hops() -> u8 {
    30
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Pending,
    Running,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeTask {
    pub id: Uuid,
    pub agent_id: Uuid,
    pub target: String,
    pub kind: ProbeKind,
    pub options: ProbeOptions,
    pub status: TaskStatus,
    pub created_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    pub result: Option<ProbeResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeResult {
    pub success: bool,
    pub output: String,
    pub error: Option<String>,
    pub duration_ms: u64,
    #[serde(default)]
    pub ping: Option<PingStats>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PingStats {
    pub sent: u32,
    pub received: u32,
    pub loss_percent: f64,
    pub last_ms: Option<f64>,
    pub avg_ms: Option<f64>,
    pub best_ms: Option<f64>,
    pub worst_ms: Option<f64>,
    pub stddev_ms: Option<f64>,
    #[serde(default)]
    pub samples_ms: Vec<Option<f64>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskResultRequest {
    pub agent_id: Uuid,
    pub result: ProbeResult,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateMeshTestRequest {
    pub target: String,
    #[serde(default = "default_probe_kind")]
    pub kind: ProbeKind,
}

fn default_probe_kind() -> ProbeKind {
    ProbeKind::Ping
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeshTest {
    pub id: Uuid,
    pub target: String,
    pub kind: ProbeKind,
    pub created_at: DateTime<Utc>,
    pub tasks: Vec<ProbeTask>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiError {
    pub error: String,
}
