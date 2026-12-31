//! The commands on the sheets of a Drawing.
use super::{
    common::{self, Fixture},
    json,
    smuggle::{Extra, Named},
    Bench, Change, DataId, Project, ProjectView, Uuid, Value,
};
use assembly_module::{assembly::AssemblyTransaction, AssemblyModule};
use desktop_mcp::policy::drawing_edit::{base_view_id, Edit};
use drawing_module::{
    Cut, DimensionChange, DimensionText, Drawing, DrawingModule, DrawingTransaction as Tx, Finite,
    GivenTolerance, LengthUnit, Note, NoteChange, Paper, PartsTable, PartsTableChange,
    ProjectionAngle, Quantity, Scale, Sheet, SheetChange, Shows, TitleField, Tolerance, ViewChange,
};

const EXPLODED: Uuid = Uuid::from_u128(30);

pub const SMUGGLED: &[&str] = &[
    "a write to another document",
    "a write to no document",
    "a transaction of another module",
    "a repeated create",
    "a repeated edit",
    "a new sheet",
    "a deleted sheet",
    "a renamed sheet",
    "another sheet scale",
    "another title",
    "another new view",
    "another deleted view",
    "another hidden view",
    "another shown model",
    "another exploded view",
    "another moved view",
    "another new note",
    "another deleted note",
    "another written note",
    "another moved note",
    "another new parts list",
    "another deleted parts list",
    "another moved parts list",
    "another parts list with a new number",
    "the other numbers of a view",
    "another moved number",
    "another new dimension",
    "another deleted dimension",
    "another precision",
    "another tolerance",
    "another own text",
    "another left out part",
    "other center lines",
    "another section moved",
    "another section turned",
    "another part of a section whole",
    "another moved sheet",
    "another projection",
    "another unit",
    // What the command says itself.
    "another ID",
    "another sheet",
    "another text",
    "another name",
    "another place in the order",
    "another part left out",
    "the opposite of a part",
    "a text in place of the number",
    "another fit",
    "a tolerance nobody asked for",
    "a tolerance of something else",
    "a new dimension with another tolerance",
    "a new dimension with another text",
    "the opposite exploded view",
    "another line of a cut",
    "the other way of a cut",
    "another part whole",
    "the opposite of a whole part",
    "a new section along another line",
    "a new section turned around",
    "a new section with another part whole",
    "a new section of another view",
    "a new section with another letter",
    "a new parts list of another view",
    "a new parts list with other numbers on its view",
    "a new parts list with a moved number",
    "the opposite numbers of a view",
    "another number of a parts list",
    "a number not put where it was asked",
];

/// A line of a section no command asks for.
fn other_line() -> [[Finite; 2]; 2] {
    let ten = Finite::try_from(10.0).unwrap();
    [[Finite::ZERO; 2], [ten; 2]]
}

fn drawing(view: &ProjectView, data: DataId) -> &Drawing {
    view.open_data_by_id::<DrawingModule>(data)
        .unwrap()
        .persistent
}

#[allow(clippy::too_many_lines, reason = "one line per kind of write")]
pub fn extras(view: &ProjectView, data: DataId, edit: &Edit, named: &Named) -> Vec<Extra> {
    let drawing = drawing(view, data);
    let new = Uuid::new_v4();
    let at = [Finite::ZERO; 2];
    let sheet = Sheet::new("Smuggled", Paper::A4, Scale::new(1, 1).unwrap());
    let mut extras = vec![("a new sheet", Tx::AddSheet(sheet))];
    if !matches!(edit, Edit::SetSheet { .. }) {
        extras.extend([
            ("another projection", Tx::SetAngle(ProjectionAngle::Third)),
            ("another unit", Tx::SetLength(LengthUnit::Inches)),
        ]);
    }
    for sheet in drawing.sheets() {
        let id = sheet.id;
        extras.extend([
            ("a deleted sheet", Tx::RemoveSheet(id)),
            (
                "a renamed sheet",
                Tx::EditSheet {
                    id,
                    change: SheetChange::Rename("Smuggled".into()),
                },
            ),
        ]);
    }
    for sheet in drawing.sheets().iter().filter(|s| named.none_of(s.id)) {
        let id = sheet.id;
        let own = |change| Tx::EditSheet { id, change };
        extras.extend([
            ("another moved sheet", Tx::MoveSheet { id, before: None }),
            (
                "another sheet scale",
                own(SheetChange::SetScale(sheet.scale)),
            ),
            (
                "another title",
                own(SheetChange::SetTitle {
                    field: TitleField::Author,
                    text: "Smuggled".into(),
                }),
            ),
            (
                "another new note",
                Tx::AddNote {
                    sheet: id,
                    note: Note {
                        id: new,
                        at,
                        text: "Smuggled".into(),
                    },
                },
            ),
        ]);
        for view in sheet.views() {
            let mut copy = view.clone();
            copy.id = new;
            let own = |change| Tx::EditView {
                id: view.id,
                change,
            };
            extras.extend([
                (
                    "another new view",
                    Tx::AddView {
                        sheet: id,
                        view: copy,
                    },
                ),
                (
                    "another new parts list",
                    Tx::AddPartsTable(Box::new(PartsTable::new(new, view.id))),
                ),
                ("another deleted view", Tx::RemoveView(view.id)),
                ("another hidden view", own(ViewChange::SetHidden(true))),
                ("another shown model", own(ViewChange::SetSource(data))),
                (
                    "another exploded view",
                    own(ViewChange::SetExplosion(Some(EXPLODED))),
                ),
                ("another moved view", own(ViewChange::SetPlace(at))),
                (
                    "another left out part",
                    own(ViewChange::SetPartShown {
                        part: new,
                        shown: false,
                    }),
                ),
                ("other center lines", own(ViewChange::SetAxes(true))),
                (
                    "another section moved",
                    own(ViewChange::SetCutLine(other_line())),
                ),
                ("another section turned", own(ViewChange::SetFlipped(true))),
                (
                    "another part of a section whole",
                    own(ViewChange::SetPartWhole {
                        part: new,
                        whole: true,
                    }),
                ),
            ]);
        }
        for list in sheet.parts_tables() {
            let own = |change| Tx::EditPartsTable {
                id: list.id,
                change,
            };
            let mut given = list.numbers.clone();
            for given in &mut given {
                given.number += 7;
                given.part.overrides.clear();
                given.part.source = data;
            }
            extras.extend([
                ("another deleted parts list", Tx::RemovePartsTable(list.id)),
                (
                    "another moved parts list",
                    own(PartsTableChange::SetPlace(Some(at))),
                ),
                (
                    "another parts list with a new number",
                    own(PartsTableChange::GiveNumbers(given)),
                ),
                (
                    "the other numbers of a view",
                    own(PartsTableChange::SetBalloons(!list.balloons)),
                ),
                (
                    "another moved number",
                    own(PartsTableChange::PlaceBalloon {
                        number: 1,
                        at: Some(at),
                    }),
                ),
            ]);
        }
        for note in sheet.notes() {
            let own = |change| Tx::EditNote {
                id: note.id,
                change,
            };
            extras.extend([
                ("another deleted note", Tx::RemoveNote(note.id)),
                (
                    "another written note",
                    own(NoteChange::SetText("Smuggled".into())),
                ),
                ("another moved note", own(NoteChange::SetPlace(at))),
            ]);
        }
        for dimension in sheet.dimensions() {
            let mut copy = dimension.clone();
            copy.id = new;
            let own = |change| Tx::EditDimension {
                id: dimension.id,
                change,
            };
            extras.extend([
                ("another new dimension", Tx::AddDimension(Box::new(copy))),
                (
                    "another deleted dimension",
                    Tx::RemoveDimension(dimension.id),
                ),
                (
                    "another precision",
                    own(DimensionChange::SetDecimals(Some(1))),
                ),
                (
                    "another tolerance",
                    own(DimensionChange::SetTolerance(Some(GivenTolerance {
                        on: Quantity::Size,
                        off: Tolerance::Fit("H7".into()),
                    }))),
                ),
                ("another own text", own(DimensionChange::SetText(None))),
            ]);
        }
    }
    let extras = extras.into_iter();
    extras
        .map(|(what, tx)| (what, Change::new_transaction::<DrawingModule>(data, tx)))
        .collect()
}

pub fn tampered(edit: &Edit, group: &[Change]) -> Vec<(&'static str, usize, Change)> {
    let mut tampered = Vec::new();
    for (index, change) in group.iter().enumerate() {
        let (data, tx) = change.transaction::<DrawingModule>().unwrap();
        let mut add = |what, tx| {
            let change = Change::new_transaction::<DrawingModule>(data, tx);
            tampered.push((what, index, change));
        };
        let new = Uuid::new_v4();
        match tx.clone() {
            Tx::AddSheet(mut sheet) => {
                sheet.id = new;
                add("another ID", Tx::AddSheet(sheet));
            }
            Tx::AddView { sheet, view } => {
                let mut other = view.clone();
                other.id = new;
                add("another ID", Tx::AddView { sheet, view: other });
                if let Shows::Section { of, cut, .. } = &view.shows {
                    let mut lettered = view.clone();
                    if let Shows::Section { letter, .. } = &mut lettered.shows {
                        letter.push('Z');
                    }
                    let what = "a new section with another letter";
                    add(
                        what,
                        Tx::AddView {
                            sheet,
                            view: lettered,
                        },
                    );
                    let mut other = |what, on: Uuid, by: Cut| {
                        let mut view = view.clone();
                        if let Shows::Section { of, cut, .. } = &mut view.shows {
                            (*of, *cut) = (on, by);
                        }
                        add(what, Tx::AddView { sheet, view });
                    };
                    let line = Cut {
                        line: other_line(),
                        ..cut.clone()
                    };
                    let turned = Cut {
                        flipped: !cut.flipped,
                        ..cut.clone()
                    };
                    let mut whole = cut.clone();
                    whole.whole.insert(new);
                    other("a new section along another line", *of, line);
                    other("a new section turned around", *of, turned);
                    other("a new section with another part whole", *of, whole);
                    other("a new section of another view", new, cut.clone());
                }
                add("another sheet", Tx::AddView { sheet: new, view });
            }
            Tx::AddPartsTable(list) => {
                let mut other = |what, change: &dyn Fn(&mut PartsTable)| {
                    let mut list = list.clone();
                    change(&mut list);
                    add(what, Tx::AddPartsTable(list));
                };
                other("another ID", &|list| list.id = new);
                other("a new parts list of another view", &|list| list.view = new);
                other("a new parts list with other numbers on its view", &|list| {
                    list.balloons = !list.balloons;
                });
                other("a new parts list with a moved number", &|list| {
                    list.placed.insert(1, [Finite::ZERO; 2]);
                });
            }
            Tx::EditPartsTable {
                id,
                change: PartsTableChange::SetBalloons(on),
            } => {
                let change = PartsTableChange::SetBalloons(!on);
                add(
                    "the opposite numbers of a view",
                    Tx::EditPartsTable { id, change },
                );
            }
            Tx::EditPartsTable {
                id,
                change: PartsTableChange::PlaceBalloon { number, at },
            } => {
                let number_of = |number, at| Tx::EditPartsTable {
                    id,
                    change: PartsTableChange::PlaceBalloon { number, at },
                };
                add("another number of a parts list", number_of(number + 1, at));
                let other = at.is_none().then_some([Finite::ZERO; 2]);
                add(
                    "a number not put where it was asked",
                    number_of(number, other),
                );
            }
            Tx::AddNote { sheet, mut note } => {
                let mut other = note.clone();
                other.id = new;
                add("another ID", Tx::AddNote { sheet, note: other });
                note.text.push('2');
                add("another text", Tx::AddNote { sheet, note });
            }
            Tx::AddDimension(dimension) => {
                let mut other = dimension.clone();
                other.id = new;
                add("another ID", Tx::AddDimension(other));
                let mut other = dimension.clone();
                other.give(Some(Tolerance::Fit("ZC18".into())));
                let what = "a new dimension with another tolerance";
                add(what, Tx::AddDimension(other));
                let mut other = dimension.clone();
                other.text = Some(DimensionText::Instead("999".into()));
                add("a new dimension with another text", Tx::AddDimension(other));
                if let Some(given) = &dimension.tolerance {
                    let mut other = dimension.clone();
                    other.tolerance = Some(GivenTolerance {
                        on: Quantity::Radius,
                        off: given.off.clone(),
                    });
                    add("a tolerance of something else", Tx::AddDimension(other));
                }
            }
            Tx::EditDimension {
                id,
                change: DimensionChange::SetText(_),
            } => {
                let text = DimensionText::Instead("999".into());
                let change = DimensionChange::SetText(Some(text));
                add(
                    "a text in place of the number",
                    Tx::EditDimension { id, change },
                );
            }
            Tx::EditDimension {
                id,
                change: DimensionChange::SetTolerance(given),
            } => {
                let on = given.as_ref().map_or(Quantity::Size, |given| given.on);
                let off = Tolerance::Fit("ZC18".into());
                let change = DimensionChange::SetTolerance(Some(GivenTolerance { on, off }));
                let what = match &given {
                    Some(_) => "another fit",
                    None => "a tolerance nobody asked for",
                };
                add(what, Tx::EditDimension { id, change });
                if let Some(GivenTolerance { off, .. }) = given {
                    let on = Quantity::Radius;
                    let change = DimensionChange::SetTolerance(Some(GivenTolerance { on, off }));
                    add(
                        "a tolerance of something else",
                        Tx::EditDimension { id, change },
                    );
                }
            }
            Tx::EditSheet {
                id,
                change: SheetChange::SetTitle { field, text },
            } => {
                let text = text + "2";
                let change = SheetChange::SetTitle { field, text };
                add("another text", Tx::EditSheet { id, change });
            }
            Tx::EditSheet {
                id,
                change: SheetChange::Rename(name),
            } => {
                let change = SheetChange::Rename(name + "2");
                add("another name", Tx::EditSheet { id, change });
            }
            Tx::MoveSheet { id, before } => {
                let before = before.is_none().then_some(id);
                add("another place in the order", Tx::MoveSheet { id, before });
            }
            Tx::EditView {
                id,
                change: ViewChange::SetPartShown { part, shown },
            } => {
                let change = ViewChange::SetPartShown { part: new, shown };
                add("another part left out", Tx::EditView { id, change });
                let shown = !shown;
                let change = ViewChange::SetPartShown { part, shown };
                add("the opposite of a part", Tx::EditView { id, change });
            }
            Tx::EditView {
                id,
                change: ViewChange::SetCutLine(_),
            } => {
                let change = ViewChange::SetCutLine(other_line());
                add("another line of a cut", Tx::EditView { id, change });
            }
            Tx::EditView {
                id,
                change: ViewChange::SetFlipped(flipped),
            } => {
                let change = ViewChange::SetFlipped(!flipped);
                add("the other way of a cut", Tx::EditView { id, change });
            }
            Tx::EditView {
                id,
                change: ViewChange::SetPartWhole { part, whole },
            } => {
                let change = ViewChange::SetPartWhole { part: new, whole };
                add("another part whole", Tx::EditView { id, change });
                let whole = !whole;
                let change = ViewChange::SetPartWhole { part, whole };
                add("the opposite of a whole part", Tx::EditView { id, change });
            }
            Tx::EditNote {
                id,
                change: NoteChange::SetText(text),
            } => {
                let change = NoteChange::SetText(text + "2");
                add("another text", Tx::EditNote { id, change });
            }
            // An edited view takes its exploded view from a model of its
            // own, which the host plans again.
            Tx::EditView {
                id,
                change: ViewChange::SetExplosion(shown),
            } if matches!(edit, Edit::SetExplosion { .. }) => {
                let change = ViewChange::SetExplosion(shown.is_none().then_some(EXPLODED));
                add("the opposite exploded view", Tx::EditView { id, change });
            }
            _ => {}
        }
    }
    tampered
}

pub fn run() -> Bench {
    let mut f = Fixture::new();
    let (part, solid) = f.part(0.);
    let (placed, assembly) = f.document::<AssemblyModule>();
    for (id, x) in [(10, 0.), (11, 5.)] {
        let instance = common::instance(id, solid, x);
        f.change(assembly, AssemblyTransaction::AddInstance(instance));
    }
    f.change(assembly, common::pulled_apart(EXPLODED, 11, [0., 0., 9.]));
    f.document::<DrawingModule>();
    let (doc, _) = f.document::<DrawingModule>();
    let mut bench = Bench::new(f.project());
    let b = &mut bench;
    let mut run = |edit: Value| b.run("drawing_edit", doc, edit);

    let sheet = run(json!({"action":"start_sheet","source_document":part,"direction":"front"}));
    let front = base_view_id(sheet);
    // Everything on this sheet stands guard for the other one.
    let guard = run(json!({"action":"add_sheet","source_document":part,"direction":"top"}));
    run(json!({"action":"add_note","sheet":guard,"text":"Guard"}));
    let held = run(
        json!({"action":"add_base","sheet":guard,"source_document":placed,"direction":"front","at_mm":"auto"}),
    );
    run(json!({"action":"add_parts_list","sheet":guard,"view":held}));
    run(
        json!({"action":"add_dimension","sheet":guard,"view":base_view_id(guard),"picks":{"overall":"width"}}),
    );

    run(
        json!({"action":"set_sheet","sheet":sheet,"paper":"a3","landscape":true,"scale":[2,1],
        "projection_angle":"third","length_unit":"inch"}),
    );
    run(json!({"action":"set_title","sheet":sheet,"field":"title","text":"Cube"}));
    let note = run(json!({"action":"add_note","sheet":sheet,"text":"Break edges","at_mm":[40,40]}));
    run(json!({"action":"edit_note","sheet":sheet,"note":note,"text":"Deburr","at_mm":[45,45]}));
    // The note and the views move along with the paper.
    run(json!({"action":"set_sheet","sheet":sheet,"paper":"a4"}));
    run(json!({"action":"delete_note","sheet":sheet,"note":note}));
    let side = run(json!({"action":"add_side","sheet":sheet,"parent":front,"side":"right"}));
    let width = run(
        json!({"action":"add_dimension","sheet":sheet,"view":front,"picks":{"overall":"width"}}),
    );
    run(
        json!({"action":"add_dimension","sheet":sheet,"view":front,"picks":{"overall":"height"},
        "tolerance":{"upper_mm":0.2,"lower_mm":-0.1},"text":{"before":" 2x ","after":""}}),
    );
    for edit in [
        json!({"action":"repick_dimension","sheet":sheet,"dimension":width,"picks":{"overall":"height"}}),
        json!({"action":"edit_dimension","sheet":sheet,"dimension":width,"decimals":2,"at_mm":[60,60]}),
        json!({"action":"edit_dimension","sheet":sheet,"dimension":width,"tolerance":{"symmetric_mm":0.1},"text":{"before":"2x "}}),
        // Text in place of the number takes the tolerance along.
        json!({"action":"edit_dimension","sheet":sheet,"dimension":width,"text":{"instead":"see note"}}),
        json!({"action":"edit_dimension","sheet":sheet,"dimension":width,"tolerance":{"fit":"H7 / g6"},"text":"measured"}),
        // The tolerance stays with a text around the number.
        json!({"action":"edit_dimension","sheet":sheet,"dimension":width,"text":{"after":" typ. "}}),
        json!({"action":"delete_dimension","sheet":sheet,"dimension":width}),
        json!({"action":"edit_view","sheet":sheet,"view":side,"hidden":true,"gap_mm":12,"center_lines":true}),
        json!({"action":"delete_view","sheet":sheet,"view":side}),
    ] {
        run(edit);
    }
    let whole = run(
        json!({"action":"add_base","sheet":sheet,"source_document":placed,"direction":"front","at_mm":"auto"}),
    );
    let shown = |explosion: Value| json!({"action":"set_explosion","sheet":sheet,"view":whole,"source_document":placed,"explosion":explosion});
    run(shown(json!(EXPLODED)));
    run(shown(json!("assembled")));
    let [one, two] = [10, 11].map(Uuid::from_u128);
    for left_out in [json!([two]), json!([one]), json!([])] {
        run(json!({"action":"edit_view","sheet":sheet,"view":whole,"left_out":left_out}));
    }
    let list = run(json!({"action":"add_parts_list","sheet":sheet,"view":whole,"balloons":false}));
    for edit in [
        json!({"balloons":true,"at_mm":[200,100]}),
        json!({"balloon":{"number":1,"at_mm":[60,150]}}),
        json!({"at_mm":"auto","balloon":{"number":1,"at_mm":"auto"}}),
        json!({"at_mm":[200,100]}),
    ] {
        let mut whole_edit = json!({"action":"edit_parts_list","sheet":sheet,"parts_list":list});
        let fields = whole_edit.as_object_mut().unwrap();
        fields.extend(edit.as_object().unwrap().clone());
        run(whole_edit);
    }
    // The list moves along with the paper.
    run(json!({"action":"set_sheet","sheet":sheet,"paper":"a3"}));
    run(json!({"action":"set_sheet","sheet":sheet,"paper":"a4"}));
    run(json!({"action":"delete_parts_list","sheet":sheet,"parts_list":list}));
    let cut = run(
        json!({"action":"add_section","sheet":sheet,"parent":whole,"line_mm":[[-1.0,0.25],[7.0,0.25]],
        "flip":true,"whole":[one]}),
    );
    run(json!({"action":"edit_view","sheet":sheet,"view":cut,"line_mm":[[5.25,-1.0],[5.25,2.0]]}));
    run(json!({"action":"edit_view","sheet":sheet,"view":cut,"flip":false}));
    run(
        json!({"action":"edit_view","sheet":sheet,"view":cut,"line_mm":[[-1.0,0.3],[7.0,0.3]],"whole":[two]}),
    );
    run(json!({"action":"delete_view","sheet":sheet,"view":cut}));
    run(json!({"action":"rename_sheet","sheet":sheet,"name":" Housing "}));
    run(json!({"action":"move_sheet","sheet":sheet,"position":2}));
    run(json!({"action":"move_sheet","sheet":sheet,"position":1}));
    run(json!({"action":"edit_view","sheet":sheet,"view":whole,"source_document":part}));
    confirm(b);
    bench
}

/// Only a replaced face leaves a dimension to confirm. The saved plate has one
/// at this point of its history.
fn confirm(b: &mut Bench) {
    let registry = modules::registry();
    let plate =
        Project::from_bytes(include_bytes!("../data/assistant-drawing/plate"), &registry).unwrap();
    let key = plate.history(&registry).unwrap().entry(13).unwrap().key;
    b.project = plate
        .read_only_at(&registry, Some(key), project::UserStateAt::Present)
        .unwrap();
    let view = b.view();
    let doc = view
        .documents()
        .find(|d| (view.open_data_by_id::<DrawingModule>(d.primary())).is_some())
        .unwrap();
    let sheet = &drawing(&view, doc.primary()).sheets()[0];
    let edit =
        json!({"action":"confirm_dimension","sheet":sheet.id,"dimension":sheet.dimensions()[0].id});
    let (_, _, plan) = b.check("drawing_edit", doc.id, &edit);
    assert_eq!(plan.len(), 1);
}
