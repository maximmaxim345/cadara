//! One record per visible part variant. Only the displayed cells leave the project.

use super::{words, Table};
use crate::{AssemblyWorkspace, Cx};
use project::{DataId, ProjectView};
use std::fmt::Write;
use std::sync::Weak;
use workspace::{Read, Request};
use workspace_kit::save::SaveError;

const MAX_FILE: usize = 1_000_000;
const MAX_CELL: usize = 32_000;

impl AssemblyWorkspace {
    /// Recheck the button's view and the accepted build before offering a file. A build may
    /// have been retried on the same project view since the table was drawn.
    pub(crate) fn save_parts_list(
        &mut self,
        cx: &mut Cx<'_>,
        view: &Weak<ProjectView>,
        data: DataId,
        save: impl FnOnce(&str, &[u8]) -> Result<Option<String>, SaveError>,
    ) {
        let read = cx.read();
        let Some(list) = &self.parts_list else { return };
        if !read.shown
            || !self.can_list_parts(&read)
            || read.shared.parts_collapsed
            || !read.layout.panels_shown
        {
            return;
        }
        let Ok(table) = &list.table else { return };
        if table.rows.is_empty() {
            return;
        }
        if read.data != data || !view.ptr_eq(&list.view) || !list.current(&read) {
            cx.request(Request::Notice(words::parts_csv_changed().to_owned()));
            return;
        }
        if list.generation != self.cache.generation() {
            let current = self.count_parts(&read);
            if current.table != list.table {
                self.parts_list = Some(current);
                cx.request(Request::Notice(words::parts_csv_changed().to_owned()));
                return;
            }
        }
        let Some(bytes) = file(table) else {
            cx.request(Request::FileError(words::parts_csv_limit(
                MAX_FILE, MAX_CELL,
            )));
            return;
        };
        let name = Self::source_name(&read, read.data);
        let stem = workspace_kit::export::files::stamped(&name, cx.export_stamp);
        let result = match save(&stem, &bytes) {
            Ok(Some(file)) if cfg!(target_arch = "wasm32") => {
                Request::Notice(words::parts_csv_downloading(file))
            }
            Ok(Some(file)) => Request::Notice(words::parts_csv_exported(file)),
            Ok(None) => return,
            Err(error) => Request::FileError(error.to_string()),
        };
        cx.request(result);
    }
}

/// UTF-8 with a byte order mark for spreadsheet readers. The total is a summary, not a part.
fn file(table: &Table) -> Option<Vec<u8>> {
    let mut out = String::from("\u{feff}");
    cell(&mut out, words::parts_part())?;
    out.push(',');
    cell(&mut out, words::parts_csv_details())?;
    out.push(',');
    cell(&mut out, words::parts_quantity())?;
    out.push_str("\r\n");
    for row in &table.rows {
        cell(&mut out, &row.name)?;
        out.push(',');
        cell(&mut out, &row.detail)?;
        write!(out, ",{}\r\n", row.quantity).expect("a String accepts text");
        if out.len() > MAX_FILE {
            return None;
        }
    }
    Some(out.into_bytes())
}

/// Quote text even when it contains no delimiter. Quotes alone do not stop a spreadsheet
/// from evaluating a formula. Look past any leading spacing, invisible or unfamiliar
/// characters instead of trying to enumerate everything an importer may strip.
fn cell(out: &mut String, text: &str) -> Option<()> {
    if text.len() > MAX_CELL || text.contains('\0') {
        return None;
    }
    let guard = text
        .chars()
        // Hangul fillers have the Unicode Letter property but can be invisible.
        .take_while(|&c| {
            !c.is_alphanumeric() || matches!(c, '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{ffa0}')
        })
        .any(|c| {
            matches!(
                c,
                '=' | '+' | '-' | '@' | '＝' | '＋' | '－' | '＠' | '\t' | '\r' | '\n'
            )
        });
    let len = text.len() + usize::from(guard);
    if len > MAX_CELL || out.len() + len + text.matches('"').count() + 2 > MAX_FILE {
        return None;
    }
    out.push('"');
    if guard {
        out.push('\'');
    }
    for ch in text.chars() {
        if ch == '"' {
            out.push('"');
        }
        out.push(ch);
    }
    out.push('"');
    Some(())
}
