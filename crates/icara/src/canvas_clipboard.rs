//! Clipboard events arrive between widget updates in the browser. Only the
//! focused field owns its selection and can take the resulting edit.

use crate::system_keyboard::Edit;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::{Rc, Weak};

thread_local! {
    static FOCUSED: RefCell<Option<Weak<RefCell<Selection>>>> = const { RefCell::new(None) };
}

/// Route the clipboard of fields without a system keyboard through the page.
pub fn install() {
    FOCUSED.with_borrow_mut(|field| *field = Some(Weak::new()));
}

#[derive(Default)]
struct Selection {
    range: Range<usize>,
    /// Always empty for a password.
    text: String,
    replacement: Option<String>,
}

fn focused() -> Option<Rc<RefCell<Selection>>> {
    FOCUSED.with_borrow(|field| field.as_ref()?.upgrade())
}

/// Whether a canvas field has the clipboard.
#[must_use]
pub fn active() -> bool {
    focused().is_some()
}

/// Gives the selection to the page. A cut deletes it only if the page took it.
#[must_use]
pub fn copy(cut: bool, write: impl FnOnce(&str) -> bool) -> bool {
    let Some(field) = focused() else {
        return false;
    };
    let mut field = field.borrow_mut();
    if field.text.is_empty() || !write(&field.text) {
        return false;
    }
    if cut {
        field.replacement = Some(String::new());
    }
    true
}

/// Replaces the selection with plain text when the browser supplied any.
#[must_use]
pub fn paste(text: String) -> bool {
    let Some(field) = focused().filter(|_| !text.is_empty()) else {
        return false;
    };
    field.borrow_mut().replacement = Some(text);
    true
}

#[derive(Default)]
pub(crate) struct Field(Option<Rc<RefCell<Selection>>>);

impl Field {
    pub(crate) fn update(
        &mut self,
        value: &str,
        selected: impl FnOnce() -> Range<usize>,
        password: bool,
        line: bool,
    ) -> Option<Edit> {
        FOCUSED.with_borrow_mut(|focused| {
            let focus = focused.as_mut()?;
            let field = self.0.get_or_insert_default();
            let range = selected();
            let text = if password {
                ""
            } else {
                value.get(range.clone())?
            };
            let mut last = field.borrow_mut();
            let replacement = last.replacement.take().filter(|_| {
                focus.ptr_eq(&Rc::downgrade(field)) && last.range == range && last.text == text
            });
            *focus = Rc::downgrade(field);
            last.range.clone_from(&range);
            text.clone_into(&mut last.text);
            let mut insert = replacement?;
            if line && !insert.is_empty() {
                insert.retain(|c| !c.is_control());
                if insert.is_empty() {
                    return None;
                }
            }
            last.text.clear();
            let mut edited = value.to_owned();
            let caret = range.start + insert.len();
            edited.replace_range(range, &insert);
            Some(Edit::Text {
                value: edited,
                selection: caret..caret,
                typed: true,
            })
        })
    }
}
