//! The `nspire-mcp` binary over stdio, as an MCP client starts it; and a session with a real calculator.

use std::process::Command;
use std::time::Instant;

use base64::Engine as _;
use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::{RoleClient, RunningService};
use rmcp::transport::TokioChildProcess;
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_nspire-mcp");

type Client = RunningService<RoleClient, ()>;

async fn spawn() -> Client {
	let child = TokioChildProcess::new(tokio::process::Command::new(BIN)).expect("nspire-mcp starts");
	().serve(child).await.expect("initialises")
}

async fn call(client: &Client, tool: &str, args: Value) -> CallToolResult {
	let mut params = CallToolRequestParams::new(tool.to_owned());
	if let Value::Object(m) = args {
		params = params.with_arguments(m);
	}
	client.call_tool(params).await.expect("the call reaches the server")
}

fn text(r: &CallToolResult) -> String {
	r.content
		.iter()
		.filter_map(|c| c.as_text().map(|t| t.text.clone()))
		.collect::<Vec<_>>()
		.join("\n")
}

async fn ok(client: &Client, tool: &str, args: Value) -> Value {
	let started = Instant::now();
	let r = call(client, tool, args.clone()).await;
	eprintln!("{tool}: {:?}", started.elapsed());
	assert_ne!(r.is_error, Some(true), "{tool} {args} failed: {}", text(&r));
	r.structured_content.unwrap_or(Value::Null)
}

#[test]
fn command_line() {
	let out = Command::new(BIN).arg("--version").output().expect("runs");
	assert!(out.status.success());
	assert_eq!(
		String::from_utf8_lossy(&out.stdout).trim(),
		format!("nspire-mcp {}", env!("CARGO_PKG_VERSION"))
	);
	let out = Command::new(BIN).arg("--help").output().expect("runs");
	assert!(out.status.success() && String::from_utf8_lossy(&out.stdout).contains("claude mcp add"));
	let out = Command::new(BIN).arg("--bogus").output().expect("runs");
	assert_eq!(out.status.code(), Some(2));
}

#[tokio::test]
async fn serves_over_stdio() {
	let client = spawn().await;
	let info = client.peer_info().expect("initialised");
	assert_eq!(info.server_info.as_ref().map(|s| s.name.as_str()), Some("nspire-mcp"));
	assert_eq!(client.list_all_tools().await.expect("tools/list").len(), 17);
	let keys = ok(&client, "list_keys", json!({})).await;
	assert_eq!(
		keys["keys"].as_array().map(Vec::len),
		Some(nspire_link::keys::ALL.len())
	);
	client.cancel().await.expect("closes");
}

/// A short session with the real calculator: `NSPIRE_HW=1 cargo test --test stdio -- --ignored`, under the
/// hardware lock. Works only in `/nspire-driver-test-mcp` (removed afterwards) and leaves
/// `/nspire-driver-test-mcp-keep/hello_mcp.tns` for the user.
#[tokio::test]
#[ignore = "needs a real calculator: NSPIRE_HW=1"]
async fn hardware_session() {
	if std::env::var_os("NSPIRE_HW").is_none() {
		eprintln!("skipped: set NSPIRE_HW=1");
		return;
	}
	const DIR: &str = "/nspire-driver-test-mcp";
	const KEEP: &str = "/nspire-driver-test-mcp-keep";
	let started = Instant::now();
	let shots = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
	let client = spawn().await;

	let calcs = ok(&client, "list_calculators", json!({})).await;
	eprintln!("calculators: {calcs}");
	let info = ok(&client, "calculator_info", json!({})).await;
	eprintln!("info: {info}");
	let root = ok(&client, "list_files", json!({ "path": "/" })).await;
	eprintln!("{} entries in /", root["entries"].as_array().map_or(0, Vec::len));

	let r = call(&client, "screenshot", json!({})).await;
	let image = r.content.iter().find_map(|c| c.as_image()).expect("an image");
	let png = base64::engine::general_purpose::STANDARD
		.decode(&image.data)
		.expect("base64");
	assert_eq!(&png[1..4], b"PNG");
	std::fs::write(shots.join("hw-before.png"), &png).expect("saved");

	// A clean test folder, also after an interrupted run.
	let in_dir = |name: &str| format!("{DIR}/{name}");
	if call(&client, "list_files", json!({ "path": DIR })).await.is_error != Some(true) {
		for name in ["mcp_test.tns", "copy.tns", "moved.tns", "uploaded.tns"] {
			call(&client, "delete_file", json!({ "path": in_dir(name) })).await;
		}
		ok(&client, "delete_folder", json!({ "path": DIR })).await;
	}
	ok(&client, "create_folder", json!({ "path": DIR })).await;

	let source = "import math\nprint('nspire-mcp', math.sqrt(2))\n";
	let w = ok(
		&client,
		"write_python_program",
		json!({ "name": "mcp_test", "source": source, "folder": DIR }),
	)
	.await;
	assert_eq!(w["path"], in_dir("mcp_test.tns"));
	let doc = ok(&client, "read_document", json!({ "path": in_dir("mcp_test.tns") })).await;
	assert_eq!(doc["problems"][0]["pages"][0]["panes"][0]["content"]["source"], source);

	let local = tempfile::tempdir().expect("tempdir");
	let d = ok(
		&client,
		"download_file",
		json!({ "path": in_dir("mcp_test.tns"), "local_path": local.path() }),
	)
	.await;
	let saved = std::fs::read(local.path().join("mcp_test.tns")).expect("downloaded");
	assert_eq!(
		saved,
		nspire_tns::python_program("mcp_test", source).expect("doc"),
		"{d}"
	);
	ok(
		&client,
		"upload_file",
		json!({ "local_path": local.path().join("mcp_test.tns"), "remote_path": in_dir("uploaded.tns") }),
	)
	.await;
	ok(
		&client,
		"copy_file",
		json!({ "from": in_dir("uploaded.tns"), "to": in_dir("copy.tns") }),
	)
	.await;
	ok(
		&client,
		"rename",
		json!({ "from": in_dir("copy.tns"), "to": in_dir("moved.tns") }),
	)
	.await;
	let listing = ok(&client, "list_files", json!({ "path": DIR })).await;
	let mut names: Vec<&str> = listing["entries"]
		.as_array()
		.expect("entries")
		.iter()
		.filter_map(|e| e["path"].as_str())
		.collect();
	names.sort_unstable();
	assert_eq!(
		names,
		[in_dir("mcp_test.tns"), in_dir("moved.tns"), in_dir("uploaded.tns")]
	);

	let refused = call(
		&client,
		"write_notes",
		json!({ "title": "Exit Test Mode", "text": "x", "folder": DIR }),
	)
	.await;
	assert_eq!(refused.is_error, Some(true));
	assert!(text(&refused).contains("Press-to-Test"));

	for name in ["mcp_test.tns", "uploaded.tns", "moved.tns"] {
		ok(&client, "delete_file", json!({ "path": in_dir(name) })).await;
	}
	ok(&client, "delete_folder", json!({ "path": DIR })).await;

	if call(&client, "list_files", json!({ "path": KEEP })).await.is_error == Some(true) {
		ok(&client, "create_folder", json!({ "path": KEEP })).await;
	}
	let hello = "# Written by nspire-mcp, the MCP server that lets AI agents use this calculator.\n\
		print(\"Hello from nspire-mcp!\")\n";
	let keep = format!("{KEEP}/hello_mcp.tns");
	// The user may have it open on the handheld: never replace it, only check it.
	if call(&client, "read_document", json!({ "path": keep })).await.is_error == Some(true) {
		ok(
			&client,
			"write_python_program",
			json!({ "name": "hello_mcp", "source": hello, "folder": KEEP }),
		)
		.await;
	}
	let doc = ok(&client, "read_document", json!({ "path": keep })).await;
	assert_eq!(doc["problems"][0]["pages"][0]["panes"][0]["content"]["source"], hello);

	ok(&client, "press_keys", json!({ "keys": ["ESC"] })).await;
	let r = call(&client, "screenshot", json!({})).await;
	let image = r.content.iter().find_map(|c| c.as_image()).expect("an image");
	let png = base64::engine::general_purpose::STANDARD
		.decode(&image.data)
		.expect("base64");
	std::fs::write(shots.join("hw-after.png"), &png).expect("saved");
	client.cancel().await.expect("closes");
	eprintln!(
		"session took {:?}; screenshots in {}",
		started.elapsed(),
		shots.display()
	);
}
