//! An area with its texts in every language.

use crate::file::{read, Item};
use crate::{test_language, Flaw, Form, Gap, Piece, What, ENGLISH};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The attribute with the words for a finger, where those for a mouse say click.
const TOUCH: &str = "touch";
/// The language [`test_language`] makes, which has no folder.
const TEST: &str = "test";

#[derive(Debug, thiserror::Error)]
#[error("{} can't be read: {why}", path.display())]
pub struct OpenError {
    path: PathBuf,
    why: std::io::Error,
}

/// The texts of one file.
#[derive(Debug)]
pub struct Area {
    pub texts: Vec<Text>,
    /// What is wrong in English, which stops the build.
    pub flaws: Vec<Flaw>,
    /// The texts of a translation that show in English.
    pub untranslated: Vec<Untranslated>,
    /// Every file read, for the compiler to watch.
    pub files: Vec<PathBuf>,
}

/// A text, or one attribute of it but its words for a finger.
#[derive(Debug)]
pub struct Text {
    /// As in the file, with the attribute after a dot.
    pub id: String,
    pub line: usize,
    pub note: String,
    /// The gaps of the English text, in the order of the note.
    pub gaps: Vec<Gap>,
    /// The entry in the English file.
    pub source: String,
    pub english: Wording,
    pub test_language: Wording,
    /// The translations by the code of their language.
    pub translations: BTreeMap<String, Wording>,
}

/// The words of a text, without a [`Piece::Named`] in them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wording {
    pub words: Vec<Piece>,
    /// The words for a finger, `None` where they are the same.
    pub touch: Option<Vec<Piece>>,
}

/// A text of a translation the app can't use.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{language}: {id} {why}")]
pub struct Untranslated {
    pub language: String,
    pub id: String,
    pub why: Why,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Why {
    #[error("is missing, so it shows in English")]
    Missing,
    #[error("has the gap ${0}, which the English text lacks, so it shows in English")]
    UnknownGap(String),
    #[error("chooses a form by ${0}, which is no number, so it shows in English")]
    NoNumber(String),
    #[error("shows in English. {0}")]
    Broken(What),
    #[error("leaves out ${0}")]
    LeavesOut(String),
    #[error("has no words for a finger")]
    NoTouch,
    #[error("is not in English, so nothing shows it")]
    Unknown,
}

/// Reads the area `area` of the catalog in `folder`, with the areas its texts name.
///
/// # Errors
///
/// Returns an error if the folder or an English file can't be read.
pub fn read_area(folder: &Path, area: &str) -> Result<Area, OpenError> {
    let catalog = Catalog::open(folder)?;
    let english = catalog.file(ENGLISH, area)?;
    let translations: Vec<(&str, Rc<File>)> = (catalog.languages.iter())
        .filter_map(|language| Some((language.as_str(), catalog.file(language, area).ok()?)))
        .collect();
    let mut flaws = english.flaws.clone();
    let mut untranslated = Vec::new();
    let mut texts = Vec::new();
    let mut seen = BTreeSet::new();
    for item in &english.items {
        let mut flaw = |what| {
            flaws.push(Flaw {
                file: english.name.clone(),
                line: item.line,
                what,
            });
        };
        if let Err(what) = check_name(area, &item.id) {
            flaw(what);
        }
        if !seen.insert(&item.id) {
            flaw(What::Twice(item.id.clone()));
        }
        for attribute in item.parts() {
            let id =
                attribute.map_or_else(|| item.id.clone(), |name| format!("{}.{name}", item.id));
            match catalog.english(item, &id, attribute) {
                Ok((english, test_language, gaps)) => {
                    let mut text = Text {
                        id,
                        line: item.line,
                        note: item.note.clone(),
                        gaps,
                        source: item.source.clone(),
                        english,
                        test_language,
                        translations: BTreeMap::new(),
                    };
                    for (language, file) in &translations {
                        let (words, whys) =
                            catalog.translated(language, file, item, attribute, &text);
                        if let Some(words) = words {
                            text.translations.insert((*language).to_owned(), words);
                        }
                        untranslated.extend(whys.into_iter().map(|why| Untranslated {
                            language: (*language).to_owned(),
                            id: text.id.clone(),
                            why,
                        }));
                    }
                    texts.push(text);
                }
                Err(what) => flaw(what),
            }
        }
    }
    for (language, file) in &translations {
        let unknown = file.items.iter().filter(|item| !seen.contains(&item.id));
        untranslated.extend(unknown.map(|item| Untranslated {
            language: (*language).to_owned(),
            id: item.id.clone(),
            why: Why::Unknown,
        }));
    }
    let files = catalog.files.into_inner();
    let files = (files.into_values())
        .filter_map(|file| file.exists.then_some(file.path.clone()))
        .collect();
    Ok(Area {
        texts,
        flaws,
        untranslated,
        files,
    })
}

fn check_name(area: &str, id: &str) -> Result<(), What> {
    let small =
        |letter: char| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == '-';
    if !id.chars().all(small) {
        return Err(What::Letters(id.to_owned()));
    }
    let after = id
        .strip_prefix(area)
        .and_then(|rest| rest.strip_prefix('-'));
    after.map(|_| ()).ok_or_else(|| What::Prefix {
        id: id.to_owned(),
        area: area.to_owned(),
    })
}

struct File {
    path: PathBuf,
    /// Below the folder of the catalog.
    name: String,
    exists: bool,
    items: Vec<Item>,
    flaws: Vec<Flaw>,
}

struct Catalog {
    folder: PathBuf,
    /// The names of the English files.
    areas: Vec<String>,
    /// The codes of all languages but English.
    languages: Vec<String>,
    files: RefCell<BTreeMap<(String, String), Rc<File>>>,
}

impl Catalog {
    fn open(folder: &Path) -> Result<Self, OpenError> {
        let mut languages = names_in(folder, |path| {
            path.is_dir().then(|| path.file_name())?.map(Into::into)
        })?;
        languages.retain(|language| language != ENGLISH);
        let areas = names_in(&folder.join(ENGLISH), |path| {
            let ftl = path.extension().is_some_and(|extension| extension == "ftl");
            ftl.then(|| path.file_stem())?.map(Into::into)
        })?;
        Ok(Self {
            folder: folder.to_owned(),
            areas,
            languages,
            files: RefCell::default(),
        })
    }

    /// The file of an area, empty where a translation has none.
    fn file(&self, language: &str, area: &str) -> Result<Rc<File>, OpenError> {
        let key = (language.to_owned(), area.to_owned());
        if let Some(file) = self.files.borrow().get(&key) {
            return Ok(Rc::clone(file));
        }
        let name = format!("{language}/{area}.ftl");
        let path = self.folder.join(&name);
        let source = match std::fs::read_to_string(&path) {
            Ok(source) => Some(source),
            Err(_) if language != ENGLISH => None,
            Err(why) => return Err(OpenError { path, why }),
        };
        let (items, flaws) = source
            .as_deref()
            .map_or_else(Default::default, |s| read(&name, s));
        let file = Rc::new(File {
            path,
            name,
            exists: source.is_some(),
            items,
            flaws,
        });
        self.files.borrow_mut().insert(key, Rc::clone(&file));
        Ok(file)
    }

    /// The words in English and in the test language, and the gaps in them.
    fn english(
        &self,
        item: &Item,
        id: &str,
        attribute: Option<&str>,
    ) -> Result<(Wording, Wording, Vec<Gap>), What> {
        let resolve = |pieces: &Result<Vec<Piece>, What>| {
            let pieces = pieces.clone()?;
            let mut above = vec![id.to_owned()];
            let english = self.resolved(ENGLISH, &pieces, &mut above)?;
            let made = self.resolved(TEST, &test_language::made_from(&pieces), &mut above)?;
            Ok((english, made))
        };
        let words = item.part(attribute);
        let (words, made) = resolve(words.expect("the caller lists the parts there are"))?;
        let touch = attribute.is_none().then(|| item.part(Some(TOUCH)));
        let touch = touch.flatten().map(resolve).transpose()?;
        let (touch, made_touch) = touch.unzip();
        let mut used = Used::default();
        used.add(&words);
        used.add(touch.as_deref().unwrap_or_default());
        for gap in &used.gaps {
            let explained = item.gaps.iter().find(|known| known.name == *gap);
            let explained = explained.ok_or_else(|| What::Unexplained {
                id: id.to_owned(),
                gap: gap.clone(),
            })?;
            if used.chosen_by.contains(gap) && !explained.number {
                return Err(What::NoNumber {
                    id: id.to_owned(),
                    gap: gap.clone(),
                });
            }
        }
        let gaps = item.gaps.iter().filter(|gap| used.gaps.contains(&gap.name));
        let made = Wording {
            words: made,
            touch: made_touch,
        };
        Ok((Wording { words, touch }, made, gaps.cloned().collect()))
    }

    /// The words of `text` in `language` and what is to be said about them. Without words it shows
    /// in English.
    fn translated(
        &self,
        language: &str,
        file: &File,
        english: &Item,
        attribute: Option<&str>,
        text: &Text,
    ) -> (Option<Wording>, Vec<Why>) {
        let Some(item) = file.items.iter().find(|item| item.id == english.id) else {
            return (None, vec![Why::Missing]);
        };
        let usable = |pieces: &Result<Vec<Piece>, What>| {
            let mut above = vec![text.id.clone()];
            let pieces = pieces
                .clone()
                .and_then(|p| self.resolved(language, &p, &mut above));
            let pieces = pieces.map_err(Why::Broken)?;
            let mut used = Used::default();
            used.add(&pieces);
            for gap in &used.gaps {
                let known = text.gaps.iter().find(|known| known.name == *gap);
                let known = known.ok_or_else(|| Why::UnknownGap(gap.clone()))?;
                if used.chosen_by.contains(gap) && !known.number {
                    return Err(Why::NoNumber(gap.clone()));
                }
            }
            Ok((pieces, used))
        };
        let (words, used) = match item.part(attribute).map(usable) {
            None => return (None, vec![Why::Missing]),
            Some(Err(why)) => return (None, vec![why]),
            Some(Ok(words)) => words,
        };
        let mut whys: Vec<Why> = (text.gaps.iter())
            .filter(|gap| !used.gaps.contains(&gap.name))
            .map(|gap| Why::LeavesOut(gap.name.clone()))
            .collect();
        let touch =
            text.english
                .touch
                .as_ref()
                .and_then(|_| match item.part(Some(TOUCH)).map(usable) {
                    None => {
                        whys.push(Why::NoTouch);
                        None
                    }
                    Some(Err(why)) => {
                        whys.push(why);
                        None
                    }
                    Some(Ok((words, _))) => Some(words),
                });
        (Some(Wording { words, touch }), whys)
    }

    /// `pieces` with the words of each text they name. `above` are the texts on the way here.
    fn resolved(
        &self,
        language: &str,
        pieces: &[Piece],
        above: &mut Vec<String>,
    ) -> Result<Vec<Piece>, What> {
        let mut resolved = Vec::new();
        for piece in pieces {
            match piece {
                Piece::Words(words) => crate::file::add_words(&mut resolved, words),
                Piece::Gap(_) => resolved.push(piece.clone()),
                Piece::Named(named) => {
                    let id = above.first().cloned().unwrap_or_default();
                    if above.contains(named) {
                        return Err(What::Circle { id });
                    }
                    let words = self
                        .named(language, named)
                        .or_else(|| self.named(ENGLISH, named));
                    let words = words.ok_or_else(|| What::NoText {
                        id: id.clone(),
                        named: named.clone(),
                    })??;
                    above.push(named.clone());
                    for piece in self.resolved(language, &words, above)? {
                        let Piece::Words(words) = piece else {
                            let named = named.clone();
                            return Err(What::NamedGaps { id, named });
                        };
                        crate::file::add_words(&mut resolved, &words);
                    }
                    above.pop();
                }
                Piece::Choice { gap, forms, other } => {
                    let forms = forms
                        .iter()
                        .map(|(form, words)| Ok((*form, self.resolved(language, words, above)?)));
                    resolved.push(Piece::Choice {
                        gap: gap.clone(),
                        forms: forms.collect::<Result<Vec<(Form, _)>, What>>()?,
                        other: self.resolved(language, other, above)?,
                    });
                }
            }
        }
        Ok(resolved)
    }

    /// The words of the text `named` in any area, `None` without one in `language`.
    fn named(&self, language: &str, named: &str) -> Option<Result<Vec<Piece>, What>> {
        let (id, attribute) = named
            .split_once('.')
            .map_or((named, None), |(id, a)| (id, Some(a)));
        let areas = self.areas.iter().filter(|area| {
            let after = id.strip_prefix(area.as_str());
            after.is_some_and(|after| after.starts_with('-'))
        });
        let area = areas.max_by_key(|area| area.len())?;
        if language == TEST {
            let english = self.named(ENGLISH, named)?;
            return Some(english.map(|words| test_language::made_from(&words)));
        }
        let file = self.file(language, area).ok()?;
        let item = file.items.iter().find(|item| item.id == id)?;
        item.part(attribute).cloned()
    }
}

/// The names `name` makes of the entries of `folder`, sorted.
fn names_in(
    folder: &Path,
    name: impl Fn(&Path) -> Option<std::ffi::OsString>,
) -> Result<Vec<String>, OpenError> {
    let failed = |why| OpenError {
        path: folder.to_owned(),
        why,
    };
    let entries: Result<Vec<_>, _> = std::fs::read_dir(folder).map_err(failed)?.collect();
    let entries = entries.map_err(failed)?;
    let names = entries
        .iter()
        .filter_map(|entry| name(&entry.path())?.into_string().ok());
    let mut names: Vec<String> = names.collect();
    names.sort();
    Ok(names)
}

impl Item {
    /// The text itself, then its attributes but its words for a finger.
    fn parts(&self) -> impl Iterator<Item = Option<&str>> {
        let value = self.value.is_some().then_some(None);
        let attributes = self.attributes.iter().map(|(name, _)| name.as_str());
        let attributes = attributes.filter(|name| *name != TOUCH || self.value.is_none());
        value.into_iter().chain(attributes.map(Some))
    }

    fn part(&self, attribute: Option<&str>) -> Option<&Result<Vec<Piece>, What>> {
        let Some(name) = attribute else {
            return self.value.as_ref();
        };
        let mut attributes = self.attributes.iter();
        let attribute = attributes.find(|(of, _)| of == name);
        attribute.map(|(_, pieces)| pieces)
    }
}

/// The gaps some words use.
#[derive(Default)]
struct Used {
    gaps: BTreeSet<String>,
    /// Those that choose a form.
    chosen_by: BTreeSet<String>,
}

impl Used {
    fn add(&mut self, pieces: &[Piece]) {
        for piece in pieces {
            match piece {
                Piece::Words(_) | Piece::Named(_) => {}
                Piece::Gap(gap) => {
                    self.gaps.insert(gap.clone());
                }
                Piece::Choice { gap, forms, other } => {
                    self.gaps.insert(gap.clone());
                    self.chosen_by.insert(gap.clone());
                    for (_, words) in forms {
                        self.add(words);
                    }
                    self.add(other);
                }
            }
        }
    }
}
