use std::{collections::HashMap, path::PathBuf, sync::Arc};

use anyhow::Context;
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::Utc;
use clap::Parser;
use pathmesh_protocol::{
    AgentHeartbeat, AgentInfo, ApiError, CreateMeshTestRequest, CreateTaskRequest, MeshTest,
    ProbeKind, ProbeOptions, ProbeTask, TaskResultRequest, TaskStatus,
};
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, RwLock};
use tower_http::{
    cors::{Any, CorsLayer},
    services::{ServeDir, ServeFile},
    trace::TraceLayer,
};
use tracing::{info, warn};
use uuid::Uuid;

#[derive(Debug, Parser)]
#[command(name = "pathmesh-server", about = "PathMesh control plane")]
struct Config {
    #[arg(long, env = "PATHMESH_BIND", default_value = "0.0.0.0:8080")]
    bind: String,
    #[arg(long, env = "PATHMESH_AGENT_TOKEN", default_value = "pathmesh-agent")]
    agent_token: String,
    #[arg(long, env = "PATHMESH_ADMIN_TOKEN", default_value = "pathmesh-admin")]
    admin_token: String,
    #[arg(long, env = "PATHMESH_DATA", default_value = "data/pathmesh.json")]
    data: PathBuf,
    #[arg(long, env = "PATHMESH_WEB", default_value = "pathmesh-web/dist")]
    web: PathBuf,
}

#[derive(Clone)]
struct AppState {
    store: Arc<RwLock<Store>>,
    persist_lock: Arc<Mutex<()>>,
    data_path: PathBuf,
    agent_token: Arc<str>,
    admin_token: Arc<str>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Store {
    agents: HashMap<Uuid, AgentInfo>,
    tasks: HashMap<Uuid, ProbeTask>,
    #[serde(default)]
    mesh_tests: HashMap<Uuid, MeshTestRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MeshTestRecord {
    id: Uuid,
    target: String,
    kind: ProbeKind,
    created_at: chrono::DateTime<Utc>,
    task_ids: Vec<Uuid>,
}

#[derive(Debug, Deserialize)]
struct TaskQuery {
    #[serde(default = "default_limit")]
    limit: usize,
}

fn default_limit() -> usize {
    50
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let config = Config::parse();
    let store = load_store(&config.data).await?;
    let state = AppState {
        store: Arc::new(RwLock::new(store)),
        persist_lock: Arc::new(Mutex::new(())),
        data_path: config.data.clone(),
        agent_token: config.agent_token.into(),
        admin_token: config.admin_token.into(),
    };

    let api = Router::new()
        .route("/health", get(health))
        .route("/agents", get(list_agents))
        .route("/agents/heartbeat", post(heartbeat))
        .route("/agent/tasks", get(claim_task))
        .route("/agent/tasks/{id}/result", post(report_result))
        .route("/tasks", get(list_tasks).post(create_task))
        .route("/tasks/{id}", get(get_task))
        .route("/mesh-tests", get(list_mesh_tests).post(create_mesh_test))
        .route("/mesh-tests/{id}", get(get_mesh_test));

    let index = config.web.join("index.html");
    let static_files = ServeDir::new(&config.web).fallback(ServeFile::new(index));
    let app = Router::new()
        .nest("/api/v1", api)
        .fallback_service(static_files)
        .layer(
            CorsLayer::new()
                .allow_origin(Any)
                .allow_headers(Any)
                .allow_methods(Any),
        )
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(&config.bind)
        .await
        .with_context(|| format!("cannot bind {}", config.bind))?;
    info!(address = %config.bind, "PathMesh server listening");
    axum::serve(listener, app).await?;
    Ok(())
}

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({"status": "ok", "service": "pathmesh-server"}))
}

async fn list_agents(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Json<Vec<AgentInfo>>> {
    require_admin(&headers, &state)?;
    let now = Utc::now();
    let store = state.store.read().await;
    let mut agents: Vec<_> = store
        .agents
        .values()
        .cloned()
        .map(|mut agent| {
            agent.online = now.signed_duration_since(agent.last_seen).num_seconds() < 30;
            agent
        })
        .collect();
    agents.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(Json(agents))
}

async fn heartbeat(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<AgentHeartbeat>,
) -> ApiResult<Json<AgentInfo>> {
    require_agent(&headers, &state)?;
    if body.name.trim().is_empty() || body.name.len() > 80 {
        return Err(ApiFault::bad_request("agent name must be 1-80 characters"));
    }
    let agent = AgentInfo {
        id: body.id,
        name: body.name,
        version: body.version,
        platform: body.platform,
        location: body.location,
        provider: body.provider,
        capabilities: body.capabilities,
        last_seen: Utc::now(),
        online: true,
    };
    state
        .store
        .write()
        .await
        .agents
        .insert(agent.id, agent.clone());
    persist(&state).await?;
    Ok(Json(agent))
}

async fn create_task(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateTaskRequest>,
) -> ApiResult<(StatusCode, Json<ProbeTask>)> {
    require_admin(&headers, &state)?;
    validate_target(&body.target)?;
    if !(1..=20).contains(&body.options.count)
        || !(1..=30).contains(&body.options.timeout_secs)
        || !(1..=64).contains(&body.options.max_hops)
    {
        return Err(ApiFault::bad_request(
            "probe options are outside allowed limits",
        ));
    }
    let mut store = state.store.write().await;
    let agent = store
        .agents
        .get(&body.agent_id)
        .ok_or_else(|| ApiFault::not_found("agent not found"))?;
    if Utc::now()
        .signed_duration_since(agent.last_seen)
        .num_seconds()
        >= 30
    {
        return Err(ApiFault::conflict("agent is offline"));
    }
    let task = ProbeTask {
        id: Uuid::new_v4(),
        agent_id: body.agent_id,
        target: body.target,
        kind: body.kind,
        options: body.options,
        status: TaskStatus::Pending,
        created_at: Utc::now(),
        started_at: None,
        finished_at: None,
        result: None,
    };
    store.tasks.insert(task.id, task.clone());
    drop(store);
    persist(&state).await?;
    Ok((StatusCode::CREATED, Json(task)))
}

async fn create_mesh_test(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateMeshTestRequest>,
) -> ApiResult<(StatusCode, Json<MeshTest>)> {
    require_admin(&headers, &state)?;
    validate_target(&body.target)?;
    let now = Utc::now();
    let mut store = state.store.write().await;
    let agent_ids: Vec<Uuid> = store
        .agents
        .values()
        .filter(|agent| {
            now.signed_duration_since(agent.last_seen).num_seconds() < 30
                && agent.capabilities.contains(&body.kind)
        })
        .map(|agent| agent.id)
        .collect();
    if agent_ids.is_empty() {
        return Err(ApiFault::conflict("no online agent supports this probe"));
    }

    let options = ProbeOptions {
        count: if body.kind == ProbeKind::Ping { 8 } else { 4 },
        timeout_secs: 5,
        max_hops: 30,
    };
    let tasks: Vec<ProbeTask> = agent_ids
        .into_iter()
        .map(|agent_id| ProbeTask {
            id: Uuid::new_v4(),
            agent_id,
            target: body.target.clone(),
            kind: body.kind,
            options: options.clone(),
            status: TaskStatus::Pending,
            created_at: now,
            started_at: None,
            finished_at: None,
            result: None,
        })
        .collect();
    for task in &tasks {
        store.tasks.insert(task.id, task.clone());
    }
    let record = MeshTestRecord {
        id: Uuid::new_v4(),
        target: body.target,
        kind: body.kind,
        created_at: now,
        task_ids: tasks.iter().map(|task| task.id).collect(),
    };
    store.mesh_tests.insert(record.id, record.clone());
    let test = mesh_test_view(&store, &record);
    drop(store);
    persist(&state).await?;
    Ok((StatusCode::CREATED, Json(test)))
}

async fn list_mesh_tests(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TaskQuery>,
) -> ApiResult<Json<Vec<MeshTest>>> {
    require_admin(&headers, &state)?;
    let store = state.store.read().await;
    let mut tests: Vec<_> = store
        .mesh_tests
        .values()
        .map(|record| mesh_test_view(&store, record))
        .collect();
    tests.sort_by_key(|test| std::cmp::Reverse(test.created_at));
    tests.truncate(query.limit.min(50));
    Ok(Json(tests))
}

async fn get_mesh_test(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<MeshTest>> {
    require_admin(&headers, &state)?;
    let store = state.store.read().await;
    let record = store
        .mesh_tests
        .get(&id)
        .ok_or_else(|| ApiFault::not_found("mesh test not found"))?;
    Ok(Json(mesh_test_view(&store, record)))
}

fn mesh_test_view(store: &Store, record: &MeshTestRecord) -> MeshTest {
    MeshTest {
        id: record.id,
        target: record.target.clone(),
        kind: record.kind,
        created_at: record.created_at,
        tasks: record
            .task_ids
            .iter()
            .filter_map(|id| store.tasks.get(id).cloned())
            .collect(),
    }
}

async fn claim_task(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> ApiResult<Json<Option<ProbeTask>>> {
    require_agent(&headers, &state)?;
    let agent_id: Uuid = query
        .get("agent_id")
        .ok_or_else(|| ApiFault::bad_request("agent_id is required"))?
        .parse()
        .map_err(|_| ApiFault::bad_request("invalid agent_id"))?;
    let mut store = state.store.write().await;
    let mut candidate = store
        .tasks
        .values()
        .filter(|task| task.agent_id == agent_id && task.status == TaskStatus::Pending)
        .min_by_key(|task| task.created_at)
        .map(|task| task.id);
    let task = candidate.take().and_then(|id| {
        store.tasks.get_mut(&id).map(|task| {
            task.status = TaskStatus::Running;
            task.started_at = Some(Utc::now());
            task.clone()
        })
    });
    drop(store);
    if task.is_some() {
        persist(&state).await?;
    }
    Ok(Json(task))
}

async fn report_result(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<TaskResultRequest>,
) -> ApiResult<Json<ProbeTask>> {
    require_agent(&headers, &state)?;
    if body.result.output.len() > 256_000 {
        return Err(ApiFault::bad_request("result output is too large"));
    }
    let mut store = state.store.write().await;
    let task = store
        .tasks
        .get_mut(&id)
        .ok_or_else(|| ApiFault::not_found("task not found"))?;
    if task.agent_id != body.agent_id {
        return Err(ApiFault::forbidden("task belongs to another agent"));
    }
    task.status = if body.result.success {
        TaskStatus::Completed
    } else {
        TaskStatus::Failed
    };
    task.finished_at = Some(Utc::now());
    task.result = Some(body.result);
    let task = task.clone();
    drop(store);
    persist(&state).await?;
    Ok(Json(task))
}

async fn list_tasks(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TaskQuery>,
) -> ApiResult<Json<Vec<ProbeTask>>> {
    require_admin(&headers, &state)?;
    let store = state.store.read().await;
    let mut tasks: Vec<_> = store.tasks.values().cloned().collect();
    tasks.sort_by_key(|task| std::cmp::Reverse(task.created_at));
    tasks.truncate(query.limit.min(200));
    Ok(Json(tasks))
}

async fn get_task(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<ProbeTask>> {
    require_admin(&headers, &state)?;
    state
        .store
        .read()
        .await
        .tasks
        .get(&id)
        .cloned()
        .map(Json)
        .ok_or_else(|| ApiFault::not_found("task not found"))
}

fn validate_target(target: &str) -> ApiResult<()> {
    let valid = !target.is_empty()
        && target.len() <= 253
        && target
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'));
    if !valid || target.starts_with('-') {
        return Err(ApiFault::bad_request(
            "target must be an IP address or hostname",
        ));
    }
    Ok(())
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
}

fn require_agent(headers: &HeaderMap, state: &AppState) -> ApiResult<()> {
    if bearer(headers) == Some(state.agent_token.as_ref()) {
        Ok(())
    } else {
        Err(ApiFault::unauthorized("invalid agent token"))
    }
}

fn require_admin(headers: &HeaderMap, state: &AppState) -> ApiResult<()> {
    if bearer(headers) == Some(state.admin_token.as_ref()) {
        Ok(())
    } else {
        Err(ApiFault::unauthorized("invalid admin token"))
    }
}

async fn load_store(path: &PathBuf) -> anyhow::Result<Store> {
    match tokio::fs::read(path).await {
        Ok(bytes) => {
            let mut store: Store =
                serde_json::from_slice(&bytes).context("cannot parse data store")?;
            for task in store.tasks.values_mut() {
                if task.status == TaskStatus::Running {
                    task.status = TaskStatus::Pending;
                    task.started_at = None;
                }
            }
            Ok(store)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Store::default()),
        Err(error) => Err(error).context("cannot read data store"),
    }
}

async fn persist(state: &AppState) -> ApiResult<()> {
    let _guard = state.persist_lock.lock().await;
    let data = serde_json::to_vec_pretty(&*state.store.read().await)
        .map_err(|error| ApiFault::internal(error.to_string()))?;
    if let Some(parent) = state.data_path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|error| ApiFault::internal(error.to_string()))?;
    }
    let temporary = state.data_path.with_extension("json.tmp");
    tokio::fs::write(&temporary, data)
        .await
        .map_err(|error| ApiFault::internal(error.to_string()))?;
    tokio::fs::rename(&temporary, &state.data_path)
        .await
        .map_err(|error| ApiFault::internal(error.to_string()))?;
    Ok(())
}

type ApiResult<T> = Result<T, ApiFault>;

struct ApiFault {
    status: StatusCode,
    message: String,
}

impl ApiFault {
    fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
    fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }
    fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, message)
    }
    fn forbidden(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, message)
    }
    fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, message)
    }
    fn conflict(message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, message)
    }
    fn internal(message: impl Into<String>) -> Self {
        let message = message.into();
        warn!(%message, "internal API error");
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal server error")
    }
}

impl IntoResponse for ApiFault {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(ApiError {
                error: self.message,
            }),
        )
            .into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::validate_target;

    #[test]
    fn accepts_hosts_and_addresses() {
        for target in [
            "example.com",
            "1.1.1.1",
            "2001:4860:4860::8888",
            "edge-1.local",
        ] {
            assert!(validate_target(target).is_ok(), "{target}");
        }
    }

    #[test]
    fn rejects_command_arguments_and_urls() {
        for target in [
            "",
            "-c",
            "example.com;id",
            "https://example.com",
            "host name",
        ] {
            assert!(validate_target(target).is_err(), "{target}");
        }
    }
}
