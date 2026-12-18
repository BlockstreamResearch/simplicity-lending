use lending_indexer::api::server::run_server;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;

/// A running API server with its own pool. The `#[sqlx::test]` pools of all running tests
/// share 20 connections; a server holding one for its `LISTEN` loop, plus its requests, made
/// concurrent tests time out waiting for a connection.
pub struct ApiServer {
    handle: tokio::task::JoinHandle<()>,
    pool: PgPool,
}

impl ApiServer {
    /// Stops the server and closes its connections, which `#[sqlx::test]` needs to drop the
    /// test database.
    pub async fn stop(self) {
        self.handle.abort();
        let _ = self.handle.await;
        self.pool.close().await;
    }
}

/// Starts the API on the database of the test `pool`.
pub async fn start_api(pool: PgPool) -> anyhow::Result<(String, ApiServer)> {
    let server_pool = PgPoolOptions::new()
        .max_connections(5)
        .connect_with((*pool.connect_options()).clone())
        .await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let handle = tokio::spawn(run_server(listener, server_pool.clone()));

    // Socket is already listening after `bind`; kernel buffers early
    // connection attempts, so no startup sleep is required.
    Ok((
        format!("http://{addr}"),
        ApiServer {
            handle,
            pool: server_pool,
        },
    ))
}
