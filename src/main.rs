//! `nspire-mcp`: the MCP server on stdio, for MCP clients to start.

use std::process::ExitCode;

use nspire_mcp::{NspireServer, Nspired};
use rmcp::ServiceExt;

const USAGE: &str = "nspire-mcp: MCP server for TI-Nspire calculators, spoken over stdin/stdout.
Add it to an MCP client (for Claude Code: claude mcp add nspire -- nspire-mcp); it takes no arguments.";

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
	match std::env::args().nth(1).as_deref() {
		None => {}
		Some("--version" | "-V") => {
			println!("nspire-mcp {}", env!("CARGO_PKG_VERSION"));
			return ExitCode::SUCCESS;
		}
		Some("--help" | "-h") => {
			println!("{USAGE}");
			return ExitCode::SUCCESS;
		}
		Some(other) => {
			eprintln!("nspire-mcp: unexpected argument {other:?}\n{USAGE}");
			return ExitCode::from(2);
		}
	}
	let served = match NspireServer::new(Nspired).serve(rmcp::transport::stdio()).await {
		Ok(service) => service.waiting().await.map(drop).map_err(|e| e.to_string()),
		Err(e) => Err(e.to_string()),
	};
	match served {
		Ok(()) => ExitCode::SUCCESS,
		Err(e) => {
			eprintln!("nspire-mcp: {e}");
			ExitCode::FAILURE
		}
	}
}
