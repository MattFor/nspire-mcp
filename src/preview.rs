//! `read_document`: what a `.tns` document holds, from nspire-tns's preview model.

use nspire_tns::{Column, Document, PageContent, VariableKind};
use schemars::JsonSchema;
use serde::Serialize;

/// A decoded document.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Preview {
	/// The document's path on the calculator.
	pub path: String,
	/// Size in bytes.
	pub size: u64,
	/// Software that last saved it, e.g. "6.4.0.74 CAS", when recorded.
	pub saved_by: Option<String>,
	/// The author marked the document read-only.
	pub read_only: bool,
	/// Problems in order. Each has its own variables; its pages are numbered problem.page (1.1, 1.2, ...).
	pub problems: Vec<Problem>,
	/// Oddities found while reading (damaged entries, missing sources).
	pub warnings: Vec<String>,
}

/// A problem: pages sharing one set of variables.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Problem {
	/// Pages in order.
	pub pages: Vec<Page>,
	/// Variables stored in the problem.
	pub variables: Vec<Variable>,
}

/// A page; split pages have several panes.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Page {
	/// Page number as the handheld shows it, e.g. "1.2".
	pub number: String,
	/// Applications on the page.
	pub panes: Vec<Pane>,
}

/// One application on a page.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Pane {
	/// Application, e.g. "Notes", "Python", "Calculator", "Graphs & Geometry".
	pub app: String,
	/// What can be shown of it.
	pub content: Content,
}

/// The previewable content of a pane.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Content {
	/// Notes text, paragraphs separated by newlines.
	Notes {
		/// The text.
		text: String,
	},
	/// Question text (answers are not shown).
	Question {
		/// The text.
		text: String,
	},
	/// Calculator history, oldest first.
	Calculator {
		/// Entries.
		history: Vec<CalcEntry>,
	},
	/// A Python program.
	Python {
		/// Program file name, e.g. "hello.py".
		name: String,
		/// Source code, or null if the document lacks it.
		source: Option<String>,
		/// The editor had unsaved changes.
		unsaved_changes: bool,
	},
	/// A TI-Basic program or function.
	TiBasic {
		/// Name.
		name: String,
		/// "Prgm" or "Func".
		kind: String,
		/// "LibPub", "LibPriv" or empty.
		visibility: String,
		/// Last stored definition.
		source: String,
	},
	/// A Lua script.
	Lua {
		/// Script title.
		title: Option<String>,
		/// Lua API level, e.g. "2.7".
		api_level: Option<String>,
		/// Source code.
		source: String,
	},
	/// Lists & Spreadsheet columns.
	Spreadsheet {
		/// Columns in order.
		columns: Vec<SheetColumn>,
	},
	/// Nothing to show beyond the application (graphs, statistics, shells).
	None,
}

/// One Calculator history entry.
#[derive(Debug, Serialize, JsonSchema)]
pub struct CalcEntry {
	/// What was entered, as linear text.
	pub input: String,
	/// The result shown (empty if none).
	pub result: String,
}

/// A spreadsheet column.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SheetColumn {
	/// Column letter: A, B, ..., AA.
	pub letter: String,
	/// The list variable the column is bound to.
	pub name: Option<String>,
	/// Column formula.
	pub formula: Option<String>,
	/// Stored cells.
	pub cells: Vec<SheetCell>,
}

/// A spreadsheet cell.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SheetCell {
	/// Row, from 1.
	pub row: u32,
	/// Cell formula.
	pub formula: Option<String>,
	/// Value.
	pub value: Option<String>,
}

/// A stored variable.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Variable {
	/// Name.
	pub name: String,
	/// "list", "matrix", "number", "string", "function", "program" or "other".
	pub kind: String,
	/// Value as linear TI math text; programs and functions one line per line.
	pub value: String,
	/// Parameters of functions and programs.
	pub params: Option<String>,
}

/// Column letters as on the handheld: A..Z, AA..
fn letters(mut i: usize) -> String {
	let mut s = String::new();
	loop {
		s.insert(0, char::from(b'A' + (i % 26) as u8));
		if i < 26 {
			return s;
		}
		i = i / 26 - 1;
	}
}

fn column(i: usize, c: &Column) -> SheetColumn {
	SheetColumn {
		letter: letters(i),
		name: c.name.clone(),
		formula: c.formula.clone(),
		cells: c
			.cells
			.iter()
			.map(|x| SheetCell {
				row: x.row,
				formula: x.formula.clone(),
				value: x.value.clone(),
			})
			.collect(),
	}
}

fn content(c: &PageContent) -> Content {
	match c {
		PageContent::Notes(t) => Content::Notes { text: t.plain_text() },
		PageContent::Question(t) => Content::Question { text: t.plain_text() },
		PageContent::Calculator(h) => Content::Calculator {
			history: h
				.iter()
				.map(|e| CalcEntry {
					input: e.input.clone(),
					result: e.result.clone(),
				})
				.collect(),
		},
		PageContent::Python { name, source, dirty } => Content::Python {
			name: name.clone(),
			source: source.clone(),
			unsaved_changes: *dirty,
		},
		PageContent::Program {
			name,
			kind,
			visibility,
			source,
		} => Content::TiBasic {
			name: name.clone(),
			kind: kind.clone(),
			visibility: visibility.trim().to_owned(),
			source: source.clone(),
		},
		PageContent::Lua {
			title,
			api_level,
			source,
		} => Content::Lua {
			title: title.clone(),
			api_level: api_level.clone(),
			source: source.clone(),
		},
		PageContent::Spreadsheet(cols) => Content::Spreadsheet {
			columns: cols.iter().enumerate().map(|(i, c)| column(i, c)).collect(),
		},
		_ => Content::None,
	}
}

fn kind(k: VariableKind) -> &'static str {
	match k {
		VariableKind::List => "list",
		VariableKind::Matrix => "matrix",
		VariableKind::Number => "number",
		VariableKind::String => "string",
		VariableKind::Function => "function",
		VariableKind::Program => "program",
		_ => "other",
	}
}

impl Preview {
	/// The preview of `doc`, read from `path`.
	pub fn new(path: String, size: u64, doc: &Document) -> Preview {
		Preview {
			path,
			size,
			saved_by: doc.saved_by.clone(),
			read_only: doc.read_only,
			problems: doc
				.problems
				.iter()
				.enumerate()
				.map(|(pi, p)| Problem {
					pages: p
						.pages
						.iter()
						.enumerate()
						.map(|(gi, g)| Page {
							number: format!("{}.{}", pi + 1, gi + 1),
							panes: g
								.panes
								.iter()
								.map(|pane| Pane {
									app: pane.kind.to_string(),
									content: content(&pane.content),
								})
								.collect(),
						})
						.collect(),
					variables: p
						.variables
						.iter()
						.map(|v| Variable {
							name: v.name.clone(),
							kind: kind(v.kind).to_owned(),
							// TI math text separates program lines with CR and `:`.
							value: v.value.replace("\r:", "\n").replace('\r', "\n"),
							params: v.params.clone(),
						})
						.collect(),
				})
				.collect(),
			warnings: doc.warnings.clone(),
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn column_letters() {
		assert_eq!(letters(0), "A");
		assert_eq!(letters(25), "Z");
		assert_eq!(letters(26), "AA");
		assert_eq!(letters(701), "ZZ");
		assert_eq!(letters(702), "AAA");
	}

	#[test]
	fn notes_and_python() {
		let doc = Document::read(&nspire_tns::notes("T", "a\nb").expect("notes")).expect("readable");
		let p = Preview::new("/n.tns".into(), 1, &doc);
		assert_eq!(p.problems[0].pages[0].number, "1.1");
		assert_eq!(p.problems[0].pages[0].panes[0].app, "Notes");
		assert!(matches!(&p.problems[0].pages[0].panes[0].content, Content::Notes { text } if text == "T\na\nb"));
		let doc = Document::read(&nspire_tns::python_program("h", "print(1)\n").expect("py")).expect("readable");
		let p = Preview::new("/h.tns".into(), 1, &doc);
		assert!(matches!(
			&p.problems[0].pages[0].panes[0].content,
			Content::Python { name, source: Some(s), unsaved_changes: false } if name == "h.py" && s == "print(1)\n"
		));
	}
}
