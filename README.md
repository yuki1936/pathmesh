# PathMesh

> **项目状态：未完成的开发预览版（已验证半成品）**
>
> 当前代码已经打通 Server、Agent、Web 和 CLI 的端到端流程，并通过真实 Ping、Traceroute、构建和静态检查验证。它还不是生产就绪版本，不建议直接向不受信任的公众开放。

PathMesh 是一个分布式网络观测工具。主服务器通过 Web 控制台下发 Ping 和路由追踪任务，安装在不同网络位置的 Rust Agent 执行探测并回传结果。

## 完成度

已实现并验证：

- 多个 Agent 心跳、在线状态和主动任务轮询
- 面向所有在线节点的批量 Ping 和 Traceroute
- 丢包、最近、平均、最佳、最差、抖动与样本序列解析
- 类似 ping.pe 的多地区结果表和逐节点 MTR 展开
- JSON 持久化、CLI、静态 Web 托管、Docker 和 systemd 示例
- `223.5.5.5` 的真实 Ping 与路由追踪端到端测试

仍未完成：

- 每个 Agent 的独立注册凭据、吊销和密钥轮换
- 用户系统、权限控制、公开查询限流和滥用防护
- PostgreSQL 等生产数据库和多 Server 实例
- Agent 自动升级、签名发布包及完整跨平台支持
- 持续流式采样、历史趋势图、地理位置自动识别和 BGP/DNS/TCP 探测
- 完整集成测试、浏览器端视觉回归测试和生产安全审计

## 项目结构

```text
crates/pathmesh-server    主服务器、HTTP API、任务调度和静态资源托管
crates/pathmesh-agent     安装在探针节点上的执行程序
crates/pathmesh-cli       命令行管理工具
crates/pathmesh-protocol  Server、Agent 和 CLI 共用的数据协议
pathmesh-web              React + TypeScript 静态控制台
deploy                    systemd 服务文件
```

Agent 主动连接 Server，赞助节点不需要开放入站端口。Server 将运行状态保存在 `data/pathmesh.json`，写入使用临时文件替换，服务重启时未完成任务会重新进入队列。

## 本地运行

要求 Rust 1.85+、Node.js 20+，以及 Linux 上的 `ping` 和 `tracepath`（或 `traceroute`）。

```bash
npm --prefix pathmesh-web install
npm --prefix pathmesh-web run build

export PATHMESH_ADMIN_TOKEN='change-this-admin-token'
export PATHMESH_AGENT_TOKEN='change-this-agent-token'
cargo run -p pathmesh-server
```

另开一个终端启动 Agent：

```bash
export PATHMESH_AGENT_TOKEN='change-this-agent-token'
cargo run -p pathmesh-agent -- \
  --server http://127.0.0.1:8080 \
  --name shanghai-edge \
  --location Shanghai \
  --provider Aliyun
```

打开 <http://127.0.0.1:8080>，输入 `PATHMESH_ADMIN_TOKEN`。Agent 最多约 10 秒出现在控制台，任务通常在 2 秒内被领取。

开发前端时可以单独运行 Vite，`/api` 会代理到 8080 端口：

```bash
npm --prefix pathmesh-web run dev
```

## CLI

```bash
export PATHMESH_ADMIN_TOKEN='change-this-admin-token'

cargo run -p pathmesh-cli -- agents
cargo run -p pathmesh-cli -- tasks --limit 10
cargo run -p pathmesh-cli -- mesh 223.5.5.5 ping --wait
cargo run -p pathmesh-cli -- probe AGENT_UUID 1.1.1.1 ping --wait
cargo run -p pathmesh-cli -- probe AGENT_UUID example.com traceroute --wait
cargo run -p pathmesh-cli -- status TASK_UUID
```

Server 地址可通过 `--server` 或 `PATHMESH_SERVER` 修改。

## Docker Compose

```bash
cp .env.example .env
# 修改 .env 中的两个 Token
docker compose up --build
```

Compose 会同时运行一个 Server 和本地 Agent。生产环境建议使用反向代理终止 HTTPS，并只将 Server 的 8080 端口暴露给反向代理。

构建独立镜像：

```bash
docker build --target server -t pathmesh-server .
docker build --target agent -t pathmesh-agent .
```

## Agent 配置

| 环境变量 | 默认值 | 说明 |
| --- | --- | --- |
| `PATHMESH_SERVER` | `http://127.0.0.1:8080` | 主服务器地址 |
| `PATHMESH_AGENT_TOKEN` | `pathmesh-agent` | Agent 认证 Token |
| `PATHMESH_AGENT_NAME` | 当前主机名 | 控制台节点名 |
| `PATHMESH_AGENT_LOCATION` | 空 | 节点位置标签 |
| `PATHMESH_AGENT_PROVIDER` | 空 | ISP 或云服务商标签 |
| `PATHMESH_AGENT_ID_FILE` | `data/agent-id` | 持久 Agent UUID 文件 |
| `PATHMESH_AGENT_CONCURRENCY` | `2` | 最大并行任务数，限制为 1-16 |

`deploy/pathmesh-agent.service` 使用 `CAP_NET_RAW`，无需以 root 运行 Agent。若系统禁用非特权 ICMP，请确认 `ping` 具有相应 file capability，或按 systemd 文件配置 capability。

## 安全边界

当前版本是可部署的 MVP，适用于你信任的探针节点：

- Server 分别使用 Admin Token 和 Agent Token；请务必替换默认值，并通过 HTTPS 传输。
- 所有 Agent 当前共享同一个 Token，因此获得 Token 的节点属于同一个信任域。公开接受陌生人赞助节点前，应升级为逐节点注册凭据和吊销机制。
- Server 和 Agent 都会校验目标，只允许主机名、IPv4 或 IPv6 字符；探测参数有包数、超时和最大跳数限制。
- Agent 默认最多同时执行两个任务，单次系统命令有 180 秒硬超时。
- 面向公众开放控制台前还应增加用户账户、任务频率限制、目标黑名单和审计日志。

## API 概览

所有接口位于 `/api/v1`。管理员接口使用 `Authorization: Bearer <admin-token>`，Agent 接口使用 Agent Token。

```text
GET  /health
GET  /agents
POST /agents/heartbeat
GET  /agent/tasks?agent_id=<uuid>
POST /agent/tasks/{id}/result
GET  /tasks
POST /tasks
GET  /tasks/{id}
GET  /mesh-tests
POST /mesh-tests
GET  /mesh-tests/{id}
```

## 验证

```bash
cargo fmt --check
cargo test --workspace
npm --prefix pathmesh-web run build
```
