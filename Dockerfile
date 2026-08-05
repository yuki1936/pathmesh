FROM node:24-alpine AS web
WORKDIR /src/pathmesh-web
COPY pathmesh-web/package*.json ./
RUN npm ci
COPY pathmesh-web/ ./
RUN npm run build

FROM rust:1.97-bookworm AS rust
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
RUN cargo build --release -p pathmesh-server -p pathmesh-agent -p pathmesh-cli

FROM debian:bookworm-slim AS server
RUN useradd --system --uid 10001 pathmesh
WORKDIR /app
COPY --from=rust /src/target/release/pathmesh-server /usr/local/bin/pathmesh-server
COPY --from=web /src/pathmesh-web/dist /app/web
RUN mkdir /app/data && chown pathmesh:pathmesh /app/data
USER pathmesh
ENV PATHMESH_WEB=/app/web PATHMESH_DATA=/app/data/pathmesh.json PATHMESH_BIND=0.0.0.0:8080
EXPOSE 8080
ENTRYPOINT ["pathmesh-server"]

FROM debian:bookworm-slim AS agent
RUN apt-get update && apt-get install -y --no-install-recommends iputils-ping iputils-tracepath ca-certificates && rm -rf /var/lib/apt/lists/* && useradd --system --uid 10001 pathmesh
WORKDIR /app
COPY --from=rust /src/target/release/pathmesh-agent /usr/local/bin/pathmesh-agent
RUN mkdir /app/data && chown pathmesh:pathmesh /app/data
USER pathmesh
ENV PATHMESH_AGENT_ID_FILE=/app/data/agent-id
ENTRYPOINT ["pathmesh-agent"]
