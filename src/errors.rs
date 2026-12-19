//! Driver errors as tool errors: what went wrong and what the agent can do about it.

use std::time::Duration;

use nspire_link::{Error, TransportError};
use nspired::{ConnectError, Selector};

/// Why the server stopped a call before it ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
	/// The client cancelled it.
	Cancelled,
	/// The calculator said nothing this long.
	Silent(Duration),
	/// The call took this long.
	TooLong(Duration),
}

/// What stopped a call, in one sentence.
pub fn why(s: Stop) -> String {
	match s {
		Stop::Cancelled => "The call was cancelled.".into(),
		Stop::Silent(t) => format!(
			"The calculator said nothing for {}, so the call was stopped before the client's time limit.",
			secs(t)
		),
		Stop::TooLong(t) => format!(
			"The call was stopped after {}, before the client's time limit.",
			secs(t)
		),
	}
}

/// A call the server stopped.
pub fn stopped(s: Stop) -> String {
	let next = match s {
		Stop::Cancelled => "The calculator is free for the next call.",
		Stop::Silent(_) => {
			"It may show a dialog, run a program or be asleep: take a screenshot, press ESC if a dialog is open, \
			 then retry. If it stays silent, ask the user to press a key on the handheld or to replug the USB cable."
		}
		Stop::TooLong(_) => {
			"It may be half done: check with list_files or a screenshot. Retry with less work in one call (fewer \
			 keys, a smaller folder). If the calculator is slow to answer, take a screenshot: it may show a dialog \
			 (ESC closes it)."
		}
	};
	format!("{} {next}", why(s))
}

/// Keys stopped by `reason` while key `tried` of `n` went out: the ones before it reached the handheld, that one
/// may have.
pub fn keys_cut(reason: &str, tried: usize, n: usize) -> String {
	format!(
		"{reason} {} of {n} keys reached the handheld, and key {tried} may have too. Do not send them again: take a \
		 screenshot to see what the handheld shows, then send only the keys that are left.",
		tried - 1
	)
}

/// "40 s", or "0.3 s" for part of a second.
fn secs(t: Duration) -> String {
	if t.subsec_millis() == 0 {
		format!("{} s", t.as_secs())
	} else {
		format!("{:.1} s", t.as_secs_f64())
	}
}

/// A call that waited too long for the one before it.
pub fn queued(t: Duration) -> String {
	format!(
		"An earlier call still uses the calculator after {} (calls run one at a time). Retry when it has \
		 ended.",
		secs(t)
	)
}

/// A calculator operation failed.
pub fn link(e: Error) -> String {
	match e {
		Error::NotFound(p) => format!("No such file or folder on the calculator: {p}. list_files shows what exists."),
		Error::AlreadyExists(p) => format!("Already exists on the calculator: {p}."),
		Error::NotEmpty(p) => {
			format!("The folder {p} is not empty. Delete or move its contents first (list_files shows them).")
		}
		Error::IsDirectory(p) => format!("{p} is a folder, not a file."),
		Error::NotDirectory(p) => format!("{p} is not a folder (or a part of the path is a file)."),
		Error::InvalidPath(m) => format!(
			"Invalid calculator path: {m}. Paths are absolute (start with /), at most 200 bytes, documents end in \
			 .tns, and names may not contain : ? * \" < > | \\ or control characters."
		),
		Error::StorageFull => "The calculator's storage is full. calculator_info shows the free space; ask the user \
		                       which documents may be deleted."
			.into(),
		Error::Refused(m) => format!(
			"The calculator refused the request: {m}. It may be showing a dialog or be locked (Press-to-Test); take a \
			 screenshot to see."
		),
		Error::NotAllowed(m) => format!(
			"Not sent: {m}. The driver refuses this to protect the handheld or an exam; do not retry it or look for \
			 another way."
		),
		Error::Unsupported(m) => format!("This calculator does not support that: {m}."),
		Error::Busy(m) => format!(
			"The calculator is busy: {m}. Another program is using it (an nspire command, a file manager, Nspire \
			 Desktop or TI's software); retry in a moment."
		),
		Error::CalculatorBusy(m) => format!(
			"The calculator is busy: {m}. The request reached it, but it is still finishing earlier work, such as a \
			 transfer. Try again in a few seconds; if it stays busy, take a screenshot to see what the handheld shows."
		),
		Error::Protocol(m) => {
			format!(
				"The calculator gave an unexpected answer: {m}. Retry; if it keeps failing, ask the user to replug it."
			)
		}
		Error::Transport(t) => transport(t),
		// The driver's error enums are non_exhaustive from 1.0.0 on; the allow covers older driver checkouts.
		#[allow(unreachable_patterns)]
		e => format!("The calculator operation failed: {e}."),
	}
}

fn transport(e: TransportError) -> String {
	match e {
		TransportError::Timeout => "The calculator stopped answering. Ask the user to wake it (press any key on the \
		                            handheld) or to replug the USB cable, then retry."
			.into(),
		TransportError::Disconnected => "The calculator was disconnected (unplugged, switched off or rebooting). Ask \
		                                 the user to reconnect it, then retry."
			.into(),
		TransportError::PermissionDenied(m) => permission(&m),
		TransportError::Busy(m) => busy(&m),
		TransportError::Io(m) => format!("USB error: {m}."),
		#[allow(unreachable_patterns)]
		e => format!("USB error: {e}."),
	}
}

fn permission(m: &str) -> String {
	// nspired's message already carries the udev rule.
	if m.contains("udev") {
		format!("{m}\nThese commands need root: ask the user to run them, then retry.")
	} else {
		format!(
			"No permission to open the calculator: {m}. A udev rule for TI-Nspire handhelds (USB vendor 0451) is \
			 missing; list_calculators shows the fix."
		)
	}
}

fn busy(m: &str) -> String {
	format!(
		"Another program holds the calculator's USB connection: {m}. Close it (another nspire command, TI's \
		 software) or start nspired, which shares the calculator between programs, then retry."
	)
}

/// No calculator could be opened.
pub fn connect(e: ConnectError) -> String {
	match e {
		ConnectError::NoDevice => "No TI-Nspire calculator is connected. Ask the user to plug it in with a USB cable \
		                           and switch it on."
			.into(),
		ConnectError::Ambiguous {
			selector: Selector::Any,
			candidates,
		} => format!(
			"{} calculators are connected ({}). Pass `device` (an index, USB port, ID or name from list_calculators).",
			candidates.len(),
			candidates
				.iter()
				.map(|c| c.name.as_str())
				.collect::<Vec<_>>()
				.join(", ")
		),
		e @ ConnectError::Ambiguous { .. } => format!("{e}, and pass it as `device`."),
		e @ ConnectError::NotFound { .. } => {
			format!("{e}. Pass `device` (an index, USB port, ID or name from list_calculators).")
		}
		ConnectError::PermissionDenied(m) => permission(&m),
		ConnectError::Busy(m) => busy(&m),
		ConnectError::Link(e) => link(e),
		e => e.to_string(),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn messages_are_actionable() {
		assert!(link(Error::NotFound("/a.tns".into())).contains("/a.tns"));
		assert!(link(Error::StorageFull).contains("calculator_info"));
		assert!(link(Error::Transport(TransportError::Disconnected)).contains("reconnect"));
		let fix = nspired::permission_fix("usb:1-9");
		let m = link(Error::Transport(TransportError::PermissionDenied(fix.clone())));
		assert!(m.starts_with(&fix) && m.contains("root"));
		assert!(connect(ConnectError::NoDevice).contains("plug it in"));
		assert!(connect(ConnectError::Link(Error::StorageFull)).contains("storage is full"));
		assert!(link(Error::NotAllowed("/Exit Test Mode.tns: ends Press-to-Test".into())).contains("do not retry"));
		let m = link(Error::CalculatorBusy("write /a.tns: the calculator is busy".into()));
		assert!(
			m.starts_with("The calculator is busy: write /a.tns") && m.contains("Try again"),
			"{m}"
		);
	}
}
