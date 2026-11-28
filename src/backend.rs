//! Where calculators come from.

use nspire_link::Calculator;
use nspired::{ConnectError, DeviceSummary, Selector};

/// A source of calculators. The server opens one per tool call and closes it afterwards, so the calculator
/// stays free for the daemon, the file manager and other programs between calls.
pub trait Backend: Send + Sync + 'static {
	/// Every connected calculator.
	fn list_devices(&self) -> Result<Vec<DeviceSummary>, ConnectError>;

	/// Open the calculator `selector` picks.
	fn connect(&self, selector: &Selector) -> Result<Box<dyn Calculator>, ConnectError>;
}

/// Real calculators: through the `nspired` daemon when it runs (shared with the automount and other programs),
/// otherwise over USB directly.
#[derive(Clone, Copy, Debug, Default)]
pub struct Nspired;

impl Backend for Nspired {
	fn list_devices(&self) -> Result<Vec<DeviceSummary>, ConnectError> {
		nspired::list_devices()
	}

	fn connect(&self, selector: &Selector) -> Result<Box<dyn Calculator>, ConnectError> {
		nspired::connect(selector)
	}
}
