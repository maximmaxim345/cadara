//! JSON with the keys of every object in alphabetical order, as [`serde_json::Value`] writes it, made
//! without a tree of the value, which takes several times as long for a large sketch.

use serde::Serialize;
use std::ops::Range;

/// `value` as JSON whose objects list their keys in alphabetical order.
///
/// # Errors
/// Returns the [`serde_json::Error`] of a value that fails to serialize.
///
/// # Panics
/// Never, as sorting moves whole members of valid text.
pub fn to_string(value: &impl Serialize) -> Result<String, serde_json::Error> {
    let json = serde_json::to_string(value)?;
    let mut sorter = Sorter {
        json: json.as_bytes(),
        at: 0,
        out: Vec::with_capacity(json.len()),
        members: Vec::new(),
        moved: Vec::new(),
    };
    sorter.value();
    Ok(String::from_utf8(sorter.out).expect("whole members of valid text move"))
}

/// Copies compact JSON to `out`, each object with its members sorted.
struct Sorter<'a> {
    json: &'a [u8],
    at: usize,
    out: Vec<u8>,
    /// The members of the objects being copied, innermost last.
    members: Vec<Member>,
    /// Members in their new order on the way back to `out`.
    moved: Vec<u8>,
}

/// Where a member lies in the output, from the comma before it.
struct Member {
    key: Range<usize>,
    all: Range<usize>,
}

impl Sorter<'_> {
    fn value(&mut self) {
        match self.json[self.at] {
            b'{' => self.object(),
            b'[' => self.array(),
            b'"' => self.string(),
            _ => {
                let rest = &self.json[self.at..];
                let end = rest.iter().position(|b| matches!(b, b',' | b']' | b'}'));
                self.copy(end.unwrap_or(rest.len()));
            }
        }
    }

    fn copy(&mut self, len: usize) {
        self.out
            .extend_from_slice(&self.json[self.at..self.at + len]);
        self.at += len;
    }

    fn string(&mut self) {
        let mut len = 1;
        while self.json[self.at + len] != b'"' {
            len += if self.json[self.at + len] == b'\\' {
                2
            } else {
                1
            };
        }
        self.copy(len + 1);
    }

    fn array(&mut self) {
        self.copy(1);
        while self.json[self.at] != b']' {
            if self.json[self.at] == b',' {
                self.copy(1);
            }
            self.value();
        }
        self.copy(1);
    }

    fn object(&mut self) {
        let (first, start) = (self.members.len(), self.out.len());
        self.at += 1;
        while self.json[self.at] != b'}' {
            let from = self.out.len();
            self.at += usize::from(self.json[self.at] == b',');
            self.out.push(b',');
            self.string();
            let key = from + 2..self.out.len() - 1;
            // The colon.
            self.copy(1);
            self.value();
            self.members.push(Member {
                key,
                all: from..self.out.len(),
            });
        }
        let out = &mut self.out;
        let members = &mut self.members[first..];
        if !members.is_sorted_by(|a, b| out[a.key.clone()] <= out[b.key.clone()]) {
            members.sort_by(|a, b| out[a.key.clone()].cmp(&out[b.key.clone()]));
            self.moved.clear();
            for member in members {
                self.moved.extend_from_slice(&out[member.all.clone()]);
            }
            out[start..].copy_from_slice(&self.moved);
        }
        self.members.truncate(first);
        // The comma before the first member makes room for the brace.
        if out.len() == start {
            out.push(b'{');
        } else {
            out[start] = b'{';
        }
        self.copy(1);
    }
}
