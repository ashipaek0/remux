//! `remux-mcp`: an MCP server (stdio) for administering a Remux server.
//!
//! Configure with `REMUX_URL`, `REMUX_API_KEY` and `REMUX_MCP_MODE`
//! (`standard` default, `readonly`, `full`).

mod guard;
mod server;
mod tools;

use clap::Parser;
use guard::Mode;
use rmcp::ServiceExt;

#[derive(Parser)]
#[command(version, about)]
struct Args {
    /// Base URL of the Remux server
    #[arg(long, env = "REMUX_URL")]
    url: String,
    /// Admin API key (create one with POST /auth/keys)
    #[arg(long, env = "REMUX_API_KEY", hide_env_values = true)]
    api_key: String,
    /// Access mode: readonly, standard or full
    #[arg(long, env = "REMUX_MCP_MODE", default_value = "standard")]
    mode: Mode,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Logs go to stderr; stdout is the protocol channel.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let args = Args::parse();
    tracing::info!(mode = %args.mode, "remux-mcp starting");
    let server = server::Server::new(&args.url, args.api_key, args.mode);

    let service = server
        .serve(rmcp::transport::stdio())
        .await?;
    service
        .waiting()
        .await?;
    Ok(())
}
