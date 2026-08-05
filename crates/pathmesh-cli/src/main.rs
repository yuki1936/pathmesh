use std::time::Duration;

use anyhow::bail;
use clap::{Parser, Subcommand, ValueEnum};
use pathmesh_protocol::{
    AgentInfo, CreateMeshTestRequest, CreateTaskRequest, MeshTest, ProbeKind, ProbeOptions,
    ProbeTask, TaskStatus,
};
use reqwest::Client;
use uuid::Uuid;

#[derive(Debug, Parser)]
#[command(name = "pathmesh", about = "Manage a PathMesh server")]
struct Cli {
    #[arg(long, env = "PATHMESH_SERVER", default_value = "http://127.0.0.1:8080")]
    server: String,
    #[arg(long, env = "PATHMESH_ADMIN_TOKEN", default_value = "pathmesh-admin")]
    token: String,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    Agents,
    Tasks {
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    Probe {
        agent: Uuid,
        target: String,
        #[arg(value_enum, default_value_t = ProbeType::Ping)]
        kind: ProbeType,
        #[arg(long)]
        wait: bool,
    },
    Mesh {
        target: String,
        #[arg(value_enum, default_value_t = ProbeType::Ping)]
        kind: ProbeType,
        #[arg(long)]
        wait: bool,
    },
    Status {
        id: Uuid,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ProbeType {
    Ping,
    Traceroute,
}

impl From<ProbeType> for ProbeKind {
    fn from(value: ProbeType) -> Self {
        match value {
            ProbeType::Ping => Self::Ping,
            ProbeType::Traceroute => Self::Traceroute,
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let client = Client::new();
    let base = cli.server.trim_end_matches('/');
    match cli.command {
        Commands::Agents => {
            let agents: Vec<AgentInfo> =
                get(&client, &format!("{base}/api/v1/agents"), &cli.token).await?;
            for agent in agents {
                println!(
                    "{}\t{}\t{}\t{}",
                    agent.id,
                    if agent.online { "online" } else { "offline" },
                    agent.name,
                    agent.location.unwrap_or_default()
                );
            }
        }
        Commands::Tasks { limit } => {
            let tasks: Vec<ProbeTask> = get(
                &client,
                &format!("{base}/api/v1/tasks?limit={limit}"),
                &cli.token,
            )
            .await?;
            for task in tasks {
                println!(
                    "{}\t{:?}\t{:?}\t{}",
                    task.id, task.status, task.kind, task.target
                );
            }
        }
        Commands::Probe {
            agent,
            target,
            kind,
            wait,
        } => {
            let task: ProbeTask = client
                .post(format!("{base}/api/v1/tasks"))
                .bearer_auth(&cli.token)
                .json(&CreateTaskRequest {
                    agent_id: agent,
                    target,
                    kind: kind.into(),
                    options: ProbeOptions::default(),
                })
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            println!("created {}", task.id);
            if wait {
                wait_for_task(&client, base, &cli.token, task.id).await?;
            }
        }
        Commands::Mesh { target, kind, wait } => {
            let test: MeshTest = client
                .post(format!("{base}/api/v1/mesh-tests"))
                .bearer_auth(&cli.token)
                .json(&CreateMeshTestRequest {
                    target,
                    kind: kind.into(),
                })
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            println!("created {} with {} probe(s)", test.id, test.tasks.len());
            if wait {
                wait_for_mesh_test(&client, base, &cli.token, test.id).await?;
            }
        }
        Commands::Status { id } => {
            let task: ProbeTask =
                get(&client, &format!("{base}/api/v1/tasks/{id}"), &cli.token).await?;
            print_task(&task);
        }
    }
    Ok(())
}

async fn wait_for_mesh_test(
    client: &Client,
    base: &str,
    token: &str,
    id: Uuid,
) -> anyhow::Result<()> {
    for _ in 0..90 {
        let test: MeshTest = get(client, &format!("{base}/api/v1/mesh-tests/{id}"), token).await?;
        if test
            .tasks
            .iter()
            .all(|task| matches!(task.status, TaskStatus::Completed | TaskStatus::Failed))
        {
            for task in &test.tasks {
                let stats = task.result.as_ref().and_then(|result| result.ping.as_ref());
                println!(
                    "{}\t{:?}\t{}\tloss={}\tavg={}",
                    task.agent_id,
                    task.status,
                    test.target,
                    stats
                        .map(|stats| format!("{:.1}%", stats.loss_percent))
                        .unwrap_or_else(|| "-".to_string()),
                    stats
                        .and_then(|stats| stats.avg_ms)
                        .map(|value| format!("{value:.1}ms"))
                        .unwrap_or_else(|| "-".to_string())
                );
            }
            return Ok(());
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    bail!("timed out waiting for mesh test")
}

async fn get<T: serde::de::DeserializeOwned>(
    client: &Client,
    url: &str,
    token: &str,
) -> anyhow::Result<T> {
    Ok(client
        .get(url)
        .bearer_auth(token)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}

async fn wait_for_task(client: &Client, base: &str, token: &str, id: Uuid) -> anyhow::Result<()> {
    for _ in 0..90 {
        let task: ProbeTask = get(client, &format!("{base}/api/v1/tasks/{id}"), token).await?;
        if matches!(task.status, TaskStatus::Completed | TaskStatus::Failed) {
            print_task(&task);
            return Ok(());
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    bail!("timed out waiting for task")
}

fn print_task(task: &ProbeTask) {
    println!(
        "{} {:?} {:?} {}",
        task.id, task.status, task.kind, task.target
    );
    if let Some(result) = &task.result {
        if !result.output.is_empty() {
            print!("{}", result.output);
        }
        if let Some(error) = &result.error {
            eprintln!("{error}");
        }
    }
}
