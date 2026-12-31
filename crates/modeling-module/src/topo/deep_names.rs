//! The names a [`TopoName`] was made from in JSON, read and written without recursing into names
//! that nest deeper than [`deep::PLAIN`] (`project::deep`).

use super::name::{NameTag, SubshapeKind, TopoName};
use project::deep::{self, MAX_READ, PLAIN};
use serde::de::{Error as _, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uuid::Uuid;

/// A name without the names it was made from.
#[derive(Serialize)]
struct HeadRef<'a> {
    step: Uuid,
    kind: SubshapeKind,
    tag: &'a NameTag,
}

#[derive(Deserialize)]
struct Head {
    step: Uuid,
    kind: SubshapeKind,
    tag: NameTag,
}

impl TopoName {
    /// This name made anew from the names it comes from on. `stands_for` gives the name that
    /// counts in place of one, and `make` the new name from that and its new parents.
    ///
    /// It does not recurse, since a build does this to every name, and a browser has too little
    /// stack for the deepest ones.
    pub(super) fn rebuilt(
        &self,
        stands_for: impl Fn(&Self) -> &Self,
        make: impl Fn(&Self, Vec<Self>) -> Self,
    ) -> Self {
        let entered = |name| {
            let name = stands_for(name);
            let parents = Vec::with_capacity(name.parents.len());
            (name, name.parents.iter(), parents)
        };
        // Each name being made with its parents still to make and those made.
        let mut open = vec![entered(self)];
        loop {
            let (_, left, _) = open.last_mut().expect("the last one returns");
            if let Some(parent) = left.next() {
                open.push(entered(parent));
                continue;
            }
            let (name, _, parents) = open.pop().expect("it was there above");
            let done = make(name, parents);
            match open.last_mut() {
                Some((.., parents)) => parents.push(done),
                None => return done,
            }
        }
    }

    /// This name with another `tag` and other `parents`.
    pub(super) const fn with(&self, tag: NameTag, parents: Vec<Self>) -> Self {
        Self {
            step: self.step,
            kind: self.kind,
            tag,
            parents,
        }
    }
}

impl Clone for TopoName {
    fn clone(&self) -> Self {
        self.rebuilt(
            |name| name,
            |name, parents| name.with(name.tag.clone(), parents),
        )
    }
}

/// Whether `names` nest more than [`PLAIN`] levels.
fn are_deep(names: &[TopoName]) -> bool {
    let mut left = vec![(names, 1)];
    while let Some((names, level)) = left.pop() {
        if level > PLAIN && !names.is_empty() {
            return true;
        }
        left.extend(names.iter().map(|name| (&name.parents[..], level + 1)));
    }
    false
}

pub fn serialize<S: Serializer>(names: &[TopoName], serializer: S) -> Result<S::Ok, S::Error> {
    if are_deep(names) {
        let text = deep::mark(&write(names).map_err(serde::ser::Error::custom)?);
        serializer.serialize_str(&text)
    } else {
        names.serialize(serializer)
    }
}

pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<TopoName>, D::Error> {
    struct Names;

    impl<'de> Visitor<'de> for Names {
        type Value = Vec<TopoName>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str(texts::untranslated("a list of names"))
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut names = Vec::new();
            while let Some(name) = seq.next_element()? {
                names.push(name);
            }
            Ok(names)
        }

        fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<Self::Value, E> {
            let json = deep::marked(text)
                .ok_or_else(|| E::custom(texts::untranslated("a text is no list of names")))?;
            read(json).map_err(E::custom)
        }
    }

    deserializer.deserialize_any(Names)
}

/// The JSON of `names`, as they would serialize by themselves.
fn write(names: &[TopoName]) -> Result<String, serde_json::Error> {
    let mut json = vec![b'['];
    let mut open = vec![names.iter()];
    while let Some(names) = open.last_mut() {
        let Some(name) = names.next() else {
            open.pop();
            json.extend_from_slice(if open.is_empty() { b"]" } else { b"]}" });
            continue;
        };
        if json.last() == Some(&b'}') {
            json.push(b',');
        }
        let head = HeadRef {
            step: name.step,
            kind: name.kind,
            tag: &name.tag,
        };
        serde_json::to_writer(&mut json, &head)?;
        json.pop();
        json.extend_from_slice(b",\"parents\":[");
        open.push(name.parents.iter());
    }
    Ok(String::from_utf8(json).expect("JSON is text"))
}

/// A name being read.
#[derive(Default)]
struct Open {
    /// Its JSON so far, `null` in place of its parents.
    head: Vec<u8>,
    /// The containers open in it.
    depth: usize,
    /// The last text in it, which is the key of what comes next.
    text: std::ops::Range<usize>,
    /// `None` until the list of them started.
    parents: Option<Vec<TopoName>>,
}

/// The names of `json`, a list of them.
fn read(json: &str) -> Result<Vec<TopoName>, serde_json::Error> {
    let broken =
        || serde_json::Error::custom(texts::untranslated("the names of a face are damaged"));
    let json = json.as_bytes();
    if json.first() != Some(&b'[') {
        return Err(broken());
    }
    // The first holds the names of the list itself, and each of the others one name.
    let mut open = vec![Open {
        parents: Some(Vec::new()),
        ..Open::default()
    }];
    // Whether the next byte lies in a list of names rather than in a name.
    let mut in_list = true;
    let mut at = 1;
    while let Some(byte) = json.get(at) {
        let name = open.last_mut().ok_or_else(broken)?;
        if in_list {
            match byte {
                b'{' if open.len() <= MAX_READ => {
                    open.push(Open {
                        head: vec![b'{'],
                        depth: 1,
                        ..Open::default()
                    });
                    in_list = false;
                }
                b'{' => return Err(serde_json::Error::custom(deep::TooDeep)),
                b']' if open.len() == 1 => {
                    let rest = json[at + 1..].trim_ascii();
                    return if rest.is_empty() {
                        open.pop().and_then(|list| list.parents).ok_or_else(broken)
                    } else {
                        Err(broken())
                    };
                }
                b']' => in_list = false,
                b',' | b' ' | b'\n' | b'\r' | b'\t' => {}
                _ => return Err(broken()),
            }
            at += 1;
            continue;
        }
        if *byte == b'"' {
            let end = text_end(json, at).ok_or_else(broken)?;
            let start = name.head.len();
            name.head.extend_from_slice(&json[at..end]);
            name.text = start..name.head.len();
            at = end;
            continue;
        }
        at += 1;
        if *byte == b'[' && name.depth == 1 && name.head[name.text.clone()] == *b"\"parents\"" {
            if name.parents.replace(Vec::new()).is_some() {
                return Err(broken());
            }
            name.head.extend_from_slice(b"null");
            in_list = true;
            continue;
        }
        name.head.push(*byte);
        match byte {
            b'[' | b'{' => name.depth += 1,
            b']' | b'}' => name.depth -= 1,
            _ => {}
        }
        if name.depth == 0 {
            let read = open.pop().ok_or_else(broken)?;
            let Head { step, kind, tag } = serde_json::from_slice(&read.head)?;
            let around = open.last_mut().ok_or_else(broken)?;
            around.parents.as_mut().ok_or_else(broken)?.push(TopoName {
                step,
                kind,
                tag,
                parents: read.parents.ok_or_else(broken)?,
            });
            in_list = true;
        }
    }
    Err(broken())
}

/// The end of the text whose opening quote is at `at`, behind its closing one.
fn text_end(json: &[u8], at: usize) -> Option<usize> {
    let mut end = at + 1;
    loop {
        match json.get(end)? {
            b'"' => return Some(end + 1),
            b'\\' => end += 2,
            _ => end += 1,
        }
    }
}
