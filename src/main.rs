use anyhow::Result;
use mcp_dbus::DBusClient;
use rmcp::ServiceExt;
use rmcp::transport::io::stdio;
use tracing_subscriber::{self, EnvFilter};

#[tokio::main]
async fn main() -> Result<(), anyhow::Error> {
    // Initialize tracing with file and stdout logging.
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env().add_directive(tracing::Level::DEBUG.into()))
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .init();

    tracing::info!("server starting");

    // Create the service
    let dbus_client = DBusClient::new();
    let server = dbus_client.serve(stdio()).await.inspect_err(|e| {
        tracing::error!("error starting server: {}", e);
    })?;

    tracing::info!("server started");

    server.waiting().await?;
    Ok(())
}
