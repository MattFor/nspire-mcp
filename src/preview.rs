//! `read_document`: what a `.tns` document holds, from nspire-tns's preview model.

use nspire_tns::{Column, Document, PageContent, VariableKind};
use schemars::JsonSchema;
use serde::Serialize;

/// Most bytes of JSON `read_document` returns unless asked for the whole document or one page (about 6000
/// tokens; clients cut tool results at about 25 000).
pub const CAP: usize = 24_000;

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
	/// Set when the reply was cut: what was left out and how to get it.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub truncated: Option<String>,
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
			truncated: None,
		}
	}

	/// Keep only page `number` ("1.2"), without stored variables.
	pub fn only_page(&mut self, number: &str) -> Result<(), String> {
		let all: Vec<String> = self
			.problems
			.iter()
			.flat_map(|p| &p.pages)
			.map(|g| g.number.clone())
			.collect();
		if !all.iter().any(|n| n == number) {
			return Err(format!(
				"{} has no page {number}; its pages are {}.",
				self.path,
				all.join(", ")
			));
		}
		for p in &mut self.problems {
			p.pages.retain(|g| g.number == number);
			p.variables.clear();
		}
		Ok(())
	}

	/// Cut the reply at about `cap` bytes of JSON: the page that crosses the limit is cut short (or left out when
	/// little room is left), and what follows it is left out.
	pub fn cap(&mut self, cap: usize) {
		if json_len(self) <= cap {
			return;
		}
		// The note and the fields around the problems.
		let mut used = json_len(&self.warnings) + self.path.len() + 400;
		let mut cut = None;
		'problems: for (pi, p) in self.problems.iter_mut().enumerate() {
			for (gi, g) in p.pages.iter_mut().enumerate() {
				let size = json_len(g);
				if used + size > cap {
					let room = cap.saturating_sub(used);
					let inside = room >= cap / 4;
					if inside {
						g.cut(room);
					}
					cut = Some((pi, gi, inside));
					break 'problems;
				}
				used += size;
			}
			used += json_len(&p.variables);
			if used > cap {
				cut = Some((pi, p.pages.len(), false));
				break;
			}
		}
		let Some((pi, gi, inside)) = cut else {
			return;
		};
		let kept = gi + usize::from(inside);
		let left: Vec<&str> = self.problems[pi].pages[kept..]
			.iter()
			.chain(self.problems[pi + 1..].iter().flat_map(|p| &p.pages))
			.map(|g| g.number.as_str())
			.collect();
		let mut parts = Vec::new();
		if inside {
			let n = &self.problems[pi].pages[gi].number;
			parts.push(format!(
				"page {n} is cut short (all of it: page: \"{n}\" with full: true)"
			));
		}
		if let (Some(first), Some(last)) = (left.first(), left.last()) {
			let pages = if first == last {
				format!("page {first} is")
			} else {
				format!("pages {first} to {last} are")
			};
			parts.push(format!("{pages} left out (the next: page: \"{first}\")"));
		}
		parts.push(format!("the stored variables from problem {} on are left out", pi + 1));
		self.truncated = Some(format!(
			"Cut at about {cap} bytes: {}. full: true returns everything.",
			parts.join("; ")
		));
		self.problems.truncate(pi + 1);
		if kept == 0 {
			self.problems.pop();
		} else {
			self.problems[pi].pages.truncate(kept);
			self.problems[pi].variables.clear();
		}
	}
}

impl Page {
	/// Shorten to about `room` bytes of JSON: whole panes while they fit, then part of the next one.
	fn cut(&mut self, room: usize) {
		let mut room = room.saturating_sub(json_len(&self.number) + 40);
		let mut kept = 0;
		for pane in &mut self.panes {
			kept += 1;
			let size = json_len(pane);
			if size <= room {
				room -= size;
				continue;
			}
			pane.content.cut(room.saturating_sub(json_len(&pane.app) + 80));
			break;
		}
		self.panes.truncate(kept);
	}
}

impl Content {
	/// Shorten the text, source, history or cells to about `room` bytes of JSON.
	fn cut(&mut self, room: usize) {
		match self {
			Content::Notes { text } | Content::Question { text } => cut_text(text, room),
			Content::Python { source: Some(s), .. }
			| Content::TiBasic { source: s, .. }
			| Content::Lua { source: s, .. } => cut_text(s, room),
			Content::Calculator { history } => keep_fitting(history, &mut { room }),
			Content::Spreadsheet { columns } => {
				let mut room = room;
				for c in columns.iter_mut() {
					room = room.saturating_sub(json_len(&c.letter) + json_len(&c.name) + json_len(&c.formula) + 40);
					keep_fitting(&mut c.cells, &mut room);
				}
			}
			Content::Python { source: None, .. } | Content::None => {}
		}
	}
}

/// Shorten `s` to about `room` bytes of JSON, at a character boundary.
fn cut_text(s: &mut String, room: usize) {
	let mut used = 2;
	let end = s.char_indices().find_map(|(i, c)| {
		used += match c {
			'"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
			c if c < ' ' => 6,
			c => c.len_utf8(),
		};
		(used > room).then_some(i)
	});
	if let Some(end) = end {
		s.truncate(end);
	}
}

/// Keep the leading items of `v` that fit in `room` bytes of JSON, and take their size from it.
fn keep_fitting<T: Serialize>(v: &mut Vec<T>, room: &mut usize) {
	let mut kept = 0;
	for item in v.iter() {
		let size = json_len(item) + 1;
		if size > *room {
			break;
		}
		*room -= size;
		kept += 1;
	}
	v.truncate(kept);
}

/// Length of `v` as JSON.
fn json_len<T: Serialize + ?Sized>(v: &T) -> usize {
	serde_json::to_string(v).map_or(usize::MAX, |s| s.len())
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

	fn notes_page(number: &str, len: usize) -> Page {
		Page {
			number: number.into(),
			panes: vec![Pane {
				app: "Notes".into(),
				content: Content::Notes { text: "x".repeat(len) },
			}],
		}
	}

	fn three_pages() -> Preview {
		let var = Variable {
			name: "a".into(),
			kind: "number".into(),
			value: "1".into(),
			params: None,
		};
		Preview {
			path: "/d.tns".into(),
			size: 1,
			saved_by: None,
			read_only: false,
			problems: vec![
				Problem {
					pages: vec![notes_page("1.1", 9000), notes_page("1.2", 9000)],
					variables: vec![var],
				},
				Problem {
					pages: vec![notes_page("2.1", 9000)],
					variables: Vec::new(),
				},
			],
			warnings: Vec::new(),
			truncated: None,
		}
	}

	#[test]
	fn a_long_document_is_cut() {
		let mut p = three_pages();
		p.cap(CAP);
		assert!(json_len(&p) <= CAP);
		assert_eq!(p.problems.len(), 1);
		assert_eq!(p.problems[0].pages.len(), 2);
		assert_eq!(p.problems[0].variables.len(), 1, "they fit");
		let note = p.truncated.as_deref().unwrap_or_default();
		assert!(
			note.contains("page 2.1 is left out") && note.contains("page: \"2.1\""),
			"{note}"
		);
		// The first page alone is too long: it is cut short, the rest left out.
		let mut p = three_pages();
		p.cap(1000);
		assert!(json_len(&p) <= 1000, "{}", json_len(&p));
		let Content::Notes { text } = &p.problems[0].pages[0].panes[0].content else {
			panic!("notes")
		};
		assert!(text.len() > 300 && text.len() < 600, "{}", text.len());
		let note = p.truncated.unwrap_or_default();
		assert!(
			note.contains("page 1.1 is cut short") && note.contains("pages 1.2 to 2.1 are left out"),
			"{note}"
		);
		let mut p = three_pages();
		p.cap(100_000);
		assert!(p.truncated.is_none());
		assert_eq!(p.problems[1].pages.len(), 1);
	}

	#[test]
	fn one_page() {
		let mut p = three_pages();
		p.only_page("1.2").unwrap();
		let left: Vec<_> = p
			.problems
			.iter()
			.flat_map(|q| &q.pages)
			.map(|g| g.number.as_str())
			.collect();
		assert_eq!(left, ["1.2"]);
		assert!(p.problems[0].variables.is_empty());
		let e = three_pages().only_page("3.1").unwrap_err();
		assert_eq!(e, "/d.tns has no page 3.1; its pages are 1.1, 1.2, 2.1.");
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
