//! `remux-mcp`: an MCP server (stdio) for administering a Remux server.
//!
//! Configure with `REMUX_URL`, `REMUX_API_KEY` and `REMUX_MCP_MODE`
//! (`readonly` default, `standard`, `full`).

mod guard;
mod server;
mod tools;

use clap::Parser;
use guard::Mode;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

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
    #[arg(long, env = "REMUX_MCP_MODE", default_value = "readonly")]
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

    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut out = tokio::io::stdout();
    while let Some(line) = lines
        .next_line()
        .await?
    {
        if line
            .trim()
            .is_empty()
        {
            continue;
        }
        let reply = match serde_json::from_str(&line) {
            Ok(msg) => {
                server
                    .handle(msg)
                    .await
            }
            Err(e) => Some(serde_json::json!({
                "jsonrpc": "2.0", "id": null,
                "error": {"code": -32700, "message": format!("parse error: {e}")}
            })),
        };
        if let Some(r) = reply {
            out.write_all(
                r.to_string()
                    .as_bytes(),
            )
            .await?;
            out.write_all(b"\n")
                .await?;
            out.flush()
                .await?;
        }
    }
    Ok(())
}
