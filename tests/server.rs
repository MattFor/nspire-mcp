//! Every tool, in process, against simulated calculators (a CX II-T CAS and a classic CX).

mod common;

use std::fs;

use base64::Engine as _;
use common::*;
use nspire_sim::{Fault, OpenRefusal, Phase};
use nspire_tns::{Document, PageContent};
use nspired::DeviceState;
use serde_json::json;

const TOOLS: [&str; 17] = [
	"calculator_info",
	"copy_file",
	"create_folder",
	"delete_file",
	"delete_folder",
	"download_file",
	"list_calculators",
	"list_files",
	"list_keys",
	"press_keys",
	"read_document",
	"rename",
	"screenshot",
	"type_text",
	"upload_file",
	"write_notes",
	"write_python_program",
];

fn python_source(doc: &[u8]) -> Option<String> {
	let doc = Document::read(doc).expect("a valid document");
	match &doc.problems[0].pages[0].panes[0].content {
		PageContent::Python { source, .. } => source.clone(),
		_ => None,
	}
}

// ----- tool list -----

#[tokio::test]
async fn tool_list_matches_snapshot() {
	let client = start(&[cx2()]).await;
	let mut tools = client.list_all_tools().await.expect("tools/list");
	tools.sort_by(|a, b| a.name.cmp(&b.name));
	let names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
	assert_eq!(names, TOOLS);

	let snapshot = serde_json::to_string_pretty(&tools).expect("serialisable") + "\n";
	let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots/tools.json");
	if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
		fs::write(path, &snapshot).expect("snapshot written");
	}
	let stored = fs::read_to_string(path).unwrap_or_default();
	assert!(
		stored == snapshot,
		"the tool list changed; review it and rerun with UPDATE_SNAPSHOTS=1 to accept:\n{snapshot}"
	);
}

#[tokio::test]
async fn schemas_are_strict_and_documented() {
	let client = start(&[cx2()]).await;
	let info = client.peer_info().expect("initialised");
	assert_eq!(info.server_info.as_ref().map(|s| s.name.as_str()), Some("nspire-mcp"));
	assert!(
		info.instructions
			.as_deref()
			.is_some_and(|i| i.contains("Press-to-Test"))
	);
	for t in client.list_all_tools().await.expect("tools/list") {
		let name = t.name.as_ref();
		let input = serde_json::to_value(&*t.input_schema).expect("schema");
		assert_eq!(input["type"], "object", "{name}");
		let props = input["properties"].as_object().cloned().unwrap_or_default();
		if !props.is_empty() {
			assert_eq!(input["additionalProperties"], false, "{name} accepts unknown arguments");
		}
		for (p, s) in &props {
			let d = s["description"].as_str().unwrap_or_default();
			assert!(d.len() > 8 && !d.contains('\n'), "{name}.{p}: description {d:?}");
		}
		let device = props.contains_key("device");
		assert_eq!(
			device,
			!matches!(name, "list_calculators" | "list_keys"),
			"{name}: device parameter"
		);
		walk_descriptions(&serde_json::to_value(&t).expect("json"), name);
		let description = t.description.as_deref().unwrap_or_default();
		assert!(description.len() > 40, "{name}: description too short");
		let annotations = t.annotations.as_ref().expect("annotations");
		assert_eq!(annotations.open_world_hint, Some(false), "{name}");
		let read_only = matches!(
			name,
			"list_calculators" | "calculator_info" | "list_files" | "read_document" | "screenshot" | "list_keys"
		);
		assert_eq!(annotations.read_only_hint, Some(read_only), "{name}");
		// Everything but the screenshot answers with structured content described by an output schema.
		assert_eq!(t.output_schema.is_some(), name != "screenshot", "{name}: output schema");
		if let Some(out) = &t.output_schema {
			assert_eq!(
				serde_json::to_value(&**out).expect("schema")["type"],
				"object",
				"{name}"
			);
		}
	}
}

/// Doc comments become descriptions; a wrapped comment would leave a newline mid-sentence.
fn walk_descriptions(v: &serde_json::Value, tool: &str) {
	match v {
		serde_json::Value::Object(m) => {
			for (k, x) in m {
				if k == "description" {
					assert!(
						x.as_str().is_some_and(|d| !d.is_empty() && !d.contains('\n')),
						"{tool}: {x}"
					);
				}
				walk_descriptions(x, tool);
			}
		}
		serde_json::Value::Array(a) => a.iter().for_each(|x| walk_descriptions(x, tool)),
		_ => {}
	}
}

#[tokio::test]
async fn no_tool_installs_an_os() {
	let client = start(&[cx2()]).await;
	for t in client.list_all_tools().await.expect("tools/list") {
		let all = serde_json::to_string(&t).expect("json").to_lowercase();
		assert!(!t.name.contains("os"), "{}", t.name);
		assert!(!all.contains("install") && !all.contains(".tcc"), "{}", t.name);
	}
	let r = client
		.call_tool(rmcp::model::CallToolRequestParams::new("install_os"))
		.await;
	assert!(r.is_err(), "unknown tools are refused: {r:?}");
}

// ----- calculators -----

#[tokio::test]
async fn lists_and_selects_calculators() {
	let (a, b) = (cx2(), cx());
	let client = start(&[a.clone(), b.clone()]).await;
	let list = ok(&client, "list_calculators", no_args()).await;
	let calcs = list["calculators"].as_array().expect("array");
	assert_eq!(calcs.len(), 2);
	assert_eq!(calcs[0]["index"], 0);
	assert_eq!(calcs[0]["port"], "usb:1-1");
	assert_eq!(calcs[0]["state"], "ready");
	assert_eq!(calcs[1]["id"], b.summary.id.clone().expect("id"));
	assert!(calcs[1]["mount"].as_str().is_some_and(|m| m.starts_with("/run/media")));

	let e = err(&client, "calculator_info", no_args()).await;
	assert!(
		e.starts_with("2 calculators are connected (TI-Nspire CX II CAS, TI-Nspire CX). Pass `device`"),
		"{e}"
	);
	for (sel, family) in [
		("0", "cx_ii"),
		("1", "classic"),
		("usb:1-2", "classic"),
		("1-1", "cx_ii"),
		("1C04AB1234567890ABCDEF01234", "cx_ii"),
		("1001cd", "classic"),
	] {
		let info = ok(&client, "calculator_info", json!({ "device": sel })).await;
		assert_eq!(info["family"], family, "{sel}");
	}
	let e = err(&client, "calculator_info", json!({ "device": "nope" })).await;
	assert!(e.contains("no calculator matches nope"), "{e}");
	let e = err(&client, "calculator_info", json!({ "device": "7" })).await;
	assert!(e.contains("list_calculators"), "{e}");
}

#[tokio::test]
async fn info_for_both_families() {
	let client = start(&[cx2()]).await;
	let i = ok(&client, "calculator_info", no_args()).await;
	assert!(
		i["model"].as_str().is_some_and(|m| m.starts_with("TI-Nspire CX II")),
		"{i}"
	);
	assert_eq!(i["cas"], true);
	assert_eq!(i["family"], "cx_ii");
	assert_eq!(
		(i["screen_width"].as_u64(), i["screen_height"].as_u64()),
		(Some(320), Some(240))
	);
	assert!(i["free_storage"].as_u64() < i["total_storage"].as_u64());
	assert!(i["os_version"].as_str().is_some_and(|v| v.split('.').count() == 4));

	let client = start(&[cx()]).await;
	let i = ok(&client, "calculator_info", no_args()).await;
	assert_eq!(i["family"], "classic");
	assert_eq!(i["cas"], false);
}

#[tokio::test]
async fn no_calculator_and_unusable_ones() {
	let client = start(&[]).await;
	assert_eq!(
		ok(&client, "list_calculators", no_args()).await["calculators"],
		json!([])
	);
	let e = err(&client, "list_files", no_args()).await;
	assert!(e.contains("No TI-Nspire calculator is connected"), "{e}");

	let mut denied = cx2();
	denied.summary.state = DeviceState::PermissionDenied;
	denied.summary.message = Some(nspired::permission_fix("usb:1-1"));
	let client = start(&[denied]).await;
	let calcs = ok(&client, "list_calculators", no_args()).await;
	assert_eq!(calcs["calculators"][0]["state"], "permission_denied");
	let e = err(&client, "list_files", no_args()).await;
	assert!(e.contains("udev") && e.contains("ask the user"), "{e}");

	let mut busy = cx2();
	busy.summary.state = DeviceState::Busy;
	busy.summary.message = Some("held by another program".into());
	let client = start(&[busy]).await;
	let e = err(&client, "list_files", no_args()).await;
	assert!(e.contains("held by another program") && e.contains("nspired"), "{e}");
}

// ----- files -----

#[tokio::test]
async fn lists_files() {
	let d = cx2();
	d.sim.add_file("/School/maths.tns", b"x").expect("added");
	d.sim.add_file("/School/Physics/waves.tns", b"yy").expect("added");
	d.sim.add_file("/top.tns", b"zzz").expect("added");
	let client = start(&[d]).await;

	let l = ok(&client, "list_files", json!({ "path": "School/" })).await;
	assert_eq!(l["path"], "/School");
	let paths: Vec<&str> = l["entries"]
		.as_array()
		.expect("array")
		.iter()
		.filter_map(|e| e["path"].as_str())
		.collect();
	assert!(
		paths.contains(&"/School/maths.tns") && paths.contains(&"/School/Physics"),
		"{paths:?}"
	);
	assert!(!paths.contains(&"/School/Physics/waves.tns"));
	let maths = l["entries"]
		.as_array()
		.expect("array")
		.iter()
		.find(|e| e["path"] == "/School/maths.tns")
		.expect("listed");
	assert_eq!(maths["kind"], "file");
	assert_eq!(maths["size"], 1);
	assert_eq!(maths["modified"], "2025-11-17T17:20:00Z");

	let all = ok(&client, "list_files", json!({ "recursive": true })).await;
	let entries = all["entries"].as_array().expect("array");
	let paths: Vec<&str> = entries.iter().filter_map(|e| e["path"].as_str()).collect();
	for p in ["/top.tns", "/School", "/School/Physics", "/School/Physics/waves.tns"] {
		assert!(paths.contains(&p), "{p} missing from {paths:?}");
	}
	let folder = paths.iter().position(|p| *p == "/School/Physics").expect("listed");
	let inside = paths
		.iter()
		.position(|p| *p == "/School/Physics/waves.tns")
		.expect("listed");
	assert!(folder < inside);
	assert!(
		entries
			.iter()
			.any(|e| e["path"] == "/School" && e["kind"] == "folder" && e["size"] == 0)
	);

	let e = err(&client, "list_files", json!({ "path": "/Nope" })).await;
	assert!(e.contains("/Nope") && e.contains("list_files"), "{e}");
	let e = err(&client, "list_files", json!({ "path": "/top.tns" })).await;
	assert!(e.contains("not a folder"), "{e}");
	let e = err(&client, "list_files", json!({ "path": "/", "bogus": 1 })).await;
	assert!(e.contains("bogus"), "{e}");
}

#[tokio::test]
async fn reads_documents() {
	let d = cx2();
	d.sim
		.add_file(
			"/n.tns",
			&nspire_tns::notes("Homework", "Question 1\n& <done>").expect("notes"),
		)
		.expect("added");
	d.sim
		.add_file(
			"/p.tns",
			&nspire_tns::python_program("hello", "print('hi')\n").expect("py"),
		)
		.expect("added");
	d.sim
		.add_file(
			"/l.tns",
			&nspire_tns::lua_script("platform.window:invalidate()").expect("lua"),
		)
		.expect("added");
	d.sim.add_file("/junk.tns", b"not a document").expect("added");
	let client = start(&[d]).await;

	let n = ok(&client, "read_document", json!({ "path": "/n.tns" })).await;
	assert_eq!(n["path"], "/n.tns");
	let pane = &n["problems"][0]["pages"][0]["panes"][0];
	assert_eq!(n["problems"][0]["pages"][0]["number"], "1.1");
	assert_eq!(pane["app"], "Notes");
	assert_eq!(
		pane["content"],
		json!({ "type": "notes", "text": "Homework\nQuestion 1\n& <done>" })
	);

	let p = ok(&client, "read_document", json!({ "path": "p.tns" })).await;
	assert_eq!(
		p["problems"][0]["pages"][0]["panes"][0]["content"],
		json!({ "type": "python", "name": "hello.py", "source": "print('hi')\n", "unsaved_changes": false })
	);
	let l = ok(&client, "read_document", json!({ "path": "/l.tns" })).await;
	let lua = &l["problems"][0]["pages"][0]["panes"][0]["content"];
	assert_eq!(
		(&lua["type"], &lua["source"]),
		(&json!("lua"), &json!("platform.window:invalidate()"))
	);

	let e = err(&client, "read_document", json!({ "path": "/junk.tns" })).await;
	assert!(e.starts_with("/junk.tns: not a .tns document"), "{e}");
	let e = err(&client, "read_document", json!({ "path": "/missing.tns" })).await;
	assert!(e.contains("No such file"), "{e}");
}

#[tokio::test]
async fn downloads_files() {
	let d = cx2();
	d.sim.add_file("/School/maths.tns", b"document bytes").expect("added");
	let client = start(std::slice::from_ref(&d)).await;
	let dir = tempfile::tempdir().expect("tempdir");
	let local = dir.path().to_string_lossy().into_owned();

	let r = ok(
		&client,
		"download_file",
		json!({ "path": "/School/maths.tns", "local_path": local }),
	)
	.await;
	let saved = dir.path().join("maths.tns");
	assert_eq!(r["local_path"], saved.to_string_lossy().as_ref());
	assert_eq!(r["size"], 14);
	assert_eq!(fs::read(&saved).expect("saved"), b"document bytes");

	d.sim.clear_frames();
	let e = err(
		&client,
		"download_file",
		json!({ "path": "/School/maths.tns", "local_path": local }),
	)
	.await;
	assert!(e.contains("already exists") && e.contains("overwrite"), "{e}");
	assert!(
		d.sim.frames().is_empty(),
		"a refused target is checked before the transfer"
	);
	fs::write(&saved, b"old").expect("written");
	ok(
		&client,
		"download_file",
		json!({ "path": "/School/maths.tns", "local_path": saved, "overwrite": true }),
	)
	.await;
	assert_eq!(fs::read(&saved).expect("saved"), b"document bytes");

	let other = dir.path().join("copy.tns");
	ok(
		&client,
		"download_file",
		json!({ "path": "/School/maths.tns", "local_path": other }),
	)
	.await;
	assert_eq!(fs::read(&other).expect("saved"), b"document bytes");

	let e = err(
		&client,
		"download_file",
		json!({ "path": "/School/maths.tns", "local_path": "rel.tns" }),
	)
	.await;
	assert!(e.contains("not absolute"), "{e}");
	let missing = dir.path().join("no/such/dir/x.tns");
	let e = err(
		&client,
		"download_file",
		json!({ "path": "/School/maths.tns", "local_path": missing }),
	)
	.await;
	assert!(e.contains("does not exist"), "{e}");
	let e = err(
		&client,
		"download_file",
		json!({ "path": "/School/nope.tns", "local_path": local }),
	)
	.await;
	assert!(e.contains("No such file"), "{e}");
	let mut names: Vec<_> = fs::read_dir(dir.path())
		.expect("list")
		.filter_map(Result::ok)
		.map(|e| e.file_name())
		.collect();
	names.sort();
	assert_eq!(names, ["copy.tns", "maths.tns"], "nothing else is written locally");
}

#[tokio::test]
async fn uploads_files() {
	let d = cx2();
	d.sim.add_dir("/School").expect("added");
	let client = start(std::slice::from_ref(&d)).await;
	let dir = tempfile::tempdir().expect("tempdir");
	let doc = nspire_tns::notes("T", "x").expect("notes");
	let file = dir.path().join("hw.tns");
	fs::write(&file, &doc).expect("written");

	let r = ok(
		&client,
		"upload_file",
		json!({ "local_path": file, "remote_path": "/School" }),
	)
	.await;
	assert_eq!(
		r,
		json!({ "path": "/School/hw.tns", "size": doc.len(), "replaced": false })
	);
	assert_eq!(d.sim.file("/School/hw.tns"), Some(doc.clone()));

	let e = err(
		&client,
		"upload_file",
		json!({ "local_path": file, "remote_path": "/School" }),
	)
	.await;
	assert!(e.contains("already exists") && e.contains("overwrite"), "{e}");
	let r = ok(
		&client,
		"upload_file",
		json!({ "local_path": file, "remote_path": "/School/hw.tns", "overwrite": true }),
	)
	.await;
	assert_eq!(r["replaced"], true);
	let r = ok(
		&client,
		"upload_file",
		json!({ "local_path": file, "remote_path": "/School/renamed.tns" }),
	)
	.await;
	assert_eq!(r["path"], "/School/renamed.tns");
	let r = ok(&client, "upload_file", json!({ "local_path": file })).await;
	assert_eq!(r["path"], "/hw.tns");

	let e = err(
		&client,
		"upload_file",
		json!({ "local_path": file, "remote_path": "/Nope/x.tns" }),
	)
	.await;
	assert!(e.contains("/Nope does not exist") && e.contains("create_folder"), "{e}");
	let e = err(&client, "upload_file", json!({ "local_path": "hw.tns" })).await;
	assert!(e.contains("not absolute"), "{e}");
	let py = dir.path().join("prog.py");
	fs::write(&py, "print(1)").expect("written");
	let e = err(&client, "upload_file", json!({ "local_path": py })).await;
	assert!(e.contains("write_python_program"), "{e}");
	let png = dir.path().join("a.png");
	fs::write(&png, "x").expect("written");
	let e = err(&client, "upload_file", json!({ "local_path": png })).await;
	assert!(e.contains("only .tns"), "{e}");
	let fake = dir.path().join("fake.tns");
	fs::write(&fake, "plain text").expect("written");
	let e = err(&client, "upload_file", json!({ "local_path": fake })).await;
	assert!(e.contains("not a .tns document"), "{e}");
	let e = err(
		&client,
		"upload_file",
		json!({ "local_path": dir.path().join("gone.tns") }),
	)
	.await;
	assert!(e.contains("gone.tns"), "{e}");
	assert!(d.sim.file("/fake.tns").is_none());
}

#[tokio::test]
async fn writes_python_programs_that_decode_to_the_same_source() {
	let d = cx2();
	d.sim.add_dir("/Code").expect("added");
	let client = start(std::slice::from_ref(&d)).await;
	let source = "from math import sqrt\n\nfor i in range(3):\n    print(i, sqrt(i))  # zażółć π\n";

	let r = ok(
		&client,
		"write_python_program",
		json!({ "name": "roots.py", "source": source, "folder": "/Code" }),
	)
	.await;
	assert_eq!(r["path"], "/Code/roots.tns");
	assert_eq!(r["replaced"], false);
	assert_eq!(
		python_source(&d.sim.file("/Code/roots.tns").expect("written")).as_deref(),
		Some(source)
	);
	let read = ok(&client, "read_document", json!({ "path": "/Code/roots.tns" })).await;
	assert_eq!(read["problems"][0]["pages"][0]["panes"][0]["content"]["source"], source);

	let e = err(
		&client,
		"write_python_program",
		json!({ "name": "roots", "source": "x", "folder": "/Code" }),
	)
	.await;
	assert!(e.contains("already exists") && e.contains("overwrite"), "{e}");
	let r = ok(
		&client,
		"write_python_program",
		json!({ "name": "roots", "source": "print(2)\n", "folder": "/Code", "overwrite": true }),
	)
	.await;
	assert_eq!(r["replaced"], true);
	assert_eq!(
		python_source(&d.sim.file("/Code/roots.tns").expect("written")).as_deref(),
		Some("print(2)\n")
	);

	let r = ok(
		&client,
		"write_python_program",
		json!({ "name": "top", "source": "pass\n" }),
	)
	.await;
	assert_eq!(r["path"], "/top.tns");

	let e = err(
		&client,
		"write_python_program",
		json!({ "name": "2fast", "source": "x" }),
	)
	.await;
	assert!(e.contains("identifier"), "{e}");
	let e = err(&client, "write_python_program", json!({ "name": "a b", "source": "x" })).await;
	assert!(e.contains("identifier"), "{e}");
	let e = err(
		&client,
		"write_python_program",
		json!({ "name": "p", "source": "x", "folder": "/Nope" }),
	)
	.await;
	assert!(e.contains("create_folder"), "{e}");
}

#[tokio::test]
async fn writes_python_modules_to_pylib() {
	let d = cx2();
	let client = start(std::slice::from_ref(&d)).await;
	let r = ok(
		&client,
		"write_python_program",
		json!({ "name": "util", "source": "def f():\n    return 1\n", "module": true }),
	)
	.await;
	assert_eq!(r["path"], "/PyLib/util.tns");
	assert!(d.sim.with_fs(|f| f.stat("/PyLib").map(|e| e.is_dir)) == Ok(true));
	assert!(python_source(&d.sim.file("/PyLib/util.tns").expect("written")).is_some());
	ok(
		&client,
		"write_python_program",
		json!({ "name": "more", "source": "x = 1\n", "module": true, "folder": "/PyLib" }),
	)
	.await;
	let e = err(
		&client,
		"write_python_program",
		json!({ "name": "m", "source": "x", "module": true, "folder": "/Code" }),
	)
	.await;
	assert!(e.contains("only from /PyLib"), "{e}");
}

#[tokio::test]
async fn writes_notes() {
	let d = cx2();
	let client = start(std::slice::from_ref(&d)).await;
	let r = ok(
		&client,
		"write_notes",
		json!({ "title": "Lab: results?", "text": "line one\nline two" }),
	)
	.await;
	assert_eq!(r["path"], "/Lab_ results_.tns");
	let doc = Document::read(&d.sim.file("/Lab_ results_.tns").expect("written")).expect("valid");
	match &doc.problems[0].pages[0].panes[0].content {
		PageContent::Notes(t) => assert_eq!(t.plain_text(), "Lab: results?\nline one\nline two"),
		other => panic!("not a Notes page: {other:?}"),
	}
	let e = err(
		&client,
		"write_notes",
		json!({ "title": "Lab: results?", "text": "again" }),
	)
	.await;
	assert!(e.contains("overwrite"), "{e}");
	let e = err(&client, "write_notes", json!({ "title": " ", "text": "x" })).await;
	assert!(e.contains("title"), "{e}");
	let e = err(
		&client,
		"write_notes",
		json!({ "title": "t", "text": "bad \u{1} char" }),
	)
	.await;
	assert!(e.contains("invalid input"), "{e}");
}

#[tokio::test]
async fn manages_folders_and_files() {
	let d = cx2();
	d.sim.add_file("/a.tns", b"aaa").expect("added");
	let client = start(std::slice::from_ref(&d)).await;

	assert_eq!(
		ok(&client, "create_folder", json!({ "path": "Work" })).await,
		json!({ "path": "/Work" })
	);
	let e = err(&client, "create_folder", json!({ "path": "/Work" })).await;
	assert!(e.contains("Already exists"), "{e}");
	let e = err(&client, "create_folder", json!({ "path": "/No/Deeper" })).await;
	assert!(e.contains("No such file"), "{e}");

	assert_eq!(
		ok(&client, "copy_file", json!({ "from": "/a.tns", "to": "/Work/b.tns" })).await,
		json!({ "from": "/a.tns", "to": "/Work/b.tns" })
	);
	assert_eq!(d.sim.file("/Work/b.tns").as_deref(), Some(&b"aaa"[..]));
	let e = err(&client, "copy_file", json!({ "from": "/a.tns", "to": "/Work/b.tns" })).await;
	assert!(e.contains("overwrite"), "{e}");
	ok(
		&client,
		"copy_file",
		json!({ "from": "/a.tns", "to": "/Work/b.tns", "overwrite": true }),
	)
	.await;
	let e = err(&client, "copy_file", json!({ "from": "/zzz.tns", "to": "/Work/c.tns" })).await;
	assert!(e.contains("No such file"), "{e}");

	ok(&client, "rename", json!({ "from": "/Work/b.tns", "to": "/Work/c.tns" })).await;
	assert!(d.sim.file("/Work/b.tns").is_none() && d.sim.file("/Work/c.tns").is_some());
	let e = err(&client, "rename", json!({ "from": "/a.tns", "to": "/Work/c.tns" })).await;
	assert!(e.contains("Already exists"), "{e}");
	ok(&client, "rename", json!({ "from": "/Work", "to": "/Done" })).await;
	assert!(d.sim.file("/Done/c.tns").is_some());

	let e = err(&client, "delete_folder", json!({ "path": "/Done" })).await;
	assert!(e.contains("not empty"), "{e}");
	let e = err(&client, "delete_folder", json!({ "path": "/" })).await;
	assert!(e.contains("root"), "{e}");
	let e = err(&client, "delete_file", json!({ "path": "/Done" })).await;
	assert!(e.contains("folder"), "{e}");
	assert_eq!(
		ok(&client, "delete_file", json!({ "path": "/Done/c.tns" })).await,
		json!({ "path": "/Done/c.tns" })
	);
	ok(&client, "delete_folder", json!({ "path": "/Done" })).await;
	let e = err(&client, "delete_file", json!({ "path": "/Done/c.tns" })).await;
	assert!(e.contains("No such file"), "{e}");
	let e = err(&client, "create_folder", json!({ "path": "/bad:name" })).await;
	assert!(e.contains("Invalid calculator path"), "{e}");
	assert_eq!(d.sim.with_fs(|f| f.walk().len()), 1, "only /a.tns is left");
}

// ----- Press-to-Test guard -----

#[tokio::test]
async fn refuses_to_create_exit_test_mode() {
	let d = cx2();
	d.sim.add_file("/a.tns", b"aaa").expect("added");
	d.sim.add_dir("/School").expect("added");
	let client = start(std::slice::from_ref(&d)).await;
	let dir = tempfile::tempdir().expect("tempdir");
	let doc = nspire_tns::notes("T", "x").expect("notes");
	let named = dir.path().join("Exit Test Mode.tns");
	fs::write(&named, &doc).expect("written");
	let plain = dir.path().join("plain.tns");
	fs::write(&plain, &doc).expect("written");
	d.sim.clear_frames();

	let attempts = [
		("upload_file", json!({ "local_path": named, "remote_path": "/School" })),
		("upload_file", json!({ "local_path": named })),
		(
			"upload_file",
			json!({ "local_path": plain, "remote_path": "/Exit Test Mode.tns" }),
		),
		(
			"upload_file",
			json!({ "local_path": plain, "remote_path": "/School/EXIT TEST MODE.TNS", "overwrite": true }),
		),
		(
			"upload_file",
			json!({ "local_path": plain, "remote_path": "School/sub/../exit test mode.tns" }),
		),
		(
			"write_python_program",
			json!({ "name": "exit_test_mode", "source": "x" }),
		),
		(
			"write_python_program",
			json!({ "name": "ExitTestMode", "source": "x", "module": true }),
		),
		("write_notes", json!({ "title": "Exit Test Mode", "text": "x" })),
		(
			"write_notes",
			json!({ "title": "exit test mode.tns", "text": "x", "folder": "/School" }),
		),
		("rename", json!({ "from": "/a.tns", "to": "/Exit Test Mode.tns" })),
		(
			"rename",
			json!({ "from": "/a.tns", "to": "/School/Exit-Test-Mode.tns" }),
		),
		(
			"copy_file",
			json!({ "from": "/a.tns", "to": "/exit test mode.TNS", "overwrite": true }),
		),
		("create_folder", json!({ "path": "/Exit Test Mode" })),
	];
	for (tool, args) in attempts {
		let e = err(&client, tool, args.clone()).await;
		assert!(
			e.contains("Refused") && e.contains("Press-to-Test"),
			"{tool} {args}: {e}"
		);
	}
	let mut names: Vec<String> = d.sim.with_fs(|f| f.walk().into_iter().map(|(p, _)| p).collect());
	names.sort();
	assert_eq!(names, ["/School", "/a.tns"], "nothing was created");
	assert!(d.sim.keys().is_empty());
}

// ----- screen and keys -----

#[tokio::test]
async fn screenshots_are_png_images() {
	for d in [cx2(), cx()] {
		let client = start(std::slice::from_ref(&d)).await;
		let r = call(&client, "screenshot", no_args()).await;
		assert_ne!(r.is_error, Some(true), "{}", text(&r));
		let image = r.content.iter().find_map(|c| c.as_image()).expect("image content");
		assert_eq!(image.mime_type, "image/png");
		let png = base64::engine::general_purpose::STANDARD
			.decode(&image.data)
			.expect("base64");
		let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().expect("a PNG");
		let mut buf = vec![0; reader.output_buffer_size().expect("size")];
		let frame = reader.next_frame(&mut buf).expect("decodes");
		assert_eq!((frame.width, frame.height), (320, 240));
		buf.truncate(frame.buffer_size());
		assert_eq!(buf, d.sim.visible_screen().to_rgb(), "the pixels the handheld shows");
		assert!(text(&r).contains("320x240"));
	}
}

#[tokio::test]
async fn presses_keys() {
	let d = cx2();
	let client = start(std::slice::from_ref(&d)).await;
	let r = ok(
		&client,
		"press_keys",
		json!({ "keys": ["home", "DOWN", "Ctrl_S", "esc"] }),
	)
	.await;
	assert_eq!(r, json!({ "pressed": 4 }));
	use nspire_link::keys::*;
	assert_eq!(d.sim.keys(), [HOME, DOWN, CTRL_S, ESC]);

	let e = err(&client, "press_keys", json!({ "keys": ["ESC", "SMASH", "fly"] })).await;
	assert!(e.contains("SMASH, fly") && e.contains("Nothing was pressed"), "{e}");
	let e = err(&client, "press_keys", json!({ "keys": vec!["UP"; 151] })).await;
	assert!(e.contains("at most 150"), "{e}");
	let e = err(&client, "press_keys", json!({ "keys": [] })).await;
	assert!(e.contains("No keys"), "{e}");
	assert_eq!(d.sim.keys().len(), 4, "failed calls press nothing");

	let keys = ok(&client, "list_keys", no_args()).await;
	let names = keys["keys"].as_array().expect("array");
	assert_eq!(names.len(), nspire_link::keys::ALL.len());
	// press_keys states the count to agents; it must follow the driver's key table.
	let tools = client.list_all_tools().await.expect("tools/list");
	let press = tools.iter().find(|t| t.name == "press_keys").expect("press_keys");
	let count = format!("list_keys lists all {}.", names.len());
	assert!(
		press.description.as_deref().is_some_and(|d| d.contains(&count)),
		"description lacks {count:?}"
	);
	assert!(names.contains(&json!("CTRL_HOME")));
	assert!(keys["type_text_characters"].as_str().is_some_and(|t| t.contains('π')));
}

/// The 26-byte key message of protocol.md §11 for `k`.
fn key_message(k: nspire_link::Key) -> Vec<u8> {
	let mut m = vec![0u8; 26];
	m[4] = 0x08;
	m[5] = 0x02;
	m[6] = k.ascii;
	m[8] = k.scancode;
	m[24] = k.modifier;
	m
}

#[tokio::test]
async fn every_key_name_sends_its_table_bytes() {
	let d = cx2();
	let client = start(std::slice::from_ref(&d)).await;
	let table = nspire_link::keys::ALL;
	d.sim.clear_frames();
	// Lower case too: names are case-insensitive.
	let names: Vec<String> = table.iter().map(|(n, _)| n.to_ascii_lowercase()).collect();
	for half in names.chunks(names.len().div_ceil(2)) {
		assert_eq!(
			ok(&client, "press_keys", json!({ "keys": half })).await["pressed"],
			half.len()
		);
	}
	let expected: Vec<nspire_link::Key> = table.iter().map(|(_, k)| *k).collect();
	assert_eq!(d.sim.keys(), expected, "the handheld saw every key, in order");
	let out: Vec<Vec<u8>> = d
		.sim
		.frames()
		.into_iter()
		.filter(|f| f.direction == nspire_sim::Direction::Out && !f.lost)
		.map(|f| f.data)
		.collect();
	for (name, k) in table {
		let m = key_message(*k);
		assert!(
			out.iter().any(|f| f.windows(m.len()).any(|w| w == m.as_slice())),
			"{name}: no OUT transfer carries {m:02x?}"
		);
	}
}

#[tokio::test]
async fn types_text() {
	let d = cx2();
	let client = start(std::slice::from_ref(&d)).await;
	assert_eq!(
		ok(&client, "type_text", json!({ "text": "x^2+1" })).await,
		json!({ "pressed": 5 })
	);
	use nspire_link::keys::*;
	assert_eq!(d.sim.keys(), [X, POWER, TWO, PLUS, ONE]);
	let e = err(&client, "type_text", json!({ "text": "my_var" })).await;
	assert!(
		e.contains("'_'") && e.contains("character 3") && e.contains("Nothing was typed"),
		"{e}"
	);
	let e = err(&client, "type_text", json!({ "text": "a".repeat(151) })).await;
	assert!(e.contains("150"), "{e}");
	assert_eq!(d.sim.keys().len(), 5);
}

#[tokio::test]
async fn keys_are_paced_across_calls() {
	let d = cx2();
	let client = start(std::slice::from_ref(&d)).await;
	let start = d.sim.now();
	let wall = std::time::Instant::now();
	ok(&client, "press_keys", json!({ "keys": vec!["ONE"; 150] })).await;
	// The next call opens the handheld again and types at once.
	ok(&client, "type_text", json!({ "text": "x".repeat(150) })).await;
	ok(&client, "press_keys", json!({ "keys": ["ESC"] })).await;
	assert_eq!((d.sim.key_bursts(), d.sim.keys().len()), (0, 301));
	assert!(d.sim.now() - start >= nspire_link::KEY_PAUSE * 300);
	assert!(wall.elapsed() < std::time::Duration::from_secs(20), "simulated time");
}

// ----- faults -----

#[tokio::test]
async fn storage_full() {
	let d = cx2();
	let client = start(std::slice::from_ref(&d)).await;
	d.sim.inject(Fault::StorageFull);
	let e = err(&client, "write_python_program", json!({ "name": "p", "source": "x" })).await;
	assert!(e.contains("storage is full") && e.contains("calculator_info"), "{e}");
	assert!(d.sim.file("/p.tns").is_none());
}

#[tokio::test]
async fn unplugged_mid_transfer_then_back() {
	let d = cx2();
	let client = start(std::slice::from_ref(&d)).await;
	d.sim.inject(Fault::DisconnectAt(Phase::FileUpload));
	let e = err(
		&client,
		"write_python_program",
		json!({ "name": "p", "source": "print(1)\n" }),
	)
	.await;
	assert!(e.contains("disconnected") && e.contains("reconnect"), "{e}");
	let e = err(&client, "list_files", no_args()).await;
	assert!(e.contains("disconnected"), "{e}");
	d.sim.clear_faults();
	d.sim.plug();
	ok(&client, "list_files", no_args()).await;
	ok(
		&client,
		"write_python_program",
		json!({ "name": "p", "source": "print(1)\n", "overwrite": true }),
	)
	.await;
	assert_eq!(
		python_source(&d.sim.file("/p.tns").expect("written")).as_deref(),
		Some("print(1)\n")
	);
}

#[tokio::test]
async fn unplugged_during_screenshot_and_download() {
	let d = cx2();
	d.sim.add_file("/a.tns", &vec![7; 50_000]).expect("added");
	let client = start(std::slice::from_ref(&d)).await;
	d.sim.inject(Fault::DisconnectAt(Phase::Screenshot));
	let e = err(&client, "screenshot", no_args()).await;
	assert!(e.contains("disconnected"), "{e}");
	d.sim.clear_faults();
	d.sim.plug();
	d.sim.inject(Fault::DisconnectAt(Phase::FileDownload));
	let dir = tempfile::tempdir().expect("tempdir");
	let e = err(
		&client,
		"download_file",
		json!({ "path": "/a.tns", "local_path": dir.path() }),
	)
	.await;
	assert!(e.contains("disconnected"), "{e}");
	assert_eq!(
		fs::read_dir(dir.path()).expect("list").count(),
		0,
		"no partial local file"
	);
}

#[tokio::test]
async fn unanswered_and_refused_opens() {
	let d = cx2();
	let client = start(std::slice::from_ref(&d)).await;
	d.sim.inject(Fault::Stall);
	let e = err(&client, "calculator_info", no_args()).await;
	assert!(e.contains("stopped answering") || e.contains("disconnected"), "{e}");
	d.sim.clear_faults();

	d.sim.set_open_refusal(Some(OpenRefusal::Busy));
	let e = err(&client, "list_files", no_args()).await;
	assert!(e.contains("Another program holds"), "{e}");
	d.sim.set_open_refusal(Some(OpenRefusal::PermissionDenied));
	let e = err(&client, "list_files", no_args()).await;
	assert!(e.contains("udev"), "{e}");
	d.sim.set_open_refusal(None);
	ok(&client, "list_files", no_args()).await;
}

#[tokio::test]
async fn concurrent_calls_are_serialised() {
	let d = cx2();
	let client = start(std::slice::from_ref(&d)).await;
	let write = |i: u32| {
		ok(
			&client,
			"write_python_program",
			json!({ "name": format!("p{i}"), "source": format!("print({i})\n") }),
		)
	};
	let shot = call(&client, "screenshot", no_args());
	let (_, _, _, _, r) = tokio::join!(write(0), write(1), write(2), write(3), shot);
	assert_ne!(r.is_error, Some(true), "{}", text(&r));
	for i in 0..4 {
		let doc = d.sim.file(&format!("/p{i}.tns")).expect("written");
		assert_eq!(python_source(&doc), Some(format!("print({i})\n")));
	}
}

// ----- limits -----

#[tokio::test]
async fn a_silent_calculator_ends_the_call_in_time() {
	let d = cx2();
	let client = start(std::slice::from_ref(&d)).await;
	let start = d.sim.now();
	let wall = std::time::Instant::now();
	d.sim.inject(Fault::SlowReplies {
		service: 0x4060,
		delay: std::time::Duration::from_secs(50),
		count: 1,
	});
	let e = err(&client, "list_files", no_args()).await;
	assert!(e.contains("said nothing for 40 s") && e.contains("screenshot"), "{e}");
	let waited = d.sim.now() - start;
	assert!(waited < std::time::Duration::from_secs(45), "{waited:?}");
	assert!(wall.elapsed() < std::time::Duration::from_secs(5), "simulated time");
	ok(&client, "list_files", no_args()).await;
}

#[tokio::test]
async fn a_stuck_call_ends_before_the_client_gives_up() {
	let d = cx2();
	let limits = nspire_mcp::Limits {
		budget: std::time::Duration::from_millis(600),
		queue: std::time::Duration::from_millis(300),
		..nspire_mcp::Limits::default()
	};
	let client = start_with(std::slice::from_ref(&d), limits).await;
	d.sim.clear_frames();
	d.hold_after_open.store(true, std::sync::atomic::Ordering::Relaxed);
	let wall = std::time::Instant::now();
	let (a, b) = tokio::join!(err(&client, "list_files", no_args()), async {
		reached(&d.sim).await;
		err(&client, "calculator_info", no_args()).await
	});
	assert!(
		b.contains("An earlier call still uses the calculator after 0.3 s"),
		"{b}"
	);
	assert!(a.contains("stopped after 0.6 s") && a.contains("half done"), "{a}");
	assert!(wall.elapsed() < std::time::Duration::from_secs(2));
	d.hold_after_open.store(false, std::sync::atomic::Ordering::Relaxed);
	d.sim.release();
	ok(&client, "list_files", no_args()).await;
}

#[tokio::test]
async fn a_cancelled_call_frees_the_calculator_at_once() {
	let d = cx2();
	let client = start(std::slice::from_ref(&d)).await;
	d.sim.clear_frames();
	d.hold_after_open.store(true, std::sync::atomic::Ordering::Relaxed);
	tokio::select! {
		_ = call(&client, "list_files", no_args()) => panic!("a held calculator answered"),
		() = reached(&d.sim) => {}
	}
	// The client dropped the call, which cancels it; the next call gets the calculator long before the 8 s queue.
	let wall = std::time::Instant::now();
	ok(&client, "list_calculators", no_args()).await;
	assert!(
		wall.elapsed() < std::time::Duration::from_secs(2),
		"{:?}",
		wall.elapsed()
	);
	d.hold_after_open.store(false, std::sync::atomic::Ordering::Relaxed);
	d.sim.release();
	ok(&client, "list_files", no_args()).await;
}

#[tokio::test]
async fn long_documents_are_cut_unless_asked() {
	let d = cx2();
	let text = "word ".repeat(8000);
	d.sim
		.add_file("/long.tns", &nspire_tns::notes("Long", &text).expect("notes"))
		.expect("added");
	let client = start(std::slice::from_ref(&d)).await;
	for args in [
		json!({ "path": "/long.tns" }),
		json!({ "path": "/long.tns", "page": "1.1" }),
	] {
		let cut = ok(&client, "read_document", args).await;
		assert!(cut.to_string().len() < 26_000);
		let shown = cut["problems"][0]["pages"][0]["panes"][0]["content"]["text"]
			.as_str()
			.unwrap_or_default();
		assert!(
			shown.len() > 15_000 && text.starts_with(&shown["Long\n".len()..]),
			"the start of the text"
		);
		let note = cut["truncated"].as_str().unwrap_or_default();
		assert!(
			note.contains("page 1.1 is cut short (all of it: page: \"1.1\" with full: true)"),
			"{note}"
		);
	}
	for args in [
		json!({ "path": "/long.tns", "full": true }),
		json!({ "path": "/long.tns", "page": "1.1", "full": true }),
	] {
		let all = ok(&client, "read_document", args).await;
		assert!(all.get("truncated").is_none());
		let shown = all["problems"][0]["pages"][0]["panes"][0]["content"]["text"]
			.as_str()
			.unwrap_or_default();
		assert!(shown.ends_with(&text), "the whole text");
	}
	let e = err(&client, "read_document", json!({ "path": "/long.tns", "page": "2.1" })).await;
	assert!(e.contains("no page 2.1; its pages are 1.1"), "{e}");
}

/// Limits that stop a call after `budget` (queue wait: half of it).
fn budget(ms: u64) -> nspire_mcp::Limits {
	nspire_mcp::Limits {
		budget: std::time::Duration::from_millis(ms),
		queue: std::time::Duration::from_millis(ms / 2),
		..nspire_mcp::Limits::default()
	}
}

/// The number in "N of 8 keys reached the handheld".
fn keys_reached(e: &str) -> usize {
	e.split(" of 8 keys reached the handheld")
		.next()
		.and_then(|s| s.rsplit(' ').next())
		.and_then(|n| n.parse().ok())
		.unwrap_or_else(|| panic!("no key count in: {e}"))
}

#[tokio::test]
async fn a_stopped_key_call_says_how_many_keys_went() {
	let d = cx2();
	d.sim.set_real_time(true);
	let client = start_with(std::slice::from_ref(&d), budget(1200)).await;
	let e = err(&client, "press_keys", json!({ "keys": vec!["UP"; 8] })).await;
	let sure = keys_reached(&e);
	let seen = d.sim.keys().len();
	assert!(sure >= 1 && (sure..=sure + 1).contains(&seen), "{seen} keys seen: {e}");
	assert!(
		e.contains("stopped after 1.2 s")
			&& e.contains(&format!("key {} may have too", sure + 1))
			&& e.contains("Do not send them again")
			&& !e.contains("Retry"),
		"{e}"
	);
}

#[tokio::test]
async fn an_upload_is_bounded_until_its_data_moves() {
	let d = cx2();
	let client = start_with(std::slice::from_ref(&d), budget(600)).await;
	let dir = tempfile::tempdir().expect("tempdir");
	let file = dir.path().join("hw.tns");
	fs::write(&file, nspire_tns::notes("T", "x").expect("notes")).expect("written");
	d.hold_after_open.store(true, std::sync::atomic::Ordering::Relaxed);
	let wall = std::time::Instant::now();
	let e = err(&client, "upload_file", json!({ "local_path": file })).await;
	assert!(e.contains("stopped after 0.6 s"), "{e}");
	assert!(
		wall.elapsed() < std::time::Duration::from_secs(3),
		"{:?}",
		wall.elapsed()
	);
	d.hold_after_open.store(false, std::sync::atomic::Ordering::Relaxed);
	d.sim.release();
	ok(&client, "upload_file", json!({ "local_path": file })).await;
}

#[tokio::test]
async fn a_transfer_outlasts_the_budget_while_its_data_moves() {
	let d = cx2();
	let body: Vec<u8> = (0..300_000u32).map(|i| (i * 7) as u8).collect();
	d.sim.add_file("/big.tns", &body).expect("added");
	d.sim.set_real_time(true);
	let client = start_with(std::slice::from_ref(&d), budget(1500)).await;
	// The size comes after 1 s, the data 1 s later: past the budget, but moving.
	d.sim.inject(Fault::SlowReplies {
		service: 0x4060,
		delay: std::time::Duration::from_secs(1),
		count: 2,
	});
	let dir = tempfile::tempdir().expect("tempdir");
	let wall = std::time::Instant::now();
	let r = ok(
		&client,
		"download_file",
		json!({ "path": "/big.tns", "local_path": dir.path().join("big.tns") }),
	)
	.await;
	assert!(
		wall.elapsed() > std::time::Duration::from_millis(1500),
		"{:?}",
		wall.elapsed()
	);
	assert_eq!(r["size"], body.len());
	assert_eq!(fs::read(dir.path().join("big.tns")).expect("saved"), body);
}

// ----- progress -----

/// `(progress, total)` of each progress notification for `token`, checking that they rise.
fn progress_of(notes: &[serde_json::Value], token: &str) -> Vec<(u64, u64)> {
	let p: Vec<(u64, u64)> = notes
		.iter()
		.filter(|n| n["method"] == "notifications/progress")
		.map(|n| {
			assert_eq!(n["params"]["progressToken"], token, "{n}");
			let num = |k: &str| n["params"][k].as_f64().expect("a number") as u64;
			(num("progress"), num("total"))
		})
		.collect();
	assert!(p.windows(2).all(|w| w[0].0 < w[1].0), "{p:?}");
	p
}

#[tokio::test]
async fn transfers_report_progress_when_asked() {
	let d = cx2();
	let body = nspire_tns::notes("Big", &"word ".repeat(40_000)).expect("notes");
	d.sim.add_file("/big.tns", &body).expect("added");
	let mut raw = Raw::start(std::slice::from_ref(&d)).await;
	let dir = tempfile::tempdir().expect("tempdir");
	let call = |name: &str, args: serde_json::Value, token: Option<&str>| {
		let mut params = json!({ "name": name, "arguments": args });
		if let Some(t) = token {
			params["_meta"] = json!({ "progressToken": t });
		}
		params
	};

	let get = json!({ "path": "/big.tns", "local_path": dir.path().join("a.tns") });
	let (notes, r) = raw.request("tools/call", call("download_file", get, Some("dl"))).await;
	assert_eq!(r["result"]["isError"], false, "{r}");
	let p = progress_of(&notes, "dl");
	assert_eq!(p.first(), Some(&(0, body.len() as u64)), "the start");
	assert_eq!(
		p.last(),
		Some(&(body.len() as u64, body.len() as u64)),
		"the end, before the result"
	);

	let put = json!({ "local_path": dir.path().join("a.tns"), "remote_path": "/copy.tns" });
	let (notes, r) = raw.request("tools/call", call("upload_file", put, Some("up"))).await;
	assert_eq!(r["result"]["isError"], false, "{r}");
	assert_eq!(progress_of(&notes, "up").last().map(|p| p.0), Some(body.len() as u64));
	assert_eq!(d.sim.file("/copy.tns"), Some(body));

	// No token, no notifications.
	let get = json!({ "path": "/big.tns", "local_path": dir.path().join("b.tns") });
	let (notes, r) = raw.request("tools/call", call("download_file", get, None)).await;
	assert_eq!(r["result"]["isError"], false, "{r}");
	assert_eq!(notes, Vec::<serde_json::Value>::new());
}

/// A client that resets its timeout on progress waits for a transfer that outlasts the timeout.
#[tokio::test]
async fn progress_keeps_a_slow_transfer_within_the_client_timeout() {
	use rmcp::model::{CallToolRequest, CallToolRequestParams, ClientRequest};
	use rmcp::service::PeerRequestOptions;

	// A classic model: no transfer dialog to dismiss after the data.
	let d = cx();
	d.sim.add_file("/big.tns", &[7; 300_000]).expect("added");
	d.sim.set_real_time(true);
	let client = start(std::slice::from_ref(&d)).await;
	// The first 40 messages of the transfer come 100 ms late each: 4 s or more in all, with a notification about
	// once a second (the server sends at most one a second). A slower machine only makes the transfer longer.
	d.sim.inject(Fault::SlowReplies {
		service: 0x4060,
		delay: std::time::Duration::from_millis(100),
		count: 40,
	});
	let dir = tempfile::tempdir().expect("tempdir");
	let args = json!({ "path": "/big.tns", "local_path": dir.path().join("a.tns") });
	let params =
		CallToolRequestParams::new("download_file").with_arguments(args.as_object().cloned().unwrap_or_default());
	let timeout = std::time::Duration::from_millis(2500);
	let t = std::time::Instant::now();
	let r = client
		.peer()
		.send_request_with_option(
			ClientRequest::CallToolRequest(CallToolRequest::new(params)),
			PeerRequestOptions::with_timeout(timeout).reset_timeout_on_progress(),
		)
		.await
		.expect("sent")
		.await_response()
		.await;
	assert!(r.is_ok(), "{r:?}");
	assert!(t.elapsed() > timeout, "{:?}", t.elapsed());
	assert_eq!(fs::read(dir.path().join("a.tns")).expect("saved").len(), 300_000);
}
