# Texts and languages

Scope: where the texts the user sees are written, how code asks for one, how
a translator works on them, and what is never translated.

Status: a draft. The mechanism is chosen, nothing of it is built yet.

## 1. The catalog

- Every text the user sees is in `texts/<language>/<area>.ftl`, for example
  `texts/en/settings.ftl`. An area is a part of the app a reader knows, such as
  a dialog or a panel. English is complete, another language may lag behind.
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

# Sentence in the dialog that asks before a project is deleted, on the desktop.
# $project: the name of the project, for example "Desk lamp".
# $count (number): how many documents are in it, for example 3.
delete-project-to-trash = { $count ->
    [0] Delete the project { $project }? It moves to the Trash.
    [one] Delete the project { $project } and the document inside it? It moves to the Trash.
   *[other] Delete the project { $project } and the { $count } documents inside it? It moves to the Trash.
}
```

### The note above a text

The `#` lines directly above a text are for the translator. They are all
somebody has who never saw the code, so they say:

- What the text is, as the first word: Button, Label, Heading, Tip, Hint,
  Sentence, Question, Error, Notice, Name, Menu entry, Placeholder or Search
  words.
- Where it shows and when, and how much room there is where that is little.
- What the word means in CAD where it has more meanings, such as Flip, Draft,
  Blind or Shell.
- Each gap on a line of its own, `$name:` with what stands in it and an
  example. `(number)` after the name marks a count, which can choose a form.

### Texts that name a control

A sentence that names a button takes the button's own text:
`Click [{ part-tool-rect }] in the toolbar.` So both always say the same, in
every language. `[...]` stays the mark that draws a small button in lessons and
goals. The named text is in the same area or in `common`.

### Click and tap

English texts say click, and `icara::pointer::tap_word` turns that into tap for
a finger. That only works in English. A text that says click has the attribute
`.touch` with the words for a finger in every other language, and in English
where the swap of the word is not enough. A test names the texts that lack it.

## 2. How code asks for a text

Two crates: `texts` holds the language in use, the plural rules and the marker
of section 5. `texts_macros` turns the files of an area into Rust functions
while the app compiles. Neither knows a UI, so module crates use them too.

```rust
texts::area!(words, "settings");

icara::pill_button(words::settings_close(), Some(close));
words::delete_project_to_trash(&name, count);
```

- A text without gaps is a function that returns `&'static str`. One with gaps
  takes them in the order of their lines in the note and returns a `String`.
- A wrong name, a missing or extra gap and a broken file are errors of the
  compiler that name the file and the line.
- The doc comment of the function is the English text and its note, so an editor
  shows them where the function is used.
- A table in code holds the function (`fn() -> &'static str`), never its result,
  since the language can change.
- A change to an area only rebuilds the crates that use the area.

### Errors and names from module crates

An error stays a value of an enum with its numbers and names in it. Its words
are made when it is shown:

```rust
#[error("{}", words::fillet_missing_edges())]
MissingTarget,
```

So an error a web worker or a build thread found speaks the language of the
page that shows it. A type that keeps a finished sentence (`StepNote`,
`StepWarning`, the labels in `transfer.rs`) gets an enum in its place when its
area moves. What a module calls a change in the undo history works the same way:
`undo_history_name` makes the words from the change each time they show.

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

Code uses a small part of Fluent: texts, gaps, choices by a count, texts that
name another text, and attributes for the variants of one step of a lesson.
Anything else (functions such as `DATETIME`, terms with parameters) is an error
of the compiler until somebody needs it.

## 3. The language in use

- One language counts for the whole app: `texts::language()` and
  `texts::set_language()`. The page is drawn anew after a change, no restart is
  needed. A notice that already shows keeps its words until it goes.
- A web worker gets the language with its work, for the few texts it still
  makes itself.
- With the first real language the box App settings gets the choice, and without
  one the app follows the language of the system or the browser. Until then the
  app is English.
- A text a language lacks shows in English. A test lists how many each lacks.

## 4. Tests

| Check | Where |
|---|---|
| Names, gaps, syntax | the compiler, for every language |
| No new text in code | `crates/texts/tests/literals.rs` |
| Every text has a note that starts with its kind and explains each gap | `crates/texts/tests/notes.rs` |
| Every text of the catalog is used | `crates/texts/tests/notes.rs` |
| The test language | `crates/texts/tests/test_language.rs`, and per area in `crates/cadara/tests/` |

- The check for texts in code reads every string in `crates/*/src` that looks
  like words. It skips logs, `expect`, `panic!`, code of the debug driver and
  strings in the marker `texts::untranslated("...")`.
- `texts/not-moved.txt` lists the files whose texts are not moved yet. A file in
  it without any text left, or that is gone, fails the test, so the list only
  gets shorter.
- The test language is made from English: longer by about 40 percent, with
  accents, between two marks. A text without its end mark is cut off, and a text
  without accents is not in the catalog. Builds with debug assertions hold it.
  `msg language:test` of the debug driver turns it on, no control does.

## 5. What stays as it is

- Names a project saves, such as "Extrude 1", "Sketch 2" or "Untitled 1". They
  are data, and the app writes the same English ones in every language, so a
  project does not depend on the language of who made it.
- The saved format, the messages between devices of a session and what the kernel
  gets. None of them holds a text of the catalog. A peer says why it refuses with
  a code ("older"), and the app that shows it finds the words.
- Units and the signs of numbers, file formats and their names, names of threads,
  materials in files and fonts, "CADara" itself.
- Logs, `expect` and `panic!` messages, and the lines of the debug driver.
