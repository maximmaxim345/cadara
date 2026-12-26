//! Folders of the Design tree: what each change does to them, also written apart by two people
//! and replayed in both key orders (`docs/specs/saved-format.md` section 18).

use modeling_module::operation::{hole::Hole, ModelingOperation};
use modeling_module::persistent_data::{
    Create, Delete, ModelingTransaction as T, PersistentData, Reorder,
};
use modeling_module::persistent_user_data::{PersistentUserData, UserChange};
use modeling_module::session_data::SessionData;
use modeling_module::tool::StepTool;
use module::tool::Write;
use module::DataSection;
use uuid::Uuid;

/// The id of the step or folder written as `name`.
fn id(name: char) -> Uuid {
    Uuid::from_u128(name as u128)
}

fn ids(names: &str) -> Vec<Uuid> {
    names.chars().map(id).collect()
}

fn create(name: char, before: Option<char>, folder: Option<char>) -> T {
    T::Create(Create {
        id: id(name),
        before: before.map(id),
        name: name.to_string(),
        operation: ModelingOperation::Hole(Hole::default()),
        part_number: None,
        folder: folder.map(id),
        joins_touching: true,
    })
}

fn step_to(name: char, before: Option<char>, folder: Option<char>) -> T {
    T::Reorder(Reorder {
        id: id(name),
        before: before.map(id),
        folder: folder.map(id),
    })
}

fn delete(name: char) -> T {
    T::Delete(Delete {
        id: id(name),
        name: name.to_string(),
    })
}

fn group(folder: char, steps: &str) -> T {
    T::Group {
        id: id(folder),
        name: folder.to_string(),
        steps: ids(steps),
    }
}

fn ungroup(folder: char) -> T {
    T::Ungroup {
        id: id(folder),
        name: folder.to_string(),
    }
}

fn rename(folder: char, new_name: &str) -> T {
    T::RenameFolder {
        id: id(folder),
        new_name: new_name.into(),
    }
}

/// The folder F of `c d e` moved before `before`.
fn move_folder(before: Option<char>) -> T {
    T::MoveFolder {
        id: id('F'),
        before: before.map(id),
        steps: ids("cde"),
    }
}

/// The steps `a` to `h`, each folder as its name and its steps.
fn part(folders: &[(char, &str)]) -> PersistentData {
    let mut data = PersistentData::default();
    for name in 'a'..='h' {
        data.apply(create(name, None, None));
    }
    for (folder, steps) in folders {
        data.apply(group(*folder, steps));
    }
    data
}

/// The timeline with each folder as `F(c d e)`, checked to hold steps beside each other.
fn shown(data: &PersistentData) -> String {
    let mut text = String::new();
    let mut open: Option<Uuid> = None;
    let mut closed: Vec<Uuid> = Vec::new();
    for step in data.steps() {
        let holding: Vec<_> = data
            .folders()
            .iter()
            .filter(|f| f.steps.contains(&step.id))
            .collect();
        assert!(holding.len() < 2, "{} is in several folders", step.name);
        let folder = holding.first();
        if folder.map(|f| f.id) != open {
            if let Some(last) = open {
                text.push(')');
                closed.push(last);
            }
            text.push(' ');
            if let Some(folder) = folder {
                assert!(!closed.contains(&folder.id), "{} is parted", folder.name);
                text.push_str(&folder.name);
                text.push('(');
            }
            open = folder.map(|f| f.id);
        } else {
            text.push(' ');
        }
        text.push_str(&step.name);
    }
    if open.is_some() {
        text.push(')');
    }
    let held: usize = data.folders().iter().map(|f| f.steps.len()).sum();
    let found = data
        .steps()
        .iter()
        .filter(|s| data.folder_of(s.id).is_some());
    assert_eq!(held, found.count(), "a folder holds only steps there are");
    text.trim().to_string()
}

fn after(base: &PersistentData, changes: &[&[T]]) -> String {
    let mut data = base.clone();
    for change in changes.iter().flat_map(|c| c.iter()) {
        data.apply(change.clone());
        shown(&data);
    }
    shown(&data)
}

/// Both key orders of two changes written apart: `one` first, then `other` first.
fn apart(base: &PersistentData, one: &[T], other: &[T], expected: [&str; 2]) {
    assert_eq!(after(base, &[one, other]), expected[0], "{one:?} first");
    assert_eq!(after(base, &[other, one]), expected[1], "{other:?} first");
}

fn both(result: &str) -> [&str; 2] {
    [result, result]
}

#[test]
fn a_group_apart_from_a_change_of_its_steps() {
    let part = part(&[]);
    let cde = [group('F', "cde")];
    apart(
        &part,
        &cde,
        &[step_to('d', None, None)],
        both("a b F(c e) f g h d"),
    );
    apart(
        &part,
        &cde,
        &[step_to('h', Some('d'), None)],
        both("a b F(c h d e) f g"),
    );
    apart(
        &part,
        &cde,
        &[create('x', Some('d'), None)],
        both("a b F(c x d e) f g h"),
    );
    apart(&part, &cde, &[delete('d')], both("a b F(c e) f g h"));
    apart(
        &part,
        &cde,
        &[step_to('d', Some('g'), None)],
        ["a b F(c e) f d g h", "a b F(c e f d) g h"],
    );
}

#[test]
fn two_groups_apart() {
    let part = part(&[]);
    let cde = [group('F', "cde")];
    let named = |name| [group(name, "cde")];
    apart(
        &part,
        &cde,
        &named('G'),
        ["a b G(c d e) f g h", "a b F(c d e) f g h"],
    );
    apart(
        &part,
        &cde,
        &[group('G', "efg")],
        ["a b F(c d) G(e f g) h", "a b F(c d e) G(f g) h"],
    );
    apart(
        &part,
        &cde,
        &[group('G', "bcdef")],
        ["a G(b c d e f) g h", "a G(b c d e f) g h"],
    );
    apart(&part, &cde, &[group('G', "d")], both("a b F(c d e) f g h"));
}

#[test]
fn a_folder_moved_apart_from_other_changes() {
    let part = part(&[('F', "cde")]);
    let moved = [move_folder(Some('h'))];
    apart(
        &part,
        &moved,
        &[create('x', Some('d'), Some('F'))],
        both("a b f g F(c x d e) h"),
    );
    apart(
        &part,
        &moved,
        &[step_to('a', Some('f'), Some('F'))],
        both("b f g F(c d e a) h"),
    );
    apart(
        &part,
        &moved,
        &[step_to('a', Some('c'), Some('F'))],
        both("b f g F(a c d e) h"),
    );
    apart(
        &part,
        &moved,
        &[step_to('d', Some('a'), None)],
        both("d a b f g F(c e) h"),
    );
    apart(
        &part,
        &moved,
        &[move_folder(Some('a'))],
        ["F(c d e) a b f g h", "a b f g F(c d e) h"],
    );
}

#[test]
fn a_folder_moved_to_where_others_changed_the_steps() {
    let part = part(&[('F', "cde")]);
    let moved = [move_folder(Some('h'))];
    apart(
        &part,
        &moved,
        &[group('G', "gh")],
        ["a b f G(g) F(c d e) h", "a b f G(g c d e h)"],
    );
    apart(
        &part,
        &moved,
        &[step_to('h', Some('d'), Some('F'))],
        ["a b f g F(c h d e)", "a b F(c h d e) f g"],
    );
}

#[test]
fn a_moved_folder_takes_back_steps_grouped_elsewhere_apart() {
    let folded = part(&[('F', "cde")]);
    apart(
        &folded,
        &[move_folder(Some('h'))],
        &[group('G', "efg")],
        both("a b G(f g) F(c d e) h"),
    );
    let loose = part(&[]);
    let made = [group('F', "cde"), move_folder(Some('a'))];
    let same = [group('G', "cde")];
    apart(
        &loose,
        &made,
        &same,
        ["G(c d e) a b f g h", "F(c d e) a b f g h"],
    );
    assert_eq!(
        after(&loose, &[&made[..1], &same, &made[1..]]),
        "F(c d e) a b f g h",
        "the other group lies between the two entries"
    );
}

#[test]
fn a_move_of_an_ungrouped_folder_takes_its_steps_along() {
    let part = part(&[('F', "cde")]);
    apart(
        &part,
        &[ungroup('F'), group('G', "cde")],
        &[move_folder(Some('a'))],
        both("G(c d e) a b f g h"),
    );
    apart(
        &part,
        &[ungroup('F'), group('G', "efg")],
        &[move_folder(Some('h'))],
        both("a b G(f g) c d e h"),
    );
}

#[test]
fn an_ungrouped_folder_apart_from_changes_of_it() {
    let part = part(&[('F', "cde")]);
    let gone = [ungroup('F')];
    apart(
        &part,
        &gone,
        &[step_to('h', Some('d'), Some('F'))],
        both("a b c h d e f g"),
    );
    apart(
        &part,
        &gone,
        &[rename('F', "Base")],
        both("a b c d e f g h"),
    );
    apart(
        &part,
        &gone,
        &[move_folder(Some('a'))],
        both("c d e a b f g h"),
    );
}

#[test]
fn a_folder_whose_steps_went_away_takes_a_step_put_into_it_meanwhile() {
    let full = part(&[('F', "cde")]);
    let deleted = [delete('c'), delete('d'), delete('e')];
    apart(
        &full,
        &deleted,
        &[create('x', Some('d'), Some('F'))],
        ["a b f g h F(x)", "a b F(x) f g h"],
    );
    let one = part(&[('F', "c")]);
    apart(
        &one,
        &[step_to('c', None, None)],
        &[step_to('a', Some('d'), Some('F'))],
        both("b F(a) d e f g h c"),
    );
}

#[test]
fn a_step_added_before_one_that_went_away_ends_in_the_folder() {
    let part = part(&[('F', "cde")]);
    let added = [create('x', Some('d'), Some('F'))];
    apart(
        &part,
        &added,
        &[delete('d')],
        ["a b F(c x e) f g h", "a b F(c e x) f g h"],
    );
    apart(
        &part,
        &added,
        &[step_to('d', None, None)],
        ["a b F(c x e) f g h d", "a b F(c e x) f g h d"],
    );
}

#[test]
fn a_step_moved_by_an_older_change_leaves_its_folder() {
    let part = part(&[('F', "cde")]);
    let run = |change| after(&part, &[&[change]]);
    assert_eq!(run(step_to('c', Some('b'), None)), "a c b F(d e) f g h");
    assert_eq!(run(step_to('e', Some('d'), None)), "a b F(c e d) f g h");
    assert_eq!(
        run(step_to('e', Some('f'), Some('F'))),
        "a b F(c d e) f g h"
    );
    assert_eq!(
        run(step_to('e', Some('f'), None)),
        "a b F(c d) e f g h",
        "naming no folder at the same place takes it out"
    );
}

#[test]
fn a_step_added_to_a_folder_suppressed_apart_is_built() {
    let part = part(&[('F', "cde")]);
    let suppressed = ids("cde").into_iter().map(|step_id| T::Suppress {
        step_id,
        suppressed: true,
    });
    let suppressed: Vec<T> = suppressed.collect();
    let added = [create('x', Some('d'), Some('F'))];
    apart(&part, &suppressed, &added, both("a b F(c x d e) f g h"));
    for order in [[&suppressed[..], &added], [&added, &suppressed]] {
        let mut data = part.clone();
        for change in order.concat() {
            data.apply(change);
        }
        let skipped = data.steps().iter().filter(|s| s.suppressed);
        assert_eq!(skipped.map(|s| s.id).collect::<Vec<_>>(), ids("cde"));
    }
}

#[test]
fn renaming_keeps_the_later_name() {
    let mut data = part(&[('F', "cde")]);
    data.apply(rename('F', "Base"));
    data.apply(rename('G', "Nobody"));
    assert_eq!(data.folder(id('F')).unwrap().name, "Base");
    assert_eq!(data.folders().len(), 1);
}

/// The change accepting a new step with the bar right before `before`.
fn accepted(part: &PersistentData, before: Option<char>) -> T {
    let mut session = SessionData::default();
    let hole = ModelingOperation::Hole(Hole::default());
    let draft = StepTool::new_draft(id('x'), "x".into(), hole, before.map(id), None);
    for write in StepTool::open(draft) {
        if let Write::Session(change) = write {
            session.apply(change);
        }
    }
    StepTool::new(part, &session)
        .accept()
        .into_iter()
        .find_map(|write| match write {
            Write::Persistent(tx) => Some(tx),
            Write::Session(_) => None,
        })
        .expect("accepting writes the step")
}

#[test]
fn a_new_step_names_the_folder_the_bar_stands_inside() {
    let part = part(&[('F', "cde")]);
    assert_eq!(
        accepted(&part, Some('d')),
        create('x', Some('d'), Some('F'))
    );
    assert_eq!(accepted(&part, Some('c')), create('x', Some('c'), None));
    assert_eq!(accepted(&part, Some('f')), create('x', Some('f'), None));
    assert_eq!(accepted(&part, None), create('x', None, None));
}

#[test]
fn a_part_without_folders_saves_as_before() {
    let mut data = part(&[]);
    let saved = serde_json::to_value(&data).unwrap();
    assert!(saved.get("folders").is_none());
    data.apply(group('F', "ab"));
    data.apply(ungroup('F'));
    assert_eq!(serde_json::to_value(&data).unwrap(), saved);
}

#[test]
fn the_folders_a_user_collapsed_are_saved_and_left_out_while_none_is() {
    let mut user = PersistentUserData::default();
    let saved = serde_json::to_value(&user).unwrap();
    assert!(saved.get("collapsed_folders").is_none());
    user.apply(UserChange::SetFolderCollapsed(id('F'), true));
    assert!(user.collapsed_folders.contains(&id('F')));
    let read: PersistentUserData =
        serde_json::from_value(serde_json::to_value(&user).unwrap()).unwrap();
    assert_eq!(read, user);
    user.apply(UserChange::SetFolderCollapsed(id('F'), false));
    assert_eq!(serde_json::to_value(&user).unwrap(), saved);
}

/// A small generator, so a failure names the seed that repeats it.
struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % end as u64).unwrap()
    }

    fn one_of(&mut self, names: &str) -> char {
        names.chars().nth(self.below(names.len())).unwrap()
    }

    fn maybe(&mut self, names: &str) -> Option<char> {
        (self.below(4) > 0).then(|| self.one_of(names))
    }

    fn change(&mut self) -> T {
        const STEPS: &str = "abcdefghxy";
        const FOLDERS: &str = "FGH";
        match self.below(9) {
            0 => create(self.one_of("xy"), self.maybe(STEPS), self.maybe(FOLDERS)),
            1 => delete(self.one_of(STEPS)),
            2 | 3 => step_to(self.one_of(STEPS), self.maybe(STEPS), self.maybe(FOLDERS)),
            4 => ungroup(self.one_of(FOLDERS)),
            5 => T::MoveFolder {
                id: id(self.one_of(FOLDERS)),
                before: self.maybe(STEPS).map(id),
                steps: self.steps(),
            },
            6 => rename(self.one_of(FOLDERS), self.one_of("PQ").to_string().as_str()),
            _ => T::Group {
                id: id(self.one_of(FOLDERS)),
                name: "Folder".into(),
                steps: self.steps(),
            },
        }
    }

    fn steps(&mut self) -> Vec<Uuid> {
        (0..=self.below(5))
            .map(|_| id(self.one_of("abcdefgh")))
            .collect()
    }
}

/// The steps `change` puts elsewhere in `before`: the one it is about, or those a folder takes
/// along.
fn moved_by(change: &T, before: &PersistentData) -> Vec<Uuid> {
    match change {
        T::Create(Create { id, .. })
        | T::Delete(Delete { id, .. })
        | T::Reorder(Reorder { id, .. }) => vec![*id],
        T::MoveFolder { id, steps, .. } => {
            let own = before.folder(*id).map(|f| &f.steps);
            let taken = |step: &Uuid| {
                own.map_or_else(
                    || steps.contains(step),
                    |own| {
                        let grouped = before.folder_of(*step).is_some();
                        own.contains(step) || (steps.contains(step) && grouped)
                    },
                )
            };
            order(before, taken)
        }
        _ => Vec::new(),
    }
}

/// The steps of `data` that `shown` picks, in the order of the timeline.
fn order(data: &PersistentData, shown: impl Fn(&Uuid) -> bool) -> Vec<Uuid> {
    data.steps().iter().map(|s| s.id).filter(shown).collect()
}

/// Checks that `change` left the steps it isn't about in their order, and that a moved folder
/// stands together right before the step it names, or at the end.
fn check_order(change: &T, before: &PersistentData, after: &PersistentData, seed: u64) {
    let moved = moved_by(change, before);
    let others = |data| order(data, |id| !moved.contains(id));
    assert_eq!(
        others(before),
        others(after),
        "seed {seed}: {change:?} moved other steps"
    );
    let T::MoveFolder {
        id: folder,
        before: target,
        ..
    } = change
    else {
        return;
    };
    let found = target.filter(|id| before.steps().iter().any(|s| s.id == *id));
    let mut expected = others(before);
    let at = found.map_or(Some(expected.len()), |id| {
        expected.iter().position(|step| *step == id)
    });
    // A folder dropped before one of its own steps stays.
    match at {
        Some(at) => drop(expected.splice(at..at, moved.iter().copied())),
        None => expected = order(before, |_| true),
    }
    assert_eq!(
        order(after, |_| true),
        expected,
        "seed {seed}: {change:?} put its steps elsewhere"
    );
    let holders = moved.iter().map(|id| after.folder_of(*id).map(|f| f.id));
    let mut holders: Vec<_> = holders.collect();
    holders.dedup();
    assert!(
        before.folder(*folder).is_none() || at.is_none() || holders.len() < 2,
        "seed {seed}: {change:?} parted its steps"
    );
}

#[test]
fn random_logs_keep_folders_whole_and_move_no_other_steps() {
    let part = part(&[]);
    for seed in 1..=20_000_u64 {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let shared: Vec<T> = (0..random.below(5)).map(|_| random.change()).collect();
        let one: Vec<T> = (0..=random.below(3)).map(|_| random.change()).collect();
        let other: Vec<T> = (0..=random.below(3)).map(|_| random.change()).collect();
        for order in [[&one, &other], [&other, &one]] {
            let mut data = part.clone();
            for change in shared.iter().chain(order[0]).chain(order[1]) {
                let before = data.clone();
                data.apply(change.clone());
                shown(&data);
                check_order(change, &before, &data, seed);
            }
        }
    }
}
