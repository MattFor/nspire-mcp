//! The MCP tools.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, TryLockError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use nspire_link::{Battery, Calculator, DirEntry, EntryKind, Error as LinkError, Family, Key, Progress, keys};
use nspired::{DeviceState, Selector};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
	CallToolResult, ContentBlock, Implementation, ProgressNotificationParam, ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{Json, RoleServer, ServerHandler, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::backend::Backend;
use crate::errors::Stop;
use crate::preview::Preview;
use crate::{errors, local, paths};

/// Most keys one `press_keys` call presses: keys go 250 ms apart, so a call ends well within [`Limits::budget`].
const MAX_KEYS: usize = 150;
/// Longest text one `type_text` call types, as [`MAX_KEYS`].
const MAX_TEXT: usize = 150;
/// Longest document name `write_notes` derives from a title, in characters.
const MAX_TITLE_NAME: usize = 60;

const INSTRUCTIONS: &str = "Tools for a TI-Nspire handheld connected to this computer over USB. Calculator paths \
	are absolute (/ is \"My Documents\") and documents are .tns files. Typical loop: write_python_program, then \
	press_keys to open and run it, then screenshot (the screen can take seconds to update); ESC closes dialogs and \
	menus. Rules: never try to end Press-to-Test (exam mode) or change exam settings; delete or overwrite only what \
	the user asked for or what you created; local files are read and written only at the absolute paths you pass.";

const TYPEABLE: &str = "ASCII letters, digits, space, newline, tab, = < > ( ) , . : ; ? ' \" $ | ^ / * - + π θ";

/// How long a tool call may take. MCP clients often give up after 60 s, and a client that gives up does not stop
/// the call: so every call ends sooner, with an error that says why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
	/// A call stops when the calculator has said nothing this long (TI's own software waits up to 62 s).
	pub silence: Duration,
	/// A call stops this long after it came in, unless it is a file transfer whose data has started to move: that
	/// runs while data moves.
	pub budget: Duration,
	/// How long a call waits for the one before it (calls run one at a time).
	pub queue: Duration,
}

impl Default for Limits {
	fn default() -> Limits {
		Limits {
			silence: Duration::from_secs(40),
			budget: Duration::from_secs(50),
			queue: Duration::from_secs(8),
		}
	}
}

/// The MCP server: one tool per calculator operation, over a [`Backend`].
///
/// Each tool call opens the calculator, does its work and closes it again, so the handheld stays available to
/// the daemon's mount and other programs between calls. Calls are serialised and bounded by [`Limits`].
#[derive(Clone)]
pub struct NspireServer {
	backend: Arc<dyn Backend>,
	lock: Arc<Mutex<()>>,
	limits: Limits,
}

/// One tool call: what may end it early.
#[derive(Clone)]
struct Call {
	started: Instant,
	limits: Limits,
	/// Set once a file transfer's data moves: from then on only silence and a cancel stop the call.
	moving: Arc<AtomicBool>,
	cancelled: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl Call {
	/// Why the call must stop now, after `quiet` without a word from the calculator.
	fn stop(&self, quiet: Duration) -> Option<Stop> {
		if (self.cancelled)() {
			Some(Stop::Cancelled)
		} else if quiet >= self.limits.silence {
			Some(Stop::Silent(self.limits.silence))
		} else if !self.moving.load(Ordering::Relaxed) && self.started.elapsed() >= self.limits.budget {
			Some(Stop::TooLong(self.limits.budget))
		} else {
			None
		}
	}
}

/// How often a call waiting for the one before it looks again.
const QUEUE_POLL: Duration = Duration::from_millis(20);
/// Least time between two progress notifications of a transfer (the last one always goes).
const PROGRESS_EVERY: Duration = Duration::from_secs(1);

impl NspireServer {
	/// A server over `backend`.
	pub fn new(backend: impl Backend) -> NspireServer {
		NspireServer {
			backend: Arc::new(backend),
			lock: Arc::new(Mutex::new(())),
			limits: Limits::default(),
		}
	}

	/// The same server with other limits.
	#[must_use]
	pub fn with_limits(mut self, limits: Limits) -> NspireServer {
		self.limits = limits;
		self
	}

	/// A call bounded by [`Limits`].
	fn call(&self, ctx: &RequestContext<RoleServer>) -> Call {
		let ct = ctx.ct.clone();
		Call {
			started: Instant::now(),
			limits: self.limits,
			moving: Arc::default(),
			cancelled: Arc::new(move || ct.is_cancelled()),
		}
	}

	/// Run `f` on a blocking thread with exclusive use of the backend, once the call before it ended.
	async fn blocking<T: Send + 'static>(
		&self,
		call: Call,
		f: impl FnOnce(&dyn Backend) -> Result<T, String> + Send + 'static,
	) -> Result<T, String> {
		let backend = self.backend.clone();
		let lock = self.lock.clone();
		tokio::task::spawn_blocking(move || {
			let _guard = loop {
				match lock.try_lock() {
					Ok(g) => break g,
					Err(TryLockError::Poisoned(p)) => break p.into_inner(),
					Err(TryLockError::WouldBlock) => {}
				}
				if (call.cancelled)() {
					return Err(errors::stopped(Stop::Cancelled));
				}
				if call.started.elapsed() >= call.limits.queue {
					return Err(errors::queued(call.limits.queue));
				}
				std::thread::sleep(QUEUE_POLL);
			};
			f(backend.as_ref())
		})
		.await
		.map_err(|e| format!("internal error: {e}"))?
	}

	/// Open the calculator `device` names and run `f` on it, stopping it at `call`'s limits. A failure of `f`
	/// comes with the stop that caused it, if one did.
	async fn on_calc<T: Send + 'static>(
		&self,
		call: Call,
		device: Option<String>,
		f: impl FnOnce(&mut dyn Calculator) -> Result<T, String> + Send + 'static,
	) -> Result<T, (String, Option<Stop>)> {
		self.blocking(call.clone(), move |backend| {
			let mut calc = backend
				.connect(&Selector::from_option(device.as_deref()))
				.map_err(errors::connect)?;
			let why = Arc::new(OnceLock::new());
			let w = Arc::clone(&why);
			calc.set_cancel(Some(Arc::new(move |quiet| {
				call.stop(quiet).map(|s| w.set(s)).is_some()
			})));
			Ok(f(calc.as_mut()).map_err(|e| (e, why.get().copied())))
		})
		.await
		.map_err(|e| (e, None))?
	}

	/// [`NspireServer::on_calc`], where a stop replaces the error it caused.
	async fn with_calc<T: Send + 'static>(
		&self,
		call: Call,
		device: Option<String>,
		f: impl FnOnce(&mut dyn Calculator) -> Result<T, String> + Send + 'static,
	) -> Result<T, String> {
		self.on_calc(call, device, f)
			.await
			.map_err(|(e, stop)| stop.map_or(e, errors::stopped))
	}

	/// Write or read a file on the calculator `device` names: `f` gets the progress callback, which the driver
	/// calls first when the data starts to move. From then on the budget no longer applies, and a client that asked
	/// for progress (`_meta.progressToken`) gets `notifications/progress` in bytes, at most one a second, all
	/// before the result.
	async fn transfer<T: Send + 'static>(
		&self,
		ctx: &RequestContext<RoleServer>,
		device: Option<String>,
		f: impl FnOnce(&mut dyn Calculator, &mut dyn FnMut(Progress)) -> Result<T, String> + Send + 'static,
	) -> Result<T, String> {
		let call = self.call(ctx);
		let moving = Arc::clone(&call.moving);
		// The USB thread never waits for the client: notifications go out from here, in order.
		let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Progress>();
		let sent = ctx.meta.get_progress_token().map(|token| {
			let peer = ctx.peer.clone();
			tokio::spawn(async move {
				while let Some(p) = rx.recv().await {
					let n = ProgressNotificationParam::new(token.clone(), p.done as f64).with_total(p.total as f64);
					if peer.notify_progress(n).await.is_err() {
						break;
					}
				}
			})
		});
		let mut last: Option<Instant> = None;
		let mut progress = move |p: Progress| {
			moving.store(true, Ordering::Relaxed);
			if p.done < p.total && last.is_some_and(|t| t.elapsed() < PROGRESS_EVERY) {
				return;
			}
			last = Some(Instant::now());
			let _ = tx.send(p);
		};
		let r = self.with_calc(call, device, move |c| f(c, &mut progress)).await;
		if let Some(t) = sent {
			let _ = t.await;
		}
		r
	}

	/// Press `keys` on the calculator `device` names. A failure says how many went to the handheld, so that
	/// they are not sent twice.
	async fn press(
		&self,
		ctx: &RequestContext<RoleServer>,
		device: Option<String>,
		keys: Vec<Key>,
	) -> Result<Json<Pressed>, String> {
		let n = keys.len();
		let tried = Arc::new(AtomicUsize::new(0));
		let t = Arc::clone(&tried);
		self.on_calc(self.call(ctx), device, move |c| {
			for &k in &keys {
				t.fetch_add(1, Ordering::Relaxed);
				c.send_key(k).map_err(errors::link)?;
			}
			Ok(Json(Pressed { pressed: n }))
		})
		.await
		.map_err(|(e, stop)| match tried.load(Ordering::Relaxed) {
			0 => stop.map_or(e, errors::stopped),
			i => errors::keys_cut(&stop.map_or(e, errors::why), i, n),
		})
	}
}

// ----- parameters -----

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DeviceArgs {
	/// Calculator: index, USB port, ID or name from list_calculators. Omit when only one is connected.
	device: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReadArgs {
	/// Calculator path of the document, e.g. "/School/notes.tns".
	path: String,
	/// One page, e.g. "1.2" (stored variables come only without it).
	page: Option<String>,
	/// Everything, however long (with page: all of that page). Without it a long reply is cut.
	#[serde(default)]
	full: bool,
	/// Calculator: index, USB port, ID or name from list_calculators. Omit when only one is connected.
	device: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ListArgs {
	/// Folder to list, e.g. "/" or "/School".
	#[serde(default = "root")]
	path: String,
	/// Also list every folder below it.
	#[serde(default)]
	recursive: bool,
	/// Calculator: index, USB port, ID or name from list_calculators. Omit when only one is connected.
	device: Option<String>,
}

fn root() -> String {
	"/".into()
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PathArgs {
	/// Calculator path, e.g. "/School" or "/School/notes.tns".
	path: String,
	/// Calculator: index, USB port, ID or name from list_calculators. Omit when only one is connected.
	device: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DownloadArgs {
	/// Calculator path of the file, e.g. "/School/notes.tns".
	path: String,
	/// Absolute local path to save to, or an existing local folder to save into under the calculator name.
	local_path: String,
	/// Replace an existing local file.
	#[serde(default)]
	overwrite: bool,
	/// Calculator: index, USB port, ID or name from list_calculators. Omit when only one is connected.
	device: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UploadArgs {
	/// Absolute local path of a .tns document.
	local_path: String,
	/// An existing calculator folder (the document keeps its name), or the full target path ending in .tns.
	#[serde(default = "root")]
	remote_path: String,
	/// Replace an existing document.
	#[serde(default)]
	overwrite: bool,
	/// Calculator: index, USB port, ID or name from list_calculators. Omit when only one is connected.
	device: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PythonArgs {
	/// Program name: letters, digits and _, not starting with a digit. Names the document and the import.
	name: String,
	/// Python source code.
	source: String,
	/// Calculator folder to save in. Default "/" for programs and "/PyLib" for modules.
	folder: Option<String>,
	/// Save as a module in /PyLib (created if missing) so other programs can import it.
	#[serde(default)]
	module: bool,
	/// Replace an existing document of the same name.
	#[serde(default)]
	overwrite: bool,
	/// Calculator: index, USB port, ID or name from list_calculators. Omit when only one is connected.
	device: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NotesArgs {
	/// Title: the first line of the page, and the document name.
	title: String,
	/// Body text; each line becomes a paragraph.
	text: String,
	/// Calculator folder to save in.
	#[serde(default = "root")]
	folder: String,
	/// Replace an existing document of the same name.
	#[serde(default)]
	overwrite: bool,
	/// Calculator: index, USB port, ID or name from list_calculators. Omit when only one is connected.
	device: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MoveArgs {
	/// Current calculator path.
	from: String,
	/// New calculator path (full path, including the name).
	to: String,
	/// Calculator: index, USB port, ID or name from list_calculators. Omit when only one is connected.
	device: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CopyArgs {
	/// Calculator path of the document to copy.
	from: String,
	/// Full calculator path of the copy, ending in .tns.
	to: String,
	/// Replace an existing document at `to`.
	#[serde(default)]
	overwrite: bool,
	/// Calculator: index, USB port, ID or name from list_calculators. Omit when only one is connected.
	device: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct KeysArgs {
	/// Key names in the order to press them, e.g. ["HOME", "DOWN", "ENTER"].
	#[schemars(length(min = 1, max = 150))]
	keys: Vec<String>,
	/// Calculator: index, USB port, ID or name from list_calculators. Omit when only one is connected.
	device: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TextArgs {
	/// Text to type.
	#[schemars(length(min = 1, max = 150))]
	text: String,
	/// Calculator: index, USB port, ID or name from list_calculators. Omit when only one is connected.
	device: Option<String>,
}

// ----- results -----

/// Connected calculators.
#[derive(Debug, Serialize, JsonSchema)]
struct Calculators {
	/// One entry per calculator, in index order.
	calculators: Vec<CalculatorSummary>,
}

/// A connected calculator.
#[derive(Debug, Serialize, JsonSchema)]
struct CalculatorSummary {
	/// Position in this list; a valid `device` value.
	index: usize,
	/// USB port, e.g. "usb:1-9"; a valid `device` value.
	port: String,
	/// Unique calculator ID, once the calculator has been opened.
	id: Option<String>,
	/// Calculator name (or the USB product name until it has been opened).
	name: String,
	/// Model, e.g. "TI-Nspire CX II-T CAS", once opened.
	model: Option<String>,
	/// OS version, once opened.
	os_version: Option<String>,
	/// ready, available or opening: usable. leased: held by TI's software. Otherwise see `message`.
	state: String,
	/// What is wrong and how to fix it, when the calculator is not usable.
	message: Option<String>,
	/// Where the nspired daemon mounted it as a folder, if it did.
	mount: Option<String>,
}

/// Device information.
#[derive(Debug, Serialize, JsonSchema)]
struct Info {
	/// Calculator name.
	name: String,
	/// Unique calculator ID.
	id: String,
	/// Model, e.g. "TI-Nspire CX II-T CAS".
	model: String,
	/// Whether the model has a computer algebra system.
	cas: bool,
	/// Operating system version, e.g. "6.4.0.74".
	os_version: String,
	/// Free storage in bytes.
	free_storage: u64,
	/// Total storage in bytes.
	total_storage: u64,
	/// Free RAM in bytes.
	free_ram: u64,
	/// Total RAM in bytes.
	total_ram: u64,
	/// "ok", "low" or "unknown".
	battery: String,
	/// Whether the battery is charging.
	charging: bool,
	/// Screen width in pixels.
	screen_width: u16,
	/// Screen height in pixels.
	screen_height: u16,
	/// "cx_ii" (CX II family: Python available) or "classic" (earlier models).
	family: String,
}

/// A folder listing.
#[derive(Debug, Serialize, JsonSchema)]
struct Listing {
	/// The folder listed.
	path: String,
	/// Its entries (and, when recursive, everything below), folders before their contents.
	entries: Vec<Entry>,
}

/// A file or folder.
#[derive(Debug, Serialize, JsonSchema)]
struct Entry {
	/// Full calculator path.
	path: String,
	/// "file" or "folder".
	kind: Kind,
	/// Size in bytes (0 for folders).
	size: u64,
	/// Last modification time (UTC, ISO 8601), or null when the calculator's clock was not set.
	modified: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Kind {
	File,
	Folder,
}

/// A file copied to this computer.
#[derive(Debug, Serialize, JsonSchema)]
struct Downloaded {
	/// Calculator path it came from.
	path: String,
	/// Where it was saved.
	local_path: String,
	/// Size in bytes.
	size: u64,
}

/// A document saved on the calculator.
#[derive(Debug, Serialize, JsonSchema)]
struct Written {
	/// Its calculator path.
	path: String,
	/// Size in bytes.
	size: u64,
	/// Whether it replaced an existing document.
	replaced: bool,
}

/// A path that was created or deleted.
#[derive(Debug, Serialize, JsonSchema)]
struct Done {
	/// The calculator path.
	path: String,
}

/// A document or folder that was moved or copied.
#[derive(Debug, Serialize, JsonSchema)]
struct Moved {
	/// Source path.
	from: String,
	/// Target path.
	to: String,
}

/// Keys sent to the handheld.
#[derive(Debug, Serialize, JsonSchema)]
struct Pressed {
	/// Number of key presses sent.
	pressed: usize,
}

/// Key names.
#[derive(Debug, Serialize, JsonSchema)]
struct KeyList {
	/// Every name press_keys accepts (case-insensitive), in keypad order.
	keys: Vec<String>,
	/// What type_text can type.
	type_text_characters: String,
}

// ----- helpers -----

/// `2025-11-17T17:20:00Z`.
fn iso8601(t: SystemTime) -> Option<String> {
	let secs = i64::try_from(t.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()?;
	let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
	// Howard Hinnant's civil_from_days.
	let z = days + 719_468;
	let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
	let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
	let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
	let mp = (5 * doy + 2) / 153;
	let day = doy - (153 * mp + 2) / 5 + 1;
	let month = if mp < 10 { mp + 3 } else { mp - 9 };
	let year = yoe + era * 400 + i64::from(month <= 2);
	Some(format!(
		"{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
		rem / 3600,
		rem % 3600 / 60,
		rem % 60
	))
}

fn entry(path: String, e: &DirEntry) -> Entry {
	Entry {
		path,
		kind: match e.kind {
			EntryKind::File => Kind::File,
			EntryKind::Directory => Kind::Folder,
		},
		size: e.size,
		modified: e.modified.and_then(iso8601),
	}
}

fn walk(calc: &mut dyn Calculator, dir: &str, recursive: bool, out: &mut Vec<Entry>) -> Result<(), String> {
	for e in calc.list_dir(dir).map_err(errors::link)? {
		let path = paths::join(dir, &e.name);
		let is_dir = e.kind == EntryKind::Directory;
		out.push(entry(path.clone(), &e));
		if recursive && is_dir {
			walk(calc, &path, true, out)?;
		}
	}
	Ok(())
}

/// The entry at `path`, or `None` if nothing is there.
fn stat(calc: &mut dyn Calculator, path: &str) -> Result<Option<DirEntry>, String> {
	match calc.stat(path) {
		Ok(e) => Ok(Some(e)),
		Err(LinkError::NotFound(_)) => Ok(None),
		Err(e) => Err(errors::link(e)),
	}
}

/// Write a new document at `path` (normalised), replacing an existing one only with `overwrite`.
fn put(
	calc: &mut dyn Calculator,
	path: &str,
	data: &[u8],
	overwrite: bool,
	progress: &mut dyn FnMut(Progress),
) -> Result<Written, String> {
	paths::guard(path)?;
	let replaced = match stat(calc, path)? {
		Some(e) if e.kind == EntryKind::Directory => return Err(format!("{path} is a folder.")),
		Some(_) if !overwrite => {
			return Err(format!(
				"{path} already exists on the calculator. Pass overwrite: true to replace it (only if the user \
				 agrees or you created it), or choose another name."
			));
		}
		Some(_) => true,
		None => false,
	};
	calc.write_file(path, data, progress).map_err(|e| match e {
		LinkError::NotFound(_) => format!(
			"The folder {} does not exist on the calculator. Create it with create_folder first.",
			paths::parent(path)
		),
		e => errors::link(e),
	})?;
	Ok(Written {
		path: path.to_owned(),
		size: data.len() as u64,
		replaced,
	})
}

/// The document name `write_notes` uses for `title`.
fn notes_name(title: &str) -> Result<String, String> {
	let title = title.trim();
	let title = title
		.get(title.len().saturating_sub(4)..)
		.filter(|ext| ext.eq_ignore_ascii_case(".tns"))
		.map_or(title, |_| &title[..title.len() - 4]);
	let name: String = title
		.chars()
		.map(|c| {
			if c == '/' || c.is_control() || nspire_link::path::FORBIDDEN.contains(&c) {
				'_'
			} else {
				c
			}
		})
		.take(MAX_TITLE_NAME)
		.collect();
	let name = name.trim();
	if name.is_empty() || name == "." || name == ".." {
		return Err("The title names the document; give a title with at least one letter or digit.".into());
	}
	Ok(format!("{name}.tns"))
}

fn keys_by_name(names: &[String]) -> Result<Vec<Key>, String> {
	if names.len() > MAX_KEYS {
		return Err(format!(
			"{} keys in one call; send at most {MAX_KEYS} and take a screenshot in between.",
			names.len()
		));
	}
	let unknown: Vec<&str> = names
		.iter()
		.filter(|n| keys::by_name(n.trim()).is_none())
		.map(String::as_str)
		.collect();
	if !unknown.is_empty() {
		return Err(format!(
			"Unknown key name(s): {}. Names are like ESC, ENTER, HOME, MENU, UP, A, ZERO, CTRL_S; list_keys lists \
			 all of them. To type text use type_text. Nothing was pressed.",
			unknown.join(", ")
		));
	}
	Ok(names.iter().filter_map(|n| keys::by_name(n.trim())).collect())
}

fn state_name(s: DeviceState) -> String {
	serde_json::to_value(s)
		.ok()
		.and_then(|v| v.as_str().map(str::to_owned))
		.unwrap_or_default()
}

// ----- tools -----

#[tool_router]
impl NspireServer {
	#[tool(
		description = "List the TI-Nspire calculators connected to this computer, with the index, USB port, ID and \
		               name that the `device` parameter of the other tools accepts. A calculator that cannot be used \
		               has a `message` saying why and how to fix it. Only needed when several calculators are \
		               connected or a tool reports a connection problem.",
		annotations(title = "List calculators", read_only_hint = true, open_world_hint = false)
	)]
	async fn list_calculators(&self, ctx: RequestContext<RoleServer>) -> Result<Json<Calculators>, String> {
		let list = self
			.blocking(self.call(&ctx), |b| b.list_devices().map_err(errors::connect))
			.await?;
		Ok(Json(Calculators {
			calculators: list
				.into_iter()
				.enumerate()
				.map(|(index, d)| CalculatorSummary {
					index,
					port: d.port,
					id: d.id,
					name: d.name,
					model: d.model,
					os_version: d.os_version,
					state: state_name(d.state),
					message: d.message,
					mount: d.mount.map(|m| m.display().to_string()),
				})
				.collect(),
		}))
	}

	#[tool(
		description = "Model, OS version, name, ID, free and total storage and RAM, battery and screen size of the \
		               calculator.",
		annotations(title = "Calculator info", read_only_hint = true, open_world_hint = false)
	)]
	async fn calculator_info(
		&self,
		Parameters(a): Parameters<DeviceArgs>,
		ctx: RequestContext<RoleServer>,
	) -> Result<Json<Info>, String> {
		let i = self
			.with_calc(self.call(&ctx), a.device, |c| c.info().map_err(errors::link))
			.await?;
		let v = i.os_version;
		Ok(Json(Info {
			name: i.name,
			id: i.id,
			model: i.model,
			cas: i.cas,
			os_version: format!("{}.{}.{}.{}", v.major, v.minor, v.patch, v.build),
			free_storage: i.free_storage,
			total_storage: i.total_storage,
			free_ram: i.free_ram,
			total_ram: i.total_ram,
			battery: match i.battery {
				Battery::Ok => "ok",
				Battery::Low => "low",
				Battery::Unknown(_) => "unknown",
			}
			.into(),
			charging: i.charging,
			screen_width: i.lcd_width,
			screen_height: i.lcd_height,
			family: match i.family {
				Family::CxII => "cx_ii",
				Family::Classic => "classic",
			}
			.into(),
		}))
	}

	#[tool(
		description = "List the documents and folders in a calculator folder. Paths are absolute; / is the \
		               handheld's \"My Documents\". With recursive: true, everything below the folder is listed too.",
		annotations(title = "List files", read_only_hint = true, open_world_hint = false)
	)]
	async fn list_files(
		&self,
		Parameters(a): Parameters<ListArgs>,
		ctx: RequestContext<RoleServer>,
	) -> Result<Json<Listing>, String> {
		let path = paths::normalise(&a.path);
		self.with_calc(self.call(&ctx), a.device, move |c| {
			let mut entries = Vec::new();
			walk(c, &path, a.recursive, &mut entries)?;
			Ok(Json(Listing { path, entries }))
		})
		.await
	}

	#[tool(
		description = "Read a .tns document on the calculator and return what it contains, page by page: Notes \
		               text, Python, Lua and TI-Basic source, Calculator history, spreadsheet cells and stored \
		               variables. Graphs and statistics pages are named but not rendered. Password-protected \
		               documents are refused. A long reply is cut (truncated says what was left out and how to get \
		               it); pass page for one page, full: true for everything.",
		annotations(title = "Read document", read_only_hint = true, open_world_hint = false)
	)]
	async fn read_document(
		&self,
		Parameters(a): Parameters<ReadArgs>,
		ctx: RequestContext<RoleServer>,
	) -> Result<Json<Preview>, String> {
		let path = paths::normalise(&a.path);
		let (path, data) = self
			.transfer(&ctx, a.device, move |c, progress| {
				let data = c.read_file(&path, progress).map_err(errors::link)?;
				Ok((path, data))
			})
			.await?;
		let doc = nspire_tns::Document::read(&data).map_err(|e| format!("{path}: {e}"))?;
		let mut preview = Preview::new(path, data.len() as u64, &doc);
		if let Some(page) = &a.page {
			preview.only_page(page)?;
		}
		if !a.full {
			preview.cap(crate::preview::CAP);
		}
		Ok(Json(preview))
	}

	#[tool(
		description = "Copy a file from the calculator to this computer, unchanged. local_path must be absolute; if \
		               it is an existing folder, the file is saved inside it under its calculator name. An existing \
		               local file is replaced only with overwrite: true. Nothing else on this computer is touched.",
		annotations(title = "Download file", read_only_hint = false, open_world_hint = false)
	)]
	async fn download_file(
		&self,
		Parameters(a): Parameters<DownloadArgs>,
		ctx: RequestContext<RoleServer>,
	) -> Result<Json<Downloaded>, String> {
		let path = paths::normalise(&a.path);
		let target = local::target(local::absolute(&a.local_path)?, paths::name(&path));
		local::check(&target, a.overwrite)?;
		self.transfer(&ctx, a.device, move |c, progress| {
			let data = c.read_file(&path, progress).map_err(errors::link)?;
			local::write(&target, &data, a.overwrite)?;
			Ok(Json(Downloaded {
				path,
				local_path: target.display().to_string(),
				size: data.len() as u64,
			}))
		})
		.await
	}

	#[tool(
		description = "Send a .tns document from this computer to the calculator, unchanged. local_path is the \
		               absolute path of the document; remote_path is an existing calculator folder (the document \
		               keeps its name) or the full target path ending in .tns. An existing document is replaced only \
		               with overwrite: true. For Python source or plain text use write_python_program or write_notes.",
		annotations(title = "Upload file", read_only_hint = false, open_world_hint = false)
	)]
	async fn upload_file(
		&self,
		Parameters(a): Parameters<UploadArgs>,
		ctx: RequestContext<RoleServer>,
	) -> Result<Json<Written>, String> {
		let local = local::absolute(&a.local_path)?;
		let file_name = local
			.file_name()
			.map(|n| n.to_string_lossy().into_owned())
			.unwrap_or_default();
		let ext = local
			.extension()
			.map(|e| e.to_string_lossy().to_ascii_lowercase())
			.unwrap_or_default();
		match ext.as_str() {
			"tns" => {}
			"py" => return Err("This is Python source: read it and pass it to write_python_program.".into()),
			"txt" | "md" => return Err("This is a text file: read it and pass it to write_notes.".into()),
			_ => return Err(format!("{file_name}: calculators store only .tns documents.")),
		}
		let data = local::read(&local)?;
		if let Err(e @ nspire_tns::Error::NotTns(_)) = nspire_tns::Document::read(&data) {
			return Err(format!("{}: {e}", local.display()));
		}
		let remote = paths::normalise(&a.remote_path);
		self.transfer(&ctx, a.device, move |c, progress| {
			let target = match stat(c, &remote)? {
				Some(e) if e.kind == EntryKind::Directory => paths::join(&remote, &file_name),
				_ => remote,
			};
			put(c, &target, &data, a.overwrite, progress).map(Json)
		})
		.await
	}

	#[tool(
		description = "Turn Python source into a TI-Nspire Python document and save it on the calculator as \
		               <folder>/<name>.tns, ready to open and run in the handheld's Python app. Python runs on the \
		               CX II family only (TI's MicroPython; modules such as math, random, time, ti_system, ti_plotlib \
		               and ti_draw; no pip packages). Prefer text output: a program that draws and then waits for \
		               a key (show_plot(), a get_key() loop) can stop the handheld answering over USB until a key is \
		               pressed on it. With module: true the document goes to /PyLib (created if \
		               missing) so other programs can import it by name. An existing document is replaced only with \
		               overwrite: true.",
		annotations(title = "Write Python program", read_only_hint = false, open_world_hint = false)
	)]
	async fn write_python_program(
		&self,
		Parameters(a): Parameters<PythonArgs>,
		ctx: RequestContext<RoleServer>,
	) -> Result<Json<Written>, String> {
		let folder = paths::normalise(a.folder.as_deref().unwrap_or(if a.module { "/PyLib" } else { "/" }));
		if a.module && folder != "/PyLib" {
			return Err(format!(
				"Python imports modules only from /PyLib; omit folder (or pass /PyLib) for a module, not {folder}."
			));
		}
		let stem = a.name.trim().strip_suffix(".py").unwrap_or(a.name.trim()).to_owned();
		let data = if a.module {
			nspire_tns::python_module(&stem, &a.source)
		} else {
			nspire_tns::python_program(&stem, &a.source)
		}
		.map_err(|e| e.to_string())?;
		let target = paths::join(&folder, &format!("{stem}.tns"));
		paths::guard(&target)?;
		self.transfer(&ctx, a.device, move |c, progress| {
			if a.module && stat(c, "/PyLib")?.is_none() {
				c.create_dir("/PyLib").map_err(errors::link)?;
			}
			put(c, &target, &data, a.overwrite, progress).map(Json)
		})
		.await
	}

	#[tool(
		description = "Create a Notes document from plain text and save it on the calculator as \
		               <folder>/<title>.tns (characters not allowed in names become _; the name keeps the first 60 \
		               characters of the title). The title is the first, \
		               title-styled line; each line of text becomes a paragraph. An existing document is replaced \
		               only with overwrite: true.",
		annotations(title = "Write Notes document", read_only_hint = false, open_world_hint = false)
	)]
	async fn write_notes(
		&self,
		Parameters(a): Parameters<NotesArgs>,
		ctx: RequestContext<RoleServer>,
	) -> Result<Json<Written>, String> {
		let target = paths::join(&paths::normalise(&a.folder), &notes_name(&a.title)?);
		paths::guard(&target)?;
		let data = nspire_tns::notes(a.title.trim(), &a.text).map_err(|e| e.to_string())?;
		self.transfer(&ctx, a.device, move |c, progress| {
			put(c, &target, &data, a.overwrite, progress).map(Json)
		})
		.await
	}

	#[tool(
		description = "Create a folder on the calculator. Its parent folder must exist.",
		annotations(
			title = "Create folder",
			read_only_hint = false,
			destructive_hint = false,
			open_world_hint = false
		)
	)]
	async fn create_folder(
		&self,
		Parameters(a): Parameters<PathArgs>,
		ctx: RequestContext<RoleServer>,
	) -> Result<Json<Done>, String> {
		let path = paths::normalise(&a.path);
		paths::guard(&path)?;
		self.with_calc(self.call(&ctx), a.device, move |c| {
			c.create_dir(&path).map_err(errors::link)?;
			Ok(Json(Done { path }))
		})
		.await
	}

	#[tool(
		description = "Delete a document from the calculator. This cannot be undone: delete only what the user asked \
		               you to delete or what you created yourself.",
		annotations(
			title = "Delete file",
			read_only_hint = false,
			destructive_hint = true,
			open_world_hint = false
		)
	)]
	async fn delete_file(
		&self,
		Parameters(a): Parameters<PathArgs>,
		ctx: RequestContext<RoleServer>,
	) -> Result<Json<Done>, String> {
		let path = paths::normalise(&a.path);
		self.with_calc(self.call(&ctx), a.device, move |c| {
			c.delete_file(&path).map_err(errors::link)?;
			Ok(Json(Done { path }))
		})
		.await
	}

	#[tool(
		description = "Delete an empty folder from the calculator. Folders with contents are refused; there is no \
		               recursive delete.",
		annotations(
			title = "Delete folder",
			read_only_hint = false,
			destructive_hint = true,
			open_world_hint = false
		)
	)]
	async fn delete_folder(
		&self,
		Parameters(a): Parameters<PathArgs>,
		ctx: RequestContext<RoleServer>,
	) -> Result<Json<Done>, String> {
		let path = paths::normalise(&a.path);
		if path == "/" {
			return Err("The root folder cannot be deleted.".into());
		}
		self.with_calc(self.call(&ctx), a.device, move |c| {
			c.delete_dir(&path).map_err(errors::link)?;
			Ok(Json(Done { path }))
		})
		.await
	}

	#[tool(
		description = "Move or rename a document or folder on the calculator. `to` is the full new path; it must \
		               not exist yet.",
		annotations(
			title = "Rename or move",
			read_only_hint = false,
			destructive_hint = false,
			open_world_hint = false
		)
	)]
	async fn rename(
		&self,
		Parameters(a): Parameters<MoveArgs>,
		ctx: RequestContext<RoleServer>,
	) -> Result<Json<Moved>, String> {
		let (from, to) = (paths::normalise(&a.from), paths::normalise(&a.to));
		paths::guard(&to)?;
		self.with_calc(self.call(&ctx), a.device, move |c| {
			c.rename(&from, &to).map_err(errors::link)?;
			Ok(Json(Moved { from, to }))
		})
		.await
	}

	#[tool(
		description = "Copy a document on the calculator to a new full path ending in .tns. An existing document at \
		               the target is replaced only with overwrite: true.",
		annotations(title = "Copy file", read_only_hint = false, open_world_hint = false)
	)]
	async fn copy_file(
		&self,
		Parameters(a): Parameters<CopyArgs>,
		ctx: RequestContext<RoleServer>,
	) -> Result<Json<Moved>, String> {
		let (from, to) = (paths::normalise(&a.from), paths::normalise(&a.to));
		paths::guard(&to)?;
		self.with_calc(self.call(&ctx), a.device, move |c| {
			c.copy_file(&from, &to, a.overwrite).map_err(|e| match e {
				LinkError::AlreadyExists(p) => {
					format!("{p} already exists on the calculator. Pass overwrite: true to replace it.")
				}
				e => errors::link(e),
			})?;
			Ok(Json(Moved { from, to }))
		})
		.await
	}

	#[tool(
		description = "Capture the calculator's screen as a PNG image: see what the handheld shows, check the result \
		               of key presses, read a dialog or a program's output.",
		annotations(title = "Screenshot", read_only_hint = true, open_world_hint = false)
	)]
	async fn screenshot(
		&self,
		Parameters(a): Parameters<DeviceArgs>,
		ctx: RequestContext<RoleServer>,
	) -> Result<CallToolResult, String> {
		let shot = self
			.with_calc(self.call(&ctx), a.device, |c| c.screenshot().map_err(errors::link))
			.await?;
		let png = shot
			.to_png()
			.map_err(|e| format!("cannot encode the screenshot: {e}"))?;
		Ok(CallToolResult::success(vec![
			ContentBlock::image(base64::engine::general_purpose::STANDARD.encode(png), "image/png"),
			ContentBlock::text(format!("{}x{} screen", shot.width, shot.height)),
		]))
	}

	#[tool(
		description = "Press keys on the handheld, in order, as if the user pressed them. Names are case-insensitive: \
		               ESC, ENTER, HOME (on/home), MENU, TAB, SHIFT_TAB, UP, DOWN, LEFT, RIGHT, CLICK (touchpad \
		               centre), BACKSPACE (del), VAR, CATALOG, A-Z, ZERO-NINE, PLUS, MINUS, TIMES, SLASH, POWER, \
		               EQUAL, LEFT_PAREN, RIGHT_PAREN, COMMA, POINT, NEG, SPACE, and Ctrl combinations as one name \
		               such as CTRL_S (the on-screen menus are more reliable than Ctrl shortcuts); list_keys lists all \
		               196. At most 150 keys per call. Keys go 250 ms apart, as TI's software sends them, so 150 keys \
		               take 38 s. Take a screenshot afterwards: the screen can take a few seconds to update. Never \
		               use keys to end Press-to-Test or change exam settings.",
		annotations(title = "Press keys", read_only_hint = false, open_world_hint = false)
	)]
	async fn press_keys(
		&self,
		Parameters(a): Parameters<KeysArgs>,
		ctx: RequestContext<RoleServer>,
	) -> Result<Json<Pressed>, String> {
		let keys = keys_by_name(&a.keys)?;
		if keys.is_empty() {
			return Err("No keys given.".into());
		}
		self.press(&ctx, a.device, keys).await
	}

	#[tool(
		description = "Type text on the handheld through its keypad, as if the user typed it, e.g. an expression or \
		               an answer to input(). Types ASCII letters, digits, space, newline, tab, = < > ( ) , . : ; ? ' \" \
		               $ | ^ / * - + π and θ; anything else (such as _ [ ] { } # !) is refused before a key is \
		               pressed. At most 150 characters, one key each, 250 ms apart: 150 characters take 38 s. To put \
		               a program on the calculator use write_python_program.",
		annotations(title = "Type text", read_only_hint = false, open_world_hint = false)
	)]
	async fn type_text(
		&self,
		Parameters(a): Parameters<TextArgs>,
		ctx: RequestContext<RoleServer>,
	) -> Result<Json<Pressed>, String> {
		let len = a.text.chars().count();
		if len == 0 || len > MAX_TEXT {
			return Err(format!("Give 1 to {MAX_TEXT} characters to type, not {len}."));
		}
		let keys = keys::text(&a.text).map_err(|e| {
			let at = a.text.chars().position(|c| c == e.0).unwrap_or(0);
			format!(
				"The keypad cannot type {:?} (character {} of the text). type_text types {TYPEABLE}. Nothing was \
				 typed; use press_keys or the handheld's catalog for other symbols.",
				e.0,
				at + 1
			)
		})?;
		self.press(&ctx, a.device, keys).await
	}

	#[tool(
		description = "List every key name press_keys accepts, and the characters type_text can type.",
		annotations(title = "List key names", read_only_hint = true, open_world_hint = false)
	)]
	async fn list_keys(&self) -> Json<KeyList> {
		Json(KeyList {
			keys: keys::ALL.iter().map(|(n, _)| (*n).to_owned()).collect(),
			type_text_characters: TYPEABLE.into(),
		})
	}
}

#[tool_handler]
impl ServerHandler for NspireServer {
	fn get_info(&self) -> ServerConfig {
		ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
			.with_server_info(
				Implementation::new(env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION")).with_title("TI-Nspire"),
			)
			.with_instructions(INSTRUCTIONS)
	}
}

#[cfg(test)]
mod tests {
	use std::time::Duration;

	use super::*;

	#[test]
	fn timestamps() {
		let t = |s| iso8601(UNIX_EPOCH + Duration::from_secs(s));
		assert_eq!(t(0).as_deref(), Some("1970-01-01T00:00:00Z"));
		assert_eq!(t(1_763_400_000).as_deref(), Some("2025-11-17T17:20:00Z"));
		assert_eq!(t(951_782_400).as_deref(), Some("2000-02-29T00:00:00Z"));
		assert_eq!(t(4_102_444_799).as_deref(), Some("2099-12-31T23:59:59Z"));
	}

	#[test]
	fn note_names() {
		assert_eq!(notes_name("Homework").as_deref(), Ok("Homework.tns"));
		assert_eq!(notes_name(" a/b: c? ").as_deref(), Ok("a_b_ c_.tns"));
		assert_eq!(notes_name("Done.TNS").as_deref(), Ok("Done.tns"));
		// The write_notes description promises this length.
		assert_eq!(MAX_TITLE_NAME, 60);
		assert_eq!(notes_name(&"x".repeat(70)), Ok(format!("{}.tns", "x".repeat(60))));
		assert_eq!(notes_name(&"x".repeat(100)).map(|n| n.len()), Ok(64));
		assert!(notes_name("  ").is_err());
		assert!(notes_name("..").is_err());
	}

	#[test]
	fn key_names() {
		assert_eq!(
			keys_by_name(&["esc".into(), " Enter ".into()]),
			Ok(vec![keys::ESC, keys::ENTER])
		);
		let e = keys_by_name(&["ESC".into(), "nope".into()]).unwrap_err();
		assert!(e.contains("nope") && e.contains("list_keys"), "{e}");
		assert!(keys_by_name(&vec!["ESC".to_owned(); MAX_KEYS + 1]).is_err());
	}
}
