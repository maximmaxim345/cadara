# Texts and languages

Scope: where the texts the user sees are written, how code asks for one, how
a translator works on them, and what is never translated.

Status: the mechanism is built. App settings, the boxes about sessions, the
Projects page (cards, search, recent documents and project actions), project
import, save and recovery notices, the shared toolbar, the History timeline,
the branch dialogs and the Assembly parts list use it. The files in
`texts/not-moved.txt` still hold their texts in code, and move area by area.

## 1. The catalog

- Every text the user sees is in `texts/<language>/<area>.ftl`, for example
  `texts/en/settings.ftl`. An area is a part of the app a reader knows, such as
  a dialog or a panel. English is complete, another language may lag behind.
- The name of a text starts with its area: `settings-close` is in
  `settings.ftl`. What several areas say alike is in `common.ftl`.
- The files are in the Fluent format (<https://projectfluent.org>). Weblate and
  other tools for translators read and write it.
- A text is a whole sentence with named gaps. It is never put together from
  pieces in code, so a translator sets the word order. Two texts that differ in
  a word are two texts.
- A text that depends on a count holds the forms itself, and each language has
  as many as it needs.

```ftl
# Button in the footer of the box App settings. It closes the box. One short word.
settings-close = Close

# Question before a project is deleted, on a computer. "The Trash" is the one of the system.
# $project: the name of the project, for example "Desk lamp".
# $count (number): how many documents are in it, for example 3.
projects-delete-project = { $count ->
    [0] Delete the project { $project }? It will be moved to the Trash.
    [one] Delete the project { $project } and the document inside it? It will be moved to the Trash.
   *[other] Delete the project { $project } and the { $count } documents inside it? It will be moved to the Trash.
}
```

### The note above a text

The `#` lines directly above a text are for the translator. They are all
somebody has who never saw the code, so they say:

- What the text is, as the first word: Button, Error, Heading, Hint, Label,
  Link, Menu entry, Name, Notice, Placeholder, Question, Search words,
  Sentence, State, Tab or Tip.
- Where it shows and when, and how much room there is where that is little.
- What the word means in CAD where it has more meanings, such as Flip, Draft,
  Blind or Shell.
- Each gap on a line of its own, `$name:` with what stands in it and an
  example. `(number)` after the name marks a count, which can choose a form.
- Lines that start with `##` or `###` are headings for the reader and belong to
  no text.

### Texts that name a control, and texts after another

- A sentence that names a button takes the button's own text:
  `Click [{ part-tool-rect }] in the toolbar.` So both always say the same, in
  every language. `[...]` stays the mark that draws a small button in lessons and
  goals. The named text can be of any area, but has no gaps of its own.
- A gap may hold a whole sentence, such as the reason after "The setting could
  not be saved." It never holds a part of one that a translator would have to
  bend, such as "the host" or a verb. Such a text exists once for each case.

### Click and tap

A text that says click, or press Enter, has the words for a finger beside it.
The app shows those after a touch:

```ftl
# Tip on a face while nothing is picked.
part-pick-face = Click a face
    .touch = Tap a face
```

`icara::pointer::tap_word`, which swaps the words in English texts that are still
in code, goes away with the last of them.

## 2. How code asks for a text

`texts` holds the language in use, the plural rules, the texts of `common.ftl`
and the marker of section 5. Its macro `area!` turns the files of an area into
Rust functions while the app compiles (`texts_macros`), as `text-catalog` reads
them. None of the three knows a UI, so module crates use them too.

```rust
texts::area!(words, "settings");

icara::pill_button(words::settings_open(), Some(open));
words::settings_name_kept(&name);
```

- A text without gaps is a function that returns `&'static str`. One with gaps
  takes them in the order of their lines in the note and returns a `String`.
- A wrong name, a missing or extra gap and a flaw in an English file are errors
  of the compiler, those of a file with its line.
- An attribute of a text, `.title = ...`, is a function of its own
  (`words::lesson_hole_title()`), but for `.touch`.
- The doc comment of the function is the English text and its note, so an editor
  shows them where the function is used.
- A table in code holds the function (`texts::Text`), never its result,
  since the language can change.
- A change to an area only rebuilds the crates that use the area.

### Errors and names from module crates

An error stays a value of an enum with its numbers and names in it. Its words
are made when it is shown:

```rust
#[error("{}", words::joining_bad_name(MAX_NAME))]
pub struct BadName;
```

So an error a web worker or a build thread found speaks the language of the
page that shows it. A type that keeps a finished sentence (`StepNote`,
`StepWarning`, the labels in `transfer.rs`) gets an enum in its place when its
area moves. What a module calls a change in the undo history works the same way:
`undo_history_name` makes the words from the change each time they show, and no
file or message holds them. "Undo" with such a name after it becomes one text with
the name as its gap. Only English then writes that name small (`lowercase_first`
in `crates/project/src/history.rs`), another language can put it after a colon.

### Why not the runtime library of Fluent

Measured on 2026-12-26 with 10,000 texts in a release build:

| | Fluent's `fluent-bundle` | Functions made at compile time |
|---|---|---|
| Text without a gap | 38 ns, a new `String` | 2 ns, `&'static str` |
| Two gaps and a plural | 632 ns | 96 ns |
| Reading the files at start | 13 ms | none |
| Added to the web build, without the texts | 263 KB | nearly nothing |
| A wrong name or gap | found when it shows | the compiler finds it |

Hundreds of texts in a frame would be fast enough with both. The difference is
the `&'static str` many widgets and tables take today, and the errors. The
functions need `fluent-syntax` (Apache-2.0 or MIT, both on the list in
`deny.toml`) while compiling and nothing in the app. A file format of our own
would need its own reader, its own rules and an export for translators, and
gains nothing over this.

Code uses a small part of Fluent: texts, gaps, choices by a count (a number, or
`zero`, `one`, `two`, `few`, `many`, `other`), texts that name another text, and
attributes. Anything else (functions such as `DATETIME`, terms) is an error of
the compiler until somebody needs it.

## 3. The language in use

- One language counts for the whole app: `texts::language()` and
  `texts::set_language()`. The page is drawn anew after a change, no restart is
  needed. A notice that already shows keeps its words until it goes.
- A web worker speaks English, since it shows nothing. An area whose worker still
  makes finished sentences changes that first (section 2).
- With the first real language the box App settings gets the choice, and without
  one the app follows the language of the system or the browser. Until then the
  app is English. A language is a folder in `texts/` and a `texts::Language` with
  its code and its plural rule.

### A translation that is not finished

Translators send files that are half done, and those never stop the build. A
text shows in English when its translation is missing, has a gap the English one
lacks, chooses a form by a gap that is no number, or is no Fluent. A file may be
missing as a whole. One without words for a finger shows those for a mouse. This
lists it all, also a gap left out and a text English no longer has:

```bash
cargo nextest run -p texts --test notes translations --no-capture
```

## 4. Tests

| Check | Where |
|---|---|
| Names, gaps, syntax of the English files | the compiler |
| No new text in code | `crates/texts/tests/literals.rs` |
| Every text has a note, explains each gap and is used | `crates/texts/tests/notes.rs` |
| Words for a finger beside a text that says click | `crates/texts/tests/notes.rs` |
| Word order, other plural rules, falling back to English | `crates/texts/tests/languages.rs`, with the made up language in `tests/sample` |
| Each flaw a file can have | `crates/text-catalog/tests/flaws.rs` |
| The running app in the test language | `crates/cadara/tests/test_language.rs` |

- The check for texts in code reads every string in `crates/*/src` that looks
  like words. It skips logs, `expect`, `panic!`, code of the debug driver and
  strings in the marker `texts::untranslated("...")`. A single small word passes,
  since names for code look the same.
- `texts/not-moved.txt` lists the files whose texts are not moved yet. A file in
  it without any text left, or that is gone, fails the test, so the list only
  gets shorter.
- The test language is made from English: longer by about 40 percent, with
  accents, between ‹ and ›. A text without its › is cut off, and a text
  without accents is not in the catalog. Each build with the debug driver holds
  it and no other. `msg language:test` turns it on, no control does.

## 5. What stays as it is

- Names a project saves, such as "Extrude 1", "Sketch 2" or "Untitled 1". They
  are data and stay as they were written. The app writes the same English ones in
  every language, so a project does not depend on the language of who made it
  (section 6).
- The saved format, the messages between devices of a session and what the kernel
  gets. None of them holds a text of the catalog. A peer says why it refuses with
  a code ("older"), and the app that shows it finds the words.
- Units and the signs of numbers, file formats and their names, names of threads,
  materials in files and fonts, "Hinagata" itself.
- Logs, `expect` and `panic!` messages, and the lines of the debug driver.

## 6. Open question for the owner

Which language do the names have that the app gives to new steps, sketches, parts
and documents? Today they are English in every language, so a German user sees
"Extrude 1" in the Design tree while the tool has a German name. The other way is
the language in use when the step is made, as other CAD programs do. Nothing
saved before would change with that, but two people in one project could then
write names in two languages. The format allows both, and a later switch as well.
