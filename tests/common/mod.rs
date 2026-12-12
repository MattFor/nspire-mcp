//! Simulated calculators behind the real server, and a client talking to it over an in-memory transport.

#![allow(dead_code, missing_docs)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use nspire_link::{Calculator, Device, Options, TimeSource};
use nspire_mcp::{Backend, Limits, NspireServer};
use nspire_sim::{Model, SimCalculator, Timestamps};
use nspired::{ConnectError, DeviceState, DeviceSummary, Selector};
use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::{RoleClient, RunningService};
use serde_json::{Value, json};

/// File times of the simulated calculators: 2025-11-17T17:20:00Z.
pub const EPOCH: u32 = 1_763_400_000;

/// One simulated calculator as the daemon would report it. The first two hex digits of `id` must be the
/// model's product ID (`1C` CX II CAS family, `10` CX), as on real handhelds.
#[derive(Clone)]
pub struct SimDevice {
	pub sim: SimCalculator,
	pub summary: DeviceSummary,
	/// Once opened, the calculator stops answering until `sim.release()`, in real time.
	pub hold_after_open: Arc<AtomicBool>,
}

impl SimDevice {
	pub fn new(model: Model, port: &str, id: &str) -> SimDevice {
		let profile = model.profile().with_device_id(id);
		let summary = DeviceSummary {
			id: Some(id.to_owned()),
			port: port.to_owned(),
			name: profile.name.clone(),
			model: Some(model.label().to_owned()),
			os_version: None,
			state: DeviceState::Ready,
			message: None,
			mount: Some(PathBuf::from(format!("/run/media/user/{}", profile.name))),
			product_id: profile.usb_product_id,
		};
		let sim = SimCalculator::new(profile);
		sim.set_timestamps(Timestamps::Calendar(EPOCH));
		SimDevice {
			sim,
			summary,
			hold_after_open: Arc::default(),
		}
	}
}

/// Calculators from the simulator, selected with nspired's own rules.
#[derive(Clone)]
pub struct SimBackend {
	pub devices: Vec<SimDevice>,
}

impl Backend for SimBackend {
	fn list_devices(&self) -> Result<Vec<DeviceSummary>, ConnectError> {
		Ok(self.devices.iter().map(|d| d.summary.clone()).collect())
	}

	fn connect(&self, selector: &Selector) -> Result<Box<dyn Calculator>, ConnectError> {
		let list = self.list_devices()?;
		let d = nspired::select(&list, selector)?;
		if let Some(e) = nspired::state_error(d) {
			return Err(e);
		}
		let dev = self.devices.iter().find(|x| x.summary.port == d.port).expect("listed");
		let transport = dev.sim.reopen().map_err(|e| ConnectError::Link(e.into()))?;
		let opts = Options {
			time: TimeSource::Fixed(EPOCH),
			..Options::default()
		};
		let calc = Device::connect_with(transport, opts)?;
		if dev.hold_after_open.load(Ordering::Relaxed) {
			dev.sim.hold();
		}
		Ok(Box::new(calc))
	}
}

/// A CX II-T CAS on usb:1-1.
pub fn cx2() -> SimDevice {
	SimDevice::new(Model::NspireCx2TCas, "usb:1-1", "1C04AB1234567890ABCDEF01234")
}

/// A classic CX on usb:1-2.
pub fn cx() -> SimDevice {
	SimDevice::new(Model::NspireCx, "usb:1-2", "1001CD123456789012345678")
}

pub type Client = RunningService<RoleClient, ()>;

/// The server over `devices`, and a client connected to it.
pub async fn start(devices: &[SimDevice]) -> Client {
	start_with(devices, Limits::default()).await
}

/// [`start`] with other limits.
pub async fn start_with(devices: &[SimDevice], limits: Limits) -> Client {
	let (server_io, client_io) = tokio::io::duplex(1 << 20);
	let server = NspireServer::new(SimBackend {
		devices: devices.to_vec(),
	})
	.with_limits(limits);
	tokio::spawn(async move {
		if let Ok(running) = server.serve(server_io).await {
			let _ = running.waiting().await;
		}
	});
	().serve(client_io).await.expect("client connects")
}

pub async fn call(client: &Client, tool: &str, args: Value) -> CallToolResult {
	let mut params = CallToolRequestParams::new(tool.to_owned());
	if let Value::Object(m) = args {
		params = params.with_arguments(m);
	}
	client.call_tool(params).await.expect("the call reaches the server")
}

pub fn text(r: &CallToolResult) -> String {
	r.content
		.iter()
		.filter_map(|c| c.as_text().map(|t| t.text.clone()))
		.collect::<Vec<_>>()
		.join("\n")
}

/// The structured result of a successful call.
pub async fn ok(client: &Client, tool: &str, args: Value) -> Value {
	let r = call(client, tool, args.clone()).await;
	assert_ne!(r.is_error, Some(true), "{tool} {args} failed: {}", text(&r));
	r.structured_content.clone().unwrap_or(Value::Null)
}

/// The message of a failed call.
pub async fn err(client: &Client, tool: &str, args: Value) -> String {
	let r = call(client, tool, args.clone()).await;
	assert_eq!(
		r.is_error,
		Some(true),
		"{tool} {args} should fail, got {:?}",
		r.structured_content
	);
	text(&r)
}

pub fn no_args() -> Value {
	json!({})
}

/// Wait until a request reached `sim`, off the runtime's thread.
pub async fn reached(sim: &SimCalculator) {
	let sim = sim.clone();
	tokio::task::spawn_blocking(move || {
		let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
		while sim.frames().is_empty() {
			assert!(
				std::time::Instant::now() < deadline,
				"no request reached the calculator"
			);
			std::thread::sleep(std::time::Duration::from_millis(5));
		}
	})
	.await
	.expect("waited");
}

/// A client that writes JSON-RPC by hand, for what the rmcp client always does (it sends a progress token with
/// every request).
pub struct Raw {
	lines: tokio::io::Lines<tokio::io::BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>>,
	out: tokio::io::WriteHalf<tokio::io::DuplexStream>,
	next: u64,
}

impl Raw {
	/// The server over `devices`, initialised.
	pub async fn start(devices: &[SimDevice]) -> Raw {
		use tokio::io::AsyncBufReadExt;
		let (server_io, client_io) = tokio::io::duplex(1 << 20);
		let server = NspireServer::new(SimBackend {
			devices: devices.to_vec(),
		});
		tokio::spawn(async move {
			if let Ok(running) = server.serve(server_io).await {
				let _ = running.waiting().await;
			}
		});
		let (r, out) = tokio::io::split(client_io);
		let mut raw = Raw {
			lines: tokio::io::BufReader::new(r).lines(),
			out,
			next: 1,
		};
		let init = json!({
			"protocolVersion": "2025-06-18",
			"capabilities": {},
			"clientInfo": { "name": "raw", "version": "0" },
		});
		raw.request("initialize", init).await;
		raw.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
			.await;
		raw
	}

	async fn send(&mut self, v: Value) {
		use tokio::io::AsyncWriteExt;
		let mut line = v.to_string();
		line.push('\n');
		self.out.write_all(line.as_bytes()).await.expect("sent");
	}

	/// Send a request; returns the notifications that came before its answer, and the answer.
	pub async fn request(&mut self, method: &str, params: Value) -> (Vec<Value>, Value) {
		let id = self.next;
		self.next += 1;
		self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
			.await;
		let mut notes = Vec::new();
		loop {
			let line = self.lines.next_line().await.expect("readable").expect("an answer");
			let v: Value = serde_json::from_str(&line).expect("JSON");
			if v["id"] == id {
				return (notes, v);
			}
			notes.push(v);
		}
	}
}
