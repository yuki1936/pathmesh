use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, bail};
use clap::Parser;
use pathmesh_protocol::{
    AgentHeartbeat, PingStats, ProbeKind, ProbeResult, ProbeTask, TaskResultRequest,
};
use reqwest::Client;
use tokio::{process::Command, sync::Semaphore};
use tracing::{error, info, warn};
use uuid::Uuid;

#[derive(Debug, Parser)]
#[command(name = "pathmesh-agent", about = "PathMesh network probe agent")]
struct Config {
    #[arg(long, env = "PATHMESH_SERVER", default_value = "http://127.0.0.1:8080")]
    server: String,
    #[arg(long, env = "PATHMESH_AGENT_TOKEN", default_value = "pathmesh-agent")]
    token: String,
    #[arg(long, env = "PATHMESH_AGENT_NAME")]
    name: Option<String>,
    #[arg(long, env = "PATHMESH_AGENT_LOCATION")]
    location: Option<String>,
    #[arg(long, env = "PATHMESH_AGENT_PROVIDER")]
    provider: Option<String>,
    #[arg(long, env = "PATHMESH_AGENT_ID_FILE", default_value = "data/agent-id")]
    id_file: PathBuf,
    #[arg(long, env = "PATHMESH_AGENT_CONCURRENCY", default_value_t = 2)]
    concurrency: usize,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let config = Config::parse();
    let agent_id = load_or_create_id(&config.id_file).await?;
    let hostname = std::env::var("HOSTNAME").unwrap_or_else(|_| "pathmesh-agent".to_string());
    let heartbeat = AgentHeartbeat {
        id: agent_id,
        name: config.name.unwrap_or(hostname),
        version: env!("CARGO_PKG_VERSION").to_string(),
        platform: std::env::consts::OS.to_string(),
        location: config.location,
        provider: config.provider,
        capabilities: vec![ProbeKind::Ping, ProbeKind::Traceroute],
    };
    let client = Client::builder().timeout(Duration::from_secs(15)).build()?;
    let server = config.server.trim_end_matches('/').to_string();
    send_heartbeat(&client, &server, &config.token, &heartbeat).await?;
    info!(id = %agent_id, server = %server, "agent connected");

    let permits = Arc::new(Semaphore::new(config.concurrency.clamp(1, 16)));
    let mut last_heartbeat = Instant::now();
    loop {
        if last_heartbeat.elapsed() >= Duration::from_secs(10) {
            if let Err(error) = send_heartbeat(&client, &server, &config.token, &heartbeat).await {
                warn!(%error, "heartbeat failed");
            }
            last_heartbeat = Instant::now();
        }

        if let Ok(permit) = permits.clone().try_acquire_owned() {
            match claim_task(&client, &server, &config.token, agent_id).await {
                Ok(Some(task)) => {
                    let client = client.clone();
                    let server = server.clone();
                    let token = config.token.clone();
                    tokio::spawn(async move {
                        info!(task = %task.id, target = %task.target, kind = ?task.kind, "running probe");
                        let result = run_probe(&task).await;
                        if let Err(error) =
                            report_result(&client, &server, &token, agent_id, task.id, result).await
                        {
                            error!(task = %task.id, %error, "cannot report probe result");
                        }
                        drop(permit);
                    });
                }
                Ok(None) => drop(permit),
                Err(error) => {
                    drop(permit);
                    warn!(%error, "cannot poll tasks");
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

async fn load_or_create_id(path: &PathBuf) -> anyhow::Result<Uuid> {
    match tokio::fs::read_to_string(path).await {
        Ok(value) => value.trim().parse().context("invalid agent ID file"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let id = Uuid::new_v4();
            if let Some(parent) = path.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            tokio::fs::write(path, id.to_string()).await?;
            Ok(id)
        }
        Err(error) => Err(error).context("cannot read agent ID file"),
    }
}

async fn send_heartbeat(
    client: &Client,
    server: &str,
    token: &str,
    heartbeat: &AgentHeartbeat,
) -> anyhow::Result<()> {
    client
        .post(format!("{server}/api/v1/agents/heartbeat"))
        .bearer_auth(token)
        .json(heartbeat)
        .send()
        .await?
        .error_for_status()?;
    Ok(())
}

async fn claim_task(
    client: &Client,
    server: &str,
    token: &str,
    agent_id: Uuid,
) -> anyhow::Result<Option<ProbeTask>> {
    Ok(client
        .get(format!("{server}/api/v1/agent/tasks"))
        .query(&[("agent_id", agent_id)])
        .bearer_auth(token)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}

async fn report_result(
    client: &Client,
    server: &str,
    token: &str,
    agent_id: Uuid,
    task_id: Uuid,
    result: ProbeResult,
) -> anyhow::Result<()> {
    client
        .post(format!("{server}/api/v1/agent/tasks/{task_id}/result"))
        .bearer_auth(token)
        .json(&TaskResultRequest { agent_id, result })
        .send()
        .await?
        .error_for_status()?;
    Ok(())
}

async fn run_probe(task: &ProbeTask) -> ProbeResult {
    let started = Instant::now();
    let outcome = execute_probe(task).await;
    let duration_ms = started.elapsed().as_millis() as u64;
    match outcome {
        Ok((success, output, error)) => {
            let ping = (task.kind == ProbeKind::Ping).then(|| parse_ping_stats(&output));
            ProbeResult {
                success,
                output,
                error,
                duration_ms,
                ping,
            }
        }
        Err(error) => ProbeResult {
            success: false,
            output: String::new(),
            error: Some(error.to_string()),
            duration_ms,
            ping: None,
        },
    }
}

fn parse_ping_stats(output: &str) -> PingStats {
    let mut stats = PingStats::default();
    for line in output.lines() {
        if let Some(value) = parse_time_ms(line) {
            stats.samples_ms.push(Some(value));
            stats.last_ms = Some(value);
        } else if line.contains("Destination Host Unreachable") || line.contains("Request timeout")
        {
            stats.samples_ms.push(None);
        }

        if line.contains("packets transmitted") {
            let numbers: Vec<u32> = line
                .split(|character: char| !character.is_ascii_digit())
                .filter_map(|part| part.parse().ok())
                .collect();
            if numbers.len() >= 2 {
                stats.sent = numbers[0];
                stats.received = numbers[1];
            }
            if let Some(loss) = line
                .split(',')
                .find(|part| part.contains("packet loss"))
                .and_then(|part| part.trim().split('%').next())
                .and_then(|part| part.trim().parse().ok())
            {
                stats.loss_percent = loss;
            }
        }

        if (line.starts_with("rtt ") || line.starts_with("round-trip "))
            && let Some(values) = line.split('=').nth(1)
        {
            let values: Vec<f64> = values
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .split('/')
                .filter_map(|value| value.parse().ok())
                .collect();
            if values.len() >= 4 {
                stats.best_ms = Some(values[0]);
                stats.avg_ms = Some(values[1]);
                stats.worst_ms = Some(values[2]);
                stats.stddev_ms = Some(values[3]);
            }
        }
    }
    if stats.sent == 0 {
        stats.sent = stats.samples_ms.len() as u32;
        stats.received = stats.samples_ms.iter().flatten().count() as u32;
        if stats.sent > 0 {
            stats.loss_percent =
                f64::from(stats.sent - stats.received) / f64::from(stats.sent) * 100.0;
        }
    }
    stats
}

fn parse_time_ms(line: &str) -> Option<f64> {
    let (start, less_than) = line
        .find("time=")
        .map(|index| (index + 5, false))
        .or_else(|| line.find("time<").map(|index| (index + 5, true)))?;
    let value = line[start..]
        .split_whitespace()
        .next()?
        .parse::<f64>()
        .ok()?;
    Some(if less_than { value / 2.0 } else { value })
}

async fn execute_probe(task: &ProbeTask) -> anyhow::Result<(bool, String, Option<String>)> {
    validate_target(&task.target)?;
    let mut command = match task.kind {
        ProbeKind::Ping => {
            let mut command = Command::new("ping");
            command.args([
                "-n",
                "-c",
                &task.options.count.to_string(),
                "-W",
                &task.options.timeout_secs.to_string(),
                "--",
                &task.target,
            ]);
            command
        }
        ProbeKind::Traceroute => {
            let mut command = if command_exists("tracepath").await {
                let mut command = Command::new("tracepath");
                command.args(["-n", "-m", &task.options.max_hops.to_string(), &task.target]);
                command
            } else {
                let mut command = Command::new("traceroute");
                command.args([
                    "-n",
                    "-m",
                    &task.options.max_hops.to_string(),
                    "--",
                    &task.target,
                ]);
                command
            };
            command.kill_on_drop(true);
            command
        }
    };
    command.kill_on_drop(true);
    let deadline = Duration::from_secs(
        u64::from(task.options.timeout_secs) * u64::from(task.options.max_hops.min(30)) + 10,
    )
    .min(Duration::from_secs(180));
    let output = tokio::time::timeout(deadline, command.output())
        .await
        .context("probe timed out")??;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Ok((
        output.status.success(),
        stdout,
        (!stderr.is_empty()).then_some(stderr),
    ))
}

async fn command_exists(name: &str) -> bool {
    Command::new("sh")
        .args(["-c", "command -v \"$1\" >/dev/null 2>&1", "sh", name])
        .status()
        .await
        .is_ok_and(|status| status.success())
}

fn validate_target(target: &str) -> anyhow::Result<()> {
    if target.is_empty()
        || target.len() > 253
        || target.starts_with('-')
        || !target
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
    {
        bail!("invalid target")
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::parse_ping_stats;

    #[test]
    fn parses_linux_ping_summary() {
        let output = "64 bytes from 223.5.5.5: icmp_seq=1 ttl=51 time=22.6 ms\n\
64 bytes from 223.5.5.5: icmp_seq=2 ttl=51 time=21.5 ms\n\
2 packets transmitted, 2 received, 0% packet loss, time 1000ms\n\
rtt min/avg/max/mdev = 21.500/22.050/22.600/0.550 ms\n";
        let stats = parse_ping_stats(output);
        assert_eq!(stats.sent, 2);
        assert_eq!(stats.received, 2);
        assert_eq!(stats.samples_ms, vec![Some(22.6), Some(21.5)]);
        assert_eq!(stats.avg_ms, Some(22.05));
    }
}
