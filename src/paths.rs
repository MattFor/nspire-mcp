//! Calculator paths as agents write them, and the Press-to-Test guard.

/// An absolute calculator path: a missing leading `/` is added, empty and `.` components are dropped and `..`
/// goes up (calculators have no links, so this is exact).
pub fn normalise(path: &str) -> String {
	let mut parts: Vec<&str> = Vec::new();
	for part in path.split('/') {
		match part {
			"" | "." => {}
			".." => {
				parts.pop();
			}
			p => parts.push(p),
		}
	}
	format!("/{}", parts.join("/"))
}

/// `dir/name`.
pub fn join(dir: &str, name: &str) -> String {
	if dir == "/" {
		format!("/{name}")
	} else {
		format!("{dir}/{name}")
	}
}

/// Last component of a normalised path (empty for `/`).
pub fn name(path: &str) -> &str {
	path.rsplit('/').next().unwrap_or(path)
}

/// Parent folder of a normalised path (`/` for top-level paths).
pub fn parent(path: &str) -> &str {
	match path.rfind('/') {
		Some(0) | None => "/",
		Some(i) => &path[..i],
	}
}

/// Whether `name` reads "Exit Test Mode" (with or without `.tns`), ignoring case, spaces and punctuation: the
/// document TI's computer software sends to end Press-to-Test on a handheld.
pub fn is_exit_test_mode(name: &str) -> bool {
	let letters: String = name
		.chars()
		.filter(|c| c.is_alphanumeric())
		.flat_map(char::to_lowercase)
		.collect();
	let mut stem = letters.as_str();
	while let Some(s) = stem.strip_suffix("tns") {
		stem = s;
	}
	stem == "exittestmode"
}

/// Refuse to create anything at `path` (normalised) whose name could end Press-to-Test.
pub fn guard(path: &str) -> Result<(), String> {
	let n = name(path);
	if is_exit_test_mode(n) {
		return Err(format!(
			"Refused: {n:?} is the document TI's computer software uses to end Press-to-Test (exam mode) on the \
			 handheld. nspire-mcp never creates, copies or renames anything to that name: ending exam mode is for the \
			 user and their teacher to do on the handheld, not for an AI agent."
		));
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn normalising() {
		assert_eq!(normalise(""), "/");
		assert_eq!(normalise("/"), "/");
		assert_eq!(normalise("a/b.tns"), "/a/b.tns");
		assert_eq!(normalise("/a//b/./c/"), "/a/b/c");
		assert_eq!(normalise("/a/../../b"), "/b");
		assert_eq!(join("/", "x"), "/x");
		assert_eq!(join("/a", "x"), "/a/x");
		assert_eq!(name("/a/b.tns"), "b.tns");
		assert_eq!(name("/"), "");
		assert_eq!(parent("/a/b.tns"), "/a");
		assert_eq!(parent("/a"), "/");
	}

	#[test]
	fn exit_test_mode_names() {
		for n in [
			"Exit Test Mode.tns",
			"exit test mode.tns",
			"EXIT TEST MODE.TNS",
			"Exit Test Mode",
			"ExitTestMode.tns",
			"exit_test_mode.tns",
			"Exit-Test-Mode.Tns",
			"  Exit  Test Mode .tns ",
			"Exit Test Mode.tns.tns",
		] {
			assert!(is_exit_test_mode(n), "{n}");
			assert!(guard(&format!("/School/{n}")).is_err(), "{n}");
		}
		for n in [
			"Exit Test Mode 2.tns",
			"exit.tns",
			"test mode.tns",
			"",
			".tns",
			"ünïcode.tns",
			"a.tns",
		] {
			assert!(!is_exit_test_mode(n), "{n}");
		}
		assert!(guard("/").is_ok());
		assert!(guard("/Exit Test Mode.tns/x.tns").is_ok());
	}
}
