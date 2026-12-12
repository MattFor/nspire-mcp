//! The local filesystem, touched only at the explicit absolute paths an agent passes to `upload_file` and
//! `download_file`.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

/// Largest file `upload_file` reads: more than any calculator's storage.
pub const MAX_UPLOAD: u64 = nspired::proto::MAX_PAYLOAD;

fn io(path: &Path, e: &std::io::Error) -> String {
	format!("{}: {e}", path.display())
}

/// An absolute local path; relative ones (and `~`, which is not expanded) are refused.
pub fn absolute(p: &str) -> Result<PathBuf, String> {
	let path = PathBuf::from(p);
	if !path.is_absolute() {
		return Err(format!(
			"Local path {p:?} is not absolute. Pass a full path such as /home/user/file.tns (~ is not expanded)."
		));
	}
	Ok(path)
}

/// Read a regular file for upload.
pub fn read(path: &Path) -> Result<Vec<u8>, String> {
	let meta = fs::metadata(path).map_err(|e| io(path, &e))?;
	if !meta.is_file() {
		return Err(format!("{} is not a regular file.", path.display()));
	}
	if meta.len() > MAX_UPLOAD {
		return Err(format!(
			"{} is {} bytes, more than any calculator can store.",
			path.display(),
			meta.len()
		));
	}
	// Capped: the file may grow after the size check.
	let mut data = Vec::new();
	fs::File::open(path)
		.and_then(|f| f.take(MAX_UPLOAD + 1).read_to_end(&mut data))
		.map_err(|e| io(path, &e))?;
	if data.len() as u64 > MAX_UPLOAD {
		return Err(format!(
			"{} grew past {MAX_UPLOAD} bytes while it was read.",
			path.display()
		));
	}
	Ok(data)
}

/// Where `download_file` saves `name`: inside `path` if that is a folder, else at `path`.
pub fn target(path: PathBuf, name: &str) -> PathBuf {
	if path.is_dir() { path.join(name) } else { path }
}

fn exists(path: &Path) -> String {
	format!(
		"{} already exists. Pass overwrite: true to replace it, or choose another path.",
		path.display()
	)
}

/// What [`write`] would refuse, checked before a download so that a refused target costs no transfer.
pub fn check(path: &Path, overwrite: bool) -> Result<(), String> {
	if path.is_dir() {
		return Err(format!("{} is a folder.", path.display()));
	}
	if !path.parent().is_some_and(Path::is_dir) {
		return Err(format!(
			"The local folder for {} does not exist; create it first or choose another path.",
			path.display()
		));
	}
	if !overwrite && fs::symlink_metadata(path).is_ok() {
		return Err(exists(path));
	}
	Ok(())
}

/// Save `data` at `path`. Without `overwrite` an existing file is never replaced (checked atomically); with it,
/// the file is replaced atomically. The parent folder must exist.
pub fn write(path: &Path, data: &[u8], overwrite: bool) -> Result<(), String> {
	check(path, overwrite)?;
	if !overwrite {
		let mut f = match fs::OpenOptions::new().write(true).create_new(true).open(path) {
			Ok(f) => f,
			Err(e) if e.kind() == ErrorKind::AlreadyExists => return Err(exists(path)),
			Err(e) => return Err(io(path, &e)),
		};
		return f.write_all(data).and_then(|()| f.sync_all()).map_err(|e| {
			let _ = fs::remove_file(path);
			io(path, &e)
		});
	}
	let name = path
		.file_name()
		.map(|n| n.to_string_lossy().into_owned())
		.unwrap_or_default();
	let tmp = path.with_file_name(format!(".{name}.nspire-mcp-partial"));
	// A leftover (or a symlink someone planted at this name) goes first; create_new never follows a symlink.
	let _ = fs::remove_file(&tmp);
	fs::OpenOptions::new()
		.write(true)
		.create_new(true)
		.open(&tmp)
		.and_then(|mut f| f.write_all(data).and_then(|()| f.sync_all()))
		.and_then(|()| fs::rename(&tmp, path))
		.map_err(|e| {
			let _ = fs::remove_file(&tmp);
			io(path, &e)
		})
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn rules() {
		assert!(absolute("rel/a.tns").is_err());
		assert!(absolute("~/a.tns").is_err());
		let dir = tempfile::tempdir().expect("tempdir");
		let d = dir.path().to_path_buf();
		assert_eq!(target(d.clone(), "a.tns"), d.join("a.tns"));
		let f = d.join("a.tns");
		write(&f, b"one", false).expect("new file");
		assert!(write(&f, b"two", false).expect_err("exists").contains("overwrite"));
		assert_eq!(fs::read(&f).expect("read"), b"one");
		write(&f, b"two", true).expect("replace");
		assert_eq!(read(&f).expect("read"), b"two");
		assert!(write(&d, b"x", true).is_err());
		assert!(
			write(&d.join("missing/a.tns"), b"x", false)
				.expect_err("no parent")
				.contains("does not exist")
		);
		assert!(read(&d).is_err());
		assert_eq!(fs::read_dir(&d).expect("list").count(), 1, "no partial files left");
	}

	#[test]
	fn replacing_never_writes_through_a_planted_symlink() {
		let dir = tempfile::tempdir().expect("tempdir");
		let victim = dir.path().join("victim");
		fs::write(&victim, b"keep").expect("victim");
		let f = dir.path().join("a.tns");
		std::os::unix::fs::symlink(&victim, dir.path().join(".a.tns.nspire-mcp-partial")).expect("symlink");
		write(&f, b"new", true).expect("replace");
		assert_eq!(fs::read(&victim).expect("victim"), b"keep");
		assert_eq!(fs::read(&f).expect("written"), b"new");
		assert!(!fs::symlink_metadata(&f).expect("meta").file_type().is_symlink());
	}
}
