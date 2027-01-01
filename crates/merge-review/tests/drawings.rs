//! What the review of a merge lists of drawings (`docs/specs/branches.md` section 6).

#[path = "../../modules/tests/common/assemblies.rs"]
mod assemblies;
#[path = "../../modules/tests/common/peers.rs"]
mod peers;
#[path = "common/workshop.rs"]
mod workshop;

use assembly_module::assembly::AssemblyTransaction;
use assembly_module::explosion::Explosion;
use drawing_module::{
    Along, Cut, Dimension, DimensionChange, DimensionText, Direction, Drawing, DrawingModule,
    DrawingTransaction, Finite, GivenTolerance, ItemRef, LengthUnit, Measures, Note, NoteChange,
    Paper, Part, PartNumber, PartsTable, PartsTableChange, ProjectionAngle, Quantity, Scale, Sheet,
    SheetChange, Shows, Side, TitleField, Tolerance, View, ViewChange,
};
use merge_review::{About, Item, Session};
use modeling_module::expression::ParameterOverrides;
use modeling_module::topo::name::{
    Fingerprint, GeometryKey, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use project::{ChangeBuilder, ChooseError, DataId};
use serde_json::json;
use uuid::Uuid;
use workshop::{built, delete_source, field, only, placing, Placed, Workshop};

const SHEET: Uuid = Uuid::from_u128(0x701);

fn sheet(id: Uuid, name: &str) -> DrawingTransaction {
    let mut sheet = Sheet::new(name, Paper::A4, Scale::FULL);
    sheet.id = id;
    DrawingTransaction::AddSheet(sheet)
}

fn view(id: u128, shows: Shows) -> View {
    let mut view = View::new(shows);
    view.id = Uuid::from_u128(id);
    view
}

fn base(id: u128, source: DataId, direction: Direction) -> View {
    let shows = Shows::Model {
        source,
        direction,
        at: [Finite::ZERO; 2],
        explosion: None,
        left_out: Default::default(),
    };
    view(id, shows)
}

fn section(id: u128, of: u128) -> View {
    let end = |x: f64| [Finite::try_from(x).unwrap(), Finite::ZERO];
    let shows = Shows::Section {
        of: Uuid::from_u128(of),
        letter: "A".into(),
        cut: Cut::along([end(-10.0), end(10.0)]),
        at: [Finite::ZERO; 2],
    };
    view(id, shows)
}

fn side(id: u128, of: u128) -> View {
    let shows = Shows::Side {
        of: Uuid::from_u128(of),
        side: Side::Right,
        gap: Finite::ZERO,
    };
    view(id, shows)
}

/// A drawing `/Plan` with one sheet.
fn new_drawing(shop: &mut Workshop) -> DataId {
    let project = shop.view();
    let mut cb = ChangeBuilder::from(&*project);
    let path = "/Plan".try_into().unwrap();
    let drawing = project
        .create_document::<DrawingModule>(&mut cb, path)
        .primary;
    shop.peer.project.apply_changes(cb, &shop.reg).unwrap();
    draw(shop, drawing, [sheet(SHEET, "Sheet 1")]);
    drawing
}

fn draw(shop: &mut Workshop, drawing: DataId, all: impl IntoIterator<Item = DrawingTransaction>) {
    let project = shop.view();
    let mut cb = ChangeBuilder::from(&*project);
    let data = project.open_data_by_id::<DrawingModule>(drawing).unwrap();
    for args in all {
        data.apply_persistent(args, &mut cb);
    }
    shop.peer.project.apply_changes(cb, &shop.reg).unwrap();
}

fn add(shop: &mut Workshop, drawing: DataId, sheet: Uuid, views: impl IntoIterator<Item = View>) {
    let views = views.into_iter();
    let views = views.map(|view| DrawingTransaction::AddView { sheet, view });
    draw(shop, drawing, views);
}

/// The items the changes alone tell, which the check of the models leaves as they are.
fn listed(shop: &Workshop) -> Vec<Item> {
    let mut session = shop.session();
    let at_once: Vec<Item> = session.review().items().cloned().collect();
    let checked: Vec<Item> = built(&mut session, &shop.reg).items().cloned().collect();
    assert_eq!(checked, at_once);
    assert_eq!(session.review().left(), 0);
    at_once
}

/// Draws `what` with a side view and a section on one branch while the other deletes it.
fn drawn_and_deleted(what: Placed, name: &str, drawn_on_tall: bool) {
    let (mut shop, source) = placing(what);
    let drawing = new_drawing(&mut shop);
    shop.bring_to_tall();
    let views = [base(1, source, Direction::Front), side(2, 1), section(3, 1)];
    let deleted_on = if drawn_on_tall {
        delete_source(&mut shop, what, source);
        shop.on_tall(|shop| add(shop, drawing, SHEET, views));
        "Main"
    } else {
        add(&mut shop, drawing, SHEET, views);
        shop.on_tall(|shop| delete_source(shop, what, source));
        "Tall"
    };
    let session = shop.session();
    assert_eq!(session.review().groups[0].name, "/Plan");
    let item = only(session.review());
    assert_eq!(listed(&shop), std::slice::from_ref(&item));
    assert_eq!(item.about, About::LostAnchor);
    assert_eq!(item.object, Some(json!({ "view": Uuid::from_u128(1) })));
    assert_eq!(item.name.as_deref(), Some("Front"));
    let said = format!("{name} was deleted on {deleted_on}, so this view shows nothing.");
    assert_eq!(item.text, said);

    session.accept(&mut shop.peer.project, &shop.reg).unwrap();
    let merged = shop.view();
    let merged = merged.open_data_by_id::<DrawingModule>(drawing).unwrap();
    assert_eq!(merged.persistent.sheets()[0].views().len(), 3);
}

#[test]
fn a_view_of_a_part_the_other_branch_deleted_is_listed_without_its_sides_and_sections() {
    drawn_and_deleted(Placed::Part, "Bracket", true);
    drawn_and_deleted(Placed::Part, "Bracket", false);
}

#[test]
fn a_view_of_an_inline_part_the_other_branch_deleted_is_listed() {
    drawn_and_deleted(Placed::InlinePart, "Part 1", true);
    drawn_and_deleted(Placed::InlinePart, "Part 1", false);
}

#[test]
fn a_view_of_an_assembly_the_other_branch_deleted_is_listed() {
    drawn_and_deleted(Placed::Assembly, "Frame", true);
    drawn_and_deleted(Placed::Assembly, "Frame", false);
}

#[test]
fn a_new_section_of_a_view_both_branches_have_is_listed_itself_with_its_sheet() {
    let (mut shop, part) = placing(Placed::Part);
    let drawing = new_drawing(&mut shop);
    draw(
        &mut shop,
        drawing,
        [sheet(Uuid::from_u128(0x702), "Sheet 2")],
    );
    add(&mut shop, drawing, SHEET, [base(1, part, Direction::Front)]);
    shop.bring_to_tall();
    delete_source(&mut shop, Placed::Part, part);
    assert_eq!(listed(&shop), [], "Main shows the empty view already");
    shop.on_tall(|shop| add(shop, drawing, SHEET, [section(2, 1)]));
    let item = only(shop.session().review());
    assert_eq!(item.name.as_deref(), Some("Section A-A on Sheet 1"));
    assert_eq!(item.object, Some(json!({ "view": Uuid::from_u128(2) })));
}

#[test]
fn many_views_of_one_drawing_take_one_line_with_their_number() {
    let all = [Direction::Front, Direction::Top, Direction::Left];
    let three = |of| (1..).zip(all).map(move |(id, seen)| base(id, of, seen));
    let (mut shop, frame) = placing(Placed::Assembly);
    let part = shop.peer.part;
    let drawing = new_drawing(&mut shop);
    shop.bring_to_tall();
    delete_source(&mut shop, Placed::Assembly, frame);
    shop.on_tall(|shop| add(shop, drawing, SHEET, three(frame)));
    assert_eq!(listed(&shop).len(), 3);

    shop.on_tall(|shop| {
        let more = [base(4, frame, Direction::Back), side(5, 4)];
        add(shop, drawing, SHEET, more);
    });
    let item = only(shop.session().review());
    assert_eq!((&item.name, &item.object), (&None, &None));
    assert_eq!(
        item.text,
        "5 views show nothing, since Frame was deleted on Main."
    );

    delete_source(&mut shop, Placed::Part, part);
    shop.on_tall(|shop| add(shop, drawing, SHEET, [base(6, part, Direction::Iso)]));
    let of_plan = |item: &&Item| item.data == Some(drawing);
    let listed = listed(&shop);
    let told: Vec<&Item> = listed.iter().filter(of_plan).collect();
    assert_eq!(told.len(), 1);
    assert_eq!(
        told[0].text,
        "6 views show nothing, since what they show was deleted on Main."
    );
}

fn finite(number: f64) -> Finite {
    number.try_into().unwrap()
}

fn at(x: f64, y: f64) -> [Finite; 2] {
    [x, y].map(finite)
}

fn on_sheet(change: SheetChange) -> DrawingTransaction {
    DrawingTransaction::EditSheet { id: SHEET, change }
}

fn on_view(id: u128, change: ViewChange) -> DrawingTransaction {
    let id = Uuid::from_u128(id);
    DrawingTransaction::EditView { id, change }
}

fn on_dimension(change: DimensionChange) -> DrawingTransaction {
    let id = Uuid::from_u128(4);
    DrawingTransaction::EditDimension { id, change }
}

fn on_note(change: NoteChange) -> DrawingTransaction {
    let id = Uuid::from_u128(5);
    DrawingTransaction::EditNote { id, change }
}

fn on_list(change: PartsTableChange) -> DrawingTransaction {
    let id = Uuid::from_u128(6);
    DrawingTransaction::EditPartsTable { id, change }
}

fn edge() -> ItemRef {
    ItemRef {
        path: Vec::new(),
        on: TopoRef {
            name: TopoName {
                step: Uuid::from_u128(1),
                kind: SubshapeKind::Edge,
                tag: NameTag::ChamferFace,
                parents: Vec::new(),
            },
            selector: RefSelector::Single,
            fingerprint: Fingerprint {
                centroid: [0.0, 5.0, 0.0],
                size: 10.0,
                geometry: GeometryKey::Line {
                    direction: [0.0, 1.0, 0.0],
                },
            },
            adjacency: Vec::new(),
        },
        alike: 1,
        beside: [None; 2],
        holes: Vec::new(),
        cut: None,
    }
}

const fn length(along: Along, from: ItemRef) -> Measures {
    Measures::Distance {
        from,
        to: None,
        along,
    }
}

fn dimension(id: u128, view: u128) -> DrawingTransaction {
    DrawingTransaction::AddDimension(Box::new(Dimension {
        id: Uuid::from_u128(id),
        view: Uuid::from_u128(view),
        measures: length(Along::Aligned, edge()),
        at: at(0.0, -12.0),
        decimals: None,
        tolerance: None,
        text: None,
    }))
}

fn note(id: u128, sheet: Uuid, text: &str) -> DrawingTransaction {
    let note = Note {
        id: Uuid::from_u128(id),
        at: at(20.0, 60.0),
        text: text.into(),
    };
    DrawingTransaction::AddNote { sheet, note }
}

/// The front of the bracket 1 with its side 2, its section 3, the dimension 4 and the parts
/// list 6, and the note 5, on both branches.
fn drawn() -> (Workshop, DataId, DataId) {
    let (mut shop, part) = placing(Placed::Part);
    let drawing = new_drawing(&mut shop);
    let views = [base(1, part, Direction::Front), side(2, 1), section(3, 1)];
    add(&mut shop, drawing, SHEET, views);
    let list = PartsTable::new(Uuid::from_u128(6), Uuid::from_u128(1));
    let written = [
        dimension(4, 1),
        note(5, SHEET, "Break all edges"),
        DrawingTransaction::AddPartsTable(Box::new(list)),
    ];
    draw(&mut shop, drawing, written);
    shop.bring_to_tall();
    (shop, drawing, part)
}

fn shown(session: &Session, drawing: DataId) -> Drawing {
    let data = session.result().open_data_by_id::<DrawingModule>(drawing);
    data.unwrap().persistent.clone()
}

/// Main and Tall each write their change, and the review lists the one field with both inputs as
/// `row` has them. Each of its two choices makes the result what that branch drew.
fn competes(row: &str, main: DrawingTransaction, tall: DrawingTransaction, inputs: [&str; 2]) {
    let (mut shop, drawing, _) = drawn();
    draw(&mut shop, drawing, [main]);
    shop.on_tall(|shop| draw(shop, drawing, [tall]));
    let mut session = shop.session();
    let branches = [session.before(), session.source()].map(|branch| {
        let data = branch.open_data_by_id::<DrawingModule>(drawing);
        data.unwrap().persistent.clone()
    });
    let item = only(session.review());
    let about = field(&item).clone();
    let name = item.name.as_deref().map(|name| format!("{name} · "));
    let told = format!("{}{}", name.unwrap_or_default(), about.label);
    assert_eq!(told, row);
    let texts: Vec<&str> = about.inputs.iter().map(|input| &*input.text).collect();
    assert_eq!(texts, inputs, "{row}");
    let said = format!("Both branches changed this. The result uses {}.", inputs[1]);
    assert_eq!(item.text, said);
    assert_eq!(session.review().left(), 1);
    for (input, branch) in about.inputs.iter().zip(branches) {
        let chosen = session.choose(&shop.reg, &about.item, Some(input.value.clone()));
        assert_eq!(chosen.unwrap(), [], "{row}");
        assert_eq!(shown(&session, drawing), branch, "{row}: {}", input.text);
        assert_eq!(session.review().left(), 0);
        let used = field(&only(session.review())).used.clone();
        assert_eq!(used.as_deref(), Some(&*input.text));
    }
    let chosen = shown(&session, drawing);
    session.accept(&mut shop.peer.project, &shop.reg).unwrap();
    let merged = shop.view();
    let merged = merged.open_data_by_id::<DrawingModule>(drawing).unwrap();
    assert_eq!(*merged.persistent, chosen);
}

#[test]
fn a_field_of_a_sheet_both_branches_set_is_listed_with_both_values() {
    competes(
        "Projection angle",
        DrawingTransaction::SetAngle(ProjectionAngle::Third),
        // Set and set back, which is a choice as well.
        DrawingTransaction::SetAngle(ProjectionAngle::First),
        ["Third angle", "First angle"],
    );
    let of_sheet = |row: &str, main, tall, inputs| {
        competes(
            &format!("Sheet 1 · {row}"),
            on_sheet(main),
            on_sheet(tall),
            inputs,
        );
    };
    of_sheet(
        "Paper",
        SheetChange::SetPaper(Paper::A3),
        SheetChange::SetPaper(Paper::Custom {
            width: finite(300.0),
            height: finite(200.5),
        }),
        ["A3", "300 x 200.5 mm"],
    );
    let scale = |model| SheetChange::SetScale(Scale::new(1, model).unwrap());
    of_sheet("Scale", scale(2), scale(5), ["1:2", "1:5"]);
    let author = |name: &str| SheetChange::SetTitle {
        field: TitleField::Author,
        text: name.into(),
    };
    of_sheet(
        "Author in the title block",
        author("Kim"),
        author(""),
        ["Kim", "Empty"],
    );
}

#[test]
fn a_new_name_of_a_sheet_competes_with_another_one() {
    let name = |name: &str| on_sheet(SheetChange::Rename(name.into()));
    let (mut shop, drawing, _) = drawn();
    draw(&mut shop, drawing, [name("Overview")]);
    shop.on_tall(|shop| draw(shop, drawing, [name("Details")]));
    let item = only(shop.session().review());
    assert_eq!(item.name.as_deref(), Some("Details"));
    assert_eq!(field(&item).label, "Name");
}

#[test]
fn a_field_of_a_view_both_branches_set_is_listed_with_both_values() {
    let of = |row: &str, view, main, tall, inputs| {
        competes(row, on_view(view, main), on_view(view, tall), inputs);
    };
    of(
        "Front · Position",
        1,
        ViewChange::SetPlace(at(120.0, 85.5)),
        ViewChange::SetPlace(at(60.0, 200.0)),
        ["120, 85.5 mm", "60, 200 mm"],
    );
    of(
        "Front · Scale",
        1,
        ViewChange::SetScale(Scale::new(2, 1)),
        ViewChange::SetScale(None),
        ["2:1", "Same as the sheet"],
    );
    of(
        "Right · Scale",
        2,
        ViewChange::SetScale(Scale::new(2, 1)),
        ViewChange::SetScale(None),
        ["2:1", "Same as its view"],
    );
    of(
        "Right · Gap",
        2,
        ViewChange::SetGap(finite(10.0)),
        ViewChange::SetGap(finite(25.0)),
        ["10 mm", "25 mm"],
    );
    of(
        "Section A-A · Cut line",
        3,
        ViewChange::SetCutLine([at(-10.0, 1.0), at(10.0, 1.0)]),
        ViewChange::SetCutLine([at(-10.0, 2.0), at(10.0, 2.0)]),
        ["As on Main", "As on Tall"],
    );
}

#[test]
fn a_direction_both_branches_turned_names_the_view_as_the_result_shows_it() {
    let turned = |direction| on_view(1, ViewChange::SetDirection(direction));
    let (mut shop, drawing, _) = drawn();
    draw(&mut shop, drawing, [turned(Direction::Top)]);
    shop.on_tall(|shop| draw(shop, drawing, [turned(Direction::Left)]));
    let item = only(shop.session().review());
    assert_eq!(item.name.as_deref(), Some("Left"));
    let about = field(&item);
    assert_eq!(about.label, "Direction");
    let texts: Vec<&str> = about.inputs.iter().map(|input| &*input.text).collect();
    assert_eq!(texts, ["Top", "Left"]);
}

#[test]
fn a_field_of_a_dimension_both_branches_set_is_listed_with_both_values() {
    let of = |row: &str, main, tall, inputs| {
        let row = format!("Dimension in Front · {row}");
        competes(&row, on_dimension(main), on_dimension(tall), inputs);
    };
    let off = |off| {
        Some(GivenTolerance {
            on: Quantity::Size,
            off,
        })
    };
    of(
        "Tolerance",
        DimensionChange::SetTolerance(off(Tolerance::Symmetric(finite(0.005)))),
        DimensionChange::SetTolerance(off(Tolerance::Limits {
            upper: finite(0.2),
            lower: finite(-0.1),
        })),
        ["±0.005 mm", "+0.2 / -0.1 mm"],
    );
    of(
        "Tolerance",
        DimensionChange::SetTolerance(off(Tolerance::Fit("H7".into()))),
        DimensionChange::SetTolerance(None),
        ["H7", "None"],
    );
    let around = |before: &str| {
        DimensionChange::SetText(Some(DimensionText::Around {
            before: before.into(),
            after: String::new(),
        }))
    };
    of("Text", around("4x"), around("6x"), ["4x …", "6x …"]);
    of(
        "Text",
        DimensionChange::SetText(Some(DimensionText::Instead("See part list".into()))),
        DimensionChange::SetText(None),
        ["See part list", "Measured"],
    );
    of(
        "Decimals",
        DimensionChange::SetDecimals(Some(1)),
        DimensionChange::SetDecimals(Some(3)),
        ["1", "3"],
    );
    of(
        "Position",
        DimensionChange::SetPlace(at(0.0, 14.0)),
        DimensionChange::SetPlace(at(0.0, -20.0)),
        ["0, 14 mm", "0, -20 mm"],
    );
    let measures = |along| DimensionChange::SetMeasures(Box::new(length(along, edge())));
    of(
        "Measurement",
        measures(Along::Horizontal),
        measures(Along::Vertical),
        ["Horizontal", "Vertical"],
    );
}

#[test]
fn a_field_of_a_note_and_a_parts_list_both_branches_set_is_listed_with_both_values() {
    let place = |x| NoteChange::SetPlace(at(x, 30.0));
    competes(
        "Note “Break all edges” · Position",
        on_note(place(10.0)),
        on_note(place(15.0)),
        ["10, 30 mm", "15, 30 mm"],
    );
    let list = "Parts list of Front";
    let place = PartsTableChange::SetPlace;
    competes(
        &format!("{list} · Position"),
        on_list(place(Some(at(190.0, 90.0)))),
        on_list(place(None)),
        ["190, 90 mm", "Above the title block"],
    );
    let put = |at| PartsTableChange::PlaceBalloon { number: 3, at };
    competes(
        &format!("{list} · Position of number 3"),
        on_list(put(Some(at(40.0, 10.0)))),
        on_list(put(None)),
        ["40, 10 mm", "Automatic"],
    );
}

#[test]
fn a_text_of_a_note_both_branches_wrote_is_listed_with_its_lines() {
    let text = |text: &str| on_note(NoteChange::SetText(text.into()));
    let (mut shop, drawing, _) = drawn();
    draw(&mut shop, drawing, [text("Deburr\nPaint black")]);
    let long = "All measures in millimeters unless the drawing says something else";
    shop.on_tall(|shop| draw(shop, drawing, [text(long)]));
    let item = only(shop.session().review());
    let short = "Note “All measures in millimeters…”";
    assert_eq!(item.name.as_deref(), Some(short));
    let about = field(&item);
    assert_eq!(about.label, "Text");
    let texts: Vec<&str> = about.inputs.iter().map(|input| &*input.text).collect();
    assert_eq!(texts, ["Deburr / Paint black", long]);
}

#[test]
fn lengths_read_in_the_unit_of_the_drawing() {
    let (mut shop, drawing, _) = drawn();
    let inches = DrawingTransaction::SetLength(LengthUnit::Inches);
    draw(&mut shop, drawing, [inches]);
    shop.bring_to_tall();
    let gap = |gap| on_view(2, ViewChange::SetGap(finite(gap)));
    draw(&mut shop, drawing, [gap(25.4)]);
    shop.on_tall(|shop| draw(shop, drawing, [gap(12.7)]));
    let item = only(shop.session().review());
    let texts = field(&item).inputs.iter().map(|input| input.text.clone());
    assert_eq!(texts.collect::<Vec<_>>(), ["1 in", "0.5 in"]);
}

#[test]
fn another_model_of_a_view_is_named_and_brings_its_exploded_view_along() {
    let (mut shop, drawing, _) = drawn();
    let table = shop.table;
    let frame = Uuid::from_u128(0x901);
    shop.assemble(AssemblyTransaction::AddExplosion(Explosion {
        id: frame,
        name: "Apart".into(),
        steps: Vec::new(),
        trails: false,
    }));
    let (cover, _) = peers::new_part(&mut shop.peer, &shop.reg, "/Cover");
    let cover = shop.view().open_document(cover).unwrap().primary();
    shop.bring_to_tall();
    let shows = |source| on_view(1, ViewChange::SetSource(source));
    draw(&mut shop, drawing, [shows(table)]);
    let apart = on_view(1, ViewChange::SetExplosion(Some(frame)));
    draw(&mut shop, drawing, [apart]);
    shop.on_tall(|shop| draw(shop, drawing, [shows(cover)]));

    let mut session = shop.session();
    let item = only(session.review());
    let about = field(&item).clone();
    assert_eq!(about.label, "Model");
    let texts: Vec<&str> = about.inputs.iter().map(|input| &*input.text).collect();
    assert_eq!(texts, ["Table", "Cover"]);
    for (input, holds) in about
        .inputs
        .iter()
        .zip([(table, Some(frame)), (cover, None)])
    {
        let value = Some(input.value.clone());
        session.choose(&shop.reg, &about.item, value).unwrap();
        let shown = shown(&session, drawing);
        let id = Uuid::from_u128(1);
        assert_eq!((shown.seen(id).unwrap().0, shown.explosion(id)), holds);
    }
}

/// Main shows the table in the view and Tall the frame, before Main picks an exploded view of the
/// table, so the result shows the frame with an exploded view it lacks. `tall` is the exploded view
/// of the frame Tall chose. Gives the frame and its exploded views.
fn chosen_after_the_other_model(tall: Option<Uuid>) -> (Workshop, DataId, DataId) {
    let (mut shop, drawing, _) = drawn();
    let table = shop.table;
    let explosion = |id, name: &str| {
        AssemblyTransaction::AddExplosion(Explosion {
            id,
            name: name.into(),
            steps: Vec::new(),
            trails: false,
        })
    };
    shop.assemble(explosion(APART, "Apart"));
    let frame = assemblies::new_assembly(&mut shop.peer, &shop.reg, "/Frame");
    let wide = [(WIDE, "Wide"), (OPEN, "Open")].map(|(id, name)| explosion(id, name));
    assemblies::assemble(&mut shop.peer, &shop.reg, frame, wide);
    shop.bring_to_tall();
    let shows = |source| on_view(1, ViewChange::SetSource(source));
    draw(&mut shop, drawing, [shows(table)]);
    let chosen = tall.map(|id| on_view(1, ViewChange::SetExplosion(Some(id))));
    let edit = std::iter::once(shows(frame)).chain(chosen);
    shop.on_tall(|shop| draw(shop, drawing, edit));
    let apart = on_view(1, ViewChange::SetExplosion(Some(APART)));
    draw(&mut shop, drawing, [apart]);
    (shop, drawing, frame)
}

const APART: Uuid = Uuid::from_u128(0x901);
const WIDE: Uuid = Uuid::from_u128(0x902);
const OPEN: Uuid = Uuid::from_u128(0x903);

#[test]
fn a_chosen_model_brings_its_exploded_view_back_over_a_later_one_of_the_other_model() {
    let id = Uuid::from_u128(1);
    let held = |drawing: &Drawing| (drawing.seen(id).unwrap().0, drawing.explosion(id));
    let model = |items: Vec<project::ReviewItem>| {
        let source =
            |item: &project::ReviewItem| item.target.get("field") == Some(&json!("source"));
        items.into_iter().find(source).unwrap()
    };
    for tall in [Some(WIDE), None] {
        let (mut shop, drawing, frame) = chosen_after_the_other_model(tall);
        let mut session = shop.session();
        assert_eq!(held(&shown(&session, drawing)), (frame, Some(APART)));
        let fields = session
            .review()
            .items()
            .filter_map(|item| match &item.about {
                About::Field(about) => Some((**about).clone()),
                _ => None,
            });
        let fields: Vec<merge_review::Field> = fields.collect();
        let about = fields.into_iter().find(|about| about.label == "Model");
        let about = about.unwrap();
        let [table_of, frame_of] = &about.inputs[..] else {
            panic!("two models, not {about:#?}");
        };
        let choice = Some(table_of.value.clone());
        session.choose(&shop.reg, &about.item, choice).unwrap();
        assert_eq!(held(&shown(&session, drawing)), (shop.table, Some(APART)));
        let choice = Some(frame_of.value.clone());
        session.choose(&shop.reg, &about.item, choice).unwrap();
        assert_eq!(held(&shown(&session, drawing)), (frame, tall));
        session.accept(&mut shop.peer.project, &shop.reg).unwrap();
        let now = |shop: &Workshop| {
            let view = shop.view();
            let data = view.open_data_by_id::<DrawingModule>(drawing);
            held(data.unwrap().persistent)
        };
        assert_eq!(now(&shop), (frame, tall));

        // Chosen after the merge, as a change of its own.
        let (mut shop, drawing, frame) = chosen_after_the_other_model(tall);
        let now = |shop: &Workshop| {
            let view = shop.view();
            let data = view.open_data_by_id::<DrawingModule>(drawing);
            held(data.unwrap().persistent)
        };
        let main = project::BranchId::main();
        shop.peer.project.merge_branch(shop.tall, main);
        let choose = |shop: &mut Workshop| {
            let project = &mut shop.peer.project;
            let item = model(project.review_items(&shop.reg, main).unwrap());
            let mut frame_of = item.alternatives.iter().map(|(_, value)| value);
            let frame_of = frame_of.next_back().unwrap().clone();
            project.choose(&shop.reg, &item, &frame_of).unwrap();
        };
        choose(&mut shop);
        assert_eq!(now(&shop), (frame, tall));
        shop.peer.project.undo_in(drawing);
        assert_eq!(now(&shop), (frame, Some(APART)));
        shop.peer.project.redo_in(drawing);
        assert_eq!(now(&shop), (frame, tall));

        // What was picked with both models known stays.
        shop.peer.project.undo_in(drawing);
        let open = on_view(1, ViewChange::SetExplosion(Some(OPEN)));
        draw(&mut shop, drawing, [open]);
        choose(&mut shop);
        assert_eq!(now(&shop), (frame, Some(OPEN)));
    }
}

#[test]
fn another_exploded_view_is_named_as_in_its_assembly() {
    let (mut shop, drawing, _) = drawn();
    let table = shop.table;
    let [apart, wide] = [0x901, 0x902].map(Uuid::from_u128);
    for (id, name) in [(apart, "Apart"), (wide, "Wide")] {
        shop.assemble(AssemblyTransaction::AddExplosion(Explosion {
            id,
            name: name.into(),
            steps: Vec::new(),
            trails: false,
        }));
    }
    draw(
        &mut shop,
        drawing,
        [on_view(1, ViewChange::SetSource(table))],
    );
    shop.bring_to_tall();
    let explode = |id| on_view(1, ViewChange::SetExplosion(id));
    draw(&mut shop, drawing, [explode(Some(apart))]);
    shop.on_tall(|shop| draw(shop, drawing, [explode(Some(wide)), explode(None)]));
    let item = only(shop.session().review());
    assert_eq!(field(&item).label, "Exploded view");
    let texts = field(&item).inputs.iter().map(|input| input.text.clone());
    assert_eq!(texts.collect::<Vec<_>>(), ["Apart", "Assembled"]);
}

#[test]
fn changes_of_different_fields_and_the_same_value_twice_ask_nothing() {
    let (mut shop, drawing, _) = drawn();
    let same = on_sheet(SheetChange::SetPaper(Paper::A3));
    let main = [same.clone(), on_view(1, ViewChange::SetHidden(true))];
    draw(&mut shop, drawing, main);
    let tall = [same, on_view(1, ViewChange::SetPlace(at(10.0, 10.0)))];
    shop.on_tall(|shop| draw(shop, drawing, tall));
    assert_eq!(listed(&shop), []);
}

/// What the review of a merge says where `main` and `tall` changed the drawing, as the row and
/// its sentence.
fn told(main: Vec<DrawingTransaction>, tall: Vec<DrawingTransaction>) -> Vec<(String, String)> {
    let (mut shop, drawing, _) = drawn();
    draw(
        &mut shop,
        drawing,
        [sheet(Uuid::from_u128(0x702), "Sheet 2")],
    );
    draw(
        &mut shop,
        drawing,
        [note(8, Uuid::from_u128(0x702), "Paint")],
    );
    shop.bring_to_tall();
    draw(&mut shop, drawing, main);
    shop.on_tall(|shop| draw(shop, drawing, tall));
    let items = listed(&shop).into_iter().map(|item| {
        assert_eq!(item.about, About::Deleted);
        (item.name.unwrap(), item.text)
    });
    items.collect()
}

fn row(name: &str, text: &str) -> (String, String) {
    (name.into(), text.into())
}

#[test]
fn a_dimension_added_to_a_view_the_other_branch_deleted_is_listed() {
    let delete = || vec![DrawingTransaction::RemoveView(Uuid::from_u128(1))];
    let front = "Front on Sheet 1";
    let said =
        "Front on Sheet 1 was deleted on Main, so the dimension added to it on Tall is gone.";
    assert_eq!(told(delete(), vec![dimension(9, 1)]), [row(front, said)]);
    let said =
        "Front on Sheet 1 was deleted on Tall, so the dimension added to it on Main is gone.";
    assert_eq!(told(vec![dimension(9, 1)], delete()), [row(front, said)]);

    // Those in its side view go with it as well.
    let two = vec![dimension(9, 1), dimension(10, 2)];
    let said =
        "Front on Sheet 1 was deleted on Main, so the 2 dimensions added to it on Tall are gone.";
    assert_eq!(told(delete(), two), [row(front, said)]);
}

#[test]
fn a_change_of_what_the_other_branch_deleted_is_listed_once_with_what_was_deleted() {
    let id = Uuid::from_u128;
    let changes = |name: &str| {
        let said = format!(
            "{name} was deleted on Main, so the changes made to it on Tall have no effect."
        );
        [(name.to_owned(), said)]
    };
    let dragged = on_dimension(DimensionChange::SetPlace(at(3.0, 4.0)));
    let gone = vec![DrawingTransaction::RemoveDimension(id(4))];
    let told_of = told(gone, vec![dragged.clone()]);
    assert_eq!(told_of, changes("Dimension in Front on Sheet 1"));
    let gone = || vec![DrawingTransaction::RemoveView(id(1))];
    let edits = vec![
        dragged,
        dimension(9, 1),
        on_view(1, ViewChange::SetAxes(true)),
    ];
    assert_eq!(told(gone(), edits), changes("Front on Sheet 1"));

    let gone = vec![DrawingTransaction::RemoveSheet(id(0x702))];
    let second = id(0x702);
    let mut view = side(11, 2);
    view.shows = Shows::Model {
        source: serde_json::from_value(json!(id(0x999))).unwrap(),
        direction: Direction::Top,
        at: at(0.0, 0.0),
        explosion: None,
        left_out: Default::default(),
    };
    let drawn = vec![
        DrawingTransaction::AddView {
            sheet: second,
            view,
        },
        note(12, second, "Deburr"),
    ];
    assert_eq!(told(gone, drawn), changes("Sheet 2"));

    let gone = vec![DrawingTransaction::RemoveNote(id(8))];
    let written = DrawingTransaction::EditNote {
        id: id(8),
        change: NoteChange::SetText("Paint black".into()),
    };
    let note = "Note “Paint black” on Sheet 2";
    assert_eq!(told(gone, vec![written]), changes(note));
}

#[test]
fn another_place_for_a_sheet_the_other_branch_deleted_is_listed_once() {
    let second = Uuid::from_u128(0x702);
    let changes = |name: &str| {
        let said = format!(
            "{name} was deleted on Main, so the changes made to it on Tall have no effect."
        );
        row(name, &said)
    };
    let gone = || vec![DrawingTransaction::RemoveSheet(second)];
    let moved = DrawingTransaction::MoveSheet {
        id: second,
        before: Some(SHEET),
    };
    assert_eq!(told(gone(), vec![moved.clone()]), [changes("Sheet 2")]);
    let renamed = DrawingTransaction::EditSheet {
        id: second,
        change: SheetChange::Rename("Details".into()),
    };
    assert_eq!(told(gone(), vec![moved, renamed]), [changes("Details")]);
}

#[test]
fn notes_that_read_alike_are_named_with_their_sheets() {
    let (mut shop, drawing, _) = drawn();
    let second = Uuid::from_u128(0x702);
    let alike = [
        sheet(second, "Sheet 2"),
        note(8, second, "Deburr"),
        note(9, SHEET, "Deburr"),
    ];
    draw(&mut shop, drawing, alike);
    shop.bring_to_tall();
    let moved = |x| {
        [8, 9].map(|id| DrawingTransaction::EditNote {
            id: Uuid::from_u128(id),
            change: NoteChange::SetPlace(at(x, 30.0)),
        })
    };
    draw(&mut shop, drawing, moved(10.0));
    shop.on_tall(|shop| draw(shop, drawing, moved(15.0)));
    let session = shop.session();
    let items = session
        .review()
        .items()
        .map(|item| item.name.clone().unwrap());
    let names = ["Note “Deburr” on Sheet 1", "Note “Deburr” on Sheet 2"];
    assert_eq!(items.collect::<Vec<_>>(), names);
}

/// Front as the only view of a drawing, on both branches.
fn front() -> (Workshop, DataId) {
    let (mut shop, part) = placing(Placed::Part);
    let drawing = new_drawing(&mut shop);
    let front = base(1, part, Direction::Front);
    add(&mut shop, drawing, SHEET, [front]);
    shop.bring_to_tall();
    (shop, drawing)
}

/// The items of a review in which Main turned Front to Iso and Tall added `added` to it, as the row
/// and its sentence.
fn turned_and_added(iso_first: bool, added: &[DrawingTransaction]) -> Vec<(String, String)> {
    let (mut shop, drawing) = front();
    let iso = [on_view(1, ViewChange::SetDirection(Direction::Iso))];
    if iso_first {
        draw(&mut shop, drawing, iso.clone());
    }
    shop.on_tall(|shop| draw(shop, drawing, added.iter().cloned()));
    if !iso_first {
        draw(&mut shop, drawing, iso);
    }
    let session = shop.session();
    let shown = shown(&session, drawing);
    let kept = usize::from(!iso_first) * added.len();
    let sheet = shown.sheet(SHEET).unwrap();
    assert_eq!(sheet.views().len() + sheet.dimensions().len(), 1 + kept);
    let items = session.review().items();
    items
        .map(|item| (item.name.clone().unwrap(), item.text.clone()))
        .collect()
}

#[test]
fn a_view_added_to_one_the_other_branch_turned_to_iso_is_listed() {
    let new = |view: View| DrawingTransaction::AddView { sheet: SHEET, view };
    let gone = |what: &str| {
        let said = format!(
            "Front was turned to Iso on Main. An Iso view has no side views or sections, so the \
             {what} gone."
        );
        [("Front".to_owned(), said)]
    };
    let refused = [row(
        "Front",
        "A side view or section was added to Front on Tall. An Iso view has none, so turning it \
         to Iso on Main has no effect.",
    )];
    let one = "one added on Tall is";
    for (added, what) in [
        (vec![new(side(2, 1)), dimension(9, 2)], one),
        (vec![new(section(3, 1))], one),
        // The side of a side goes with it.
        (
            vec![new(side(2, 1)), new(side(3, 2))],
            "2 added on Tall are",
        ),
    ] {
        assert_eq!(turned_and_added(true, &added), gone(what));
        assert_eq!(turned_and_added(false, &added), refused);
    }
}

#[test]
fn a_direction_both_branches_turned_is_listed_once_beside_a_new_side_view() {
    let turned = |direction| on_view(1, ViewChange::SetDirection(direction));
    let (mut shop, drawing) = front();
    let new = DrawingTransaction::AddView {
        sheet: SHEET,
        view: side(2, 1),
    };
    shop.on_tall(|shop| draw(shop, drawing, [turned(Direction::Top), new]));
    draw(&mut shop, drawing, [turned(Direction::Iso)]);
    let item = only(shop.session().review());
    assert_eq!(field(&item).label, "Direction");

    // One that turned back before the merge took nothing away that is still there.
    let (mut shop, drawing) = front();
    draw(&mut shop, drawing, [turned(Direction::Iso)]);
    draw(&mut shop, drawing, [turned(Direction::Front)]);
    let new = DrawingTransaction::AddView {
        sheet: SHEET,
        view: side(2, 1),
    };
    shop.on_tall(|shop| draw(shop, drawing, [new]));
    assert_eq!(listed(&shop), []);
}

#[test]
fn what_a_branch_took_back_itself_and_a_plain_deletion_are_not_listed() {
    let id = Uuid::from_u128;
    let gone = || vec![DrawingTransaction::RemoveView(id(1))];
    assert_eq!(told(gone(), vec![]), []);
    assert_eq!(told(gone(), gone()), []);
    let taken_back = vec![
        dimension(9, 1),
        DrawingTransaction::RemoveDimension(id(9)),
        on_view(1, ViewChange::SetAxes(true)),
        DrawingTransaction::RemoveView(id(1)),
    ];
    assert_eq!(told(gone(), taken_back), []);
    let own = vec![dimension(9, 1)];
    assert_eq!(
        told(vec![on_note(NoteChange::SetText("Paint".into()))], own),
        []
    );
}

/// Both branches scale a view that one of them deletes afterwards.
#[test]
fn a_field_of_a_view_that_is_gone_waits_for_no_choice() {
    let (mut shop, drawing, _) = drawn();
    let scale = |model| on_view(1, ViewChange::SetScale(Scale::new(1, model)));
    draw(&mut shop, drawing, [scale(2)]);
    let gone = DrawingTransaction::RemoveView(Uuid::from_u128(1));
    shop.on_tall(|shop| draw(shop, drawing, [scale(5)]));
    shop.on_tall(|shop| draw(shop, drawing, [gone]));
    let session = shop.session();
    assert_eq!(session.review().left(), 0);
    session.accept(&mut shop.peer.project, &shop.reg).unwrap();
    let left = merge_review::review_left(&shop.peer.project, &shop.reg).unwrap();
    assert_eq!(left.left(), 0);
}

#[test]
fn numbers_an_export_saved_are_no_change_of_a_deleted_view() {
    let gone = vec![DrawingTransaction::RemoveView(Uuid::from_u128(1))];
    let source = serde_json::from_value(json!(Uuid::from_u128(7))).unwrap();
    let overrides = ParameterOverrides::new();
    let part = Part { source, overrides };
    let numbers = vec![PartNumber { part, number: 1 }];
    let saved = vec![on_list(PartsTableChange::GiveNumbers(numbers))];
    assert_eq!(told(gone, saved), []);
}

/// Chooses the input that reads `text` for the field `label`.
fn choose(
    session: &mut Session,
    shop: &Workshop,
    label: &str,
    text: &str,
) -> Result<(), ChooseError> {
    let about = session.review().items().find_map(|item| match &item.about {
        About::Field(about) if about.label == label => Some((**about).clone()),
        _ => None,
    });
    let about = about.unwrap_or_else(|| panic!("no {label}"));
    let input = about.inputs.iter().find(|input| input.text == text);
    let input = input.unwrap_or_else(|| panic!("no {text} in {:?}", about.inputs));
    let gone = session.choose(&shop.reg, &about.item, Some(input.value.clone()))?;
    assert_eq!(gone, []);
    Ok(())
}

/// The drawing `data` of `shop` after the merge.
fn merged(shop: &Workshop, data: DataId) -> Drawing {
    let view = shop.view();
    let data = view.open_data_by_id::<DrawingModule>(data).unwrap();
    data.persistent.clone()
}

#[test]
fn a_choice_of_what_the_result_has_keeps_the_exploded_view() {
    let front = Uuid::from_u128(1);
    let scale = |model| on_view(1, ViewChange::SetScale(Scale::new(1, model)));
    let exploded = |id| on_view(1, ViewChange::SetExplosion(Some(id)));
    for text in ["1:5", "1:2"] {
        let (mut shop, drawing, _) = drawn();
        draw(&mut shop, drawing, [exploded(APART)]);
        shop.bring_to_tall();
        shop.on_tall(|shop| draw(shop, drawing, [scale(2)]));
        draw(&mut shop, drawing, [scale(5)]);
        let mut session = shop.session();
        choose(&mut session, &shop, "Scale", text).unwrap();
        session.accept(&mut shop.peer.project, &shop.reg).unwrap();
        assert_eq!(
            merged(&shop, drawing).explosion(front),
            Some(APART),
            "{text}"
        );
    }
    let (mut shop, drawing, _) = drawn();
    shop.on_tall(|shop| draw(shop, drawing, [exploded(WIDE)]));
    draw(&mut shop, drawing, [exploded(APART)]);
    let mut session = shop.session();
    for (text, id) in [("As on Main", APART), ("As on Tall", WIDE)] {
        choose(&mut session, &shop, "Exploded view", text).unwrap();
        assert_eq!(shown(&session, drawing).explosion(front), Some(id));
    }
    session.accept(&mut shop.peer.project, &shop.reg).unwrap();
    let left = merge_review::review_left(&shop.peer.project, &shop.reg).unwrap();
    assert_eq!(left.left(), 0);
}

#[test]
fn a_chosen_model_brings_the_numbers_a_parts_list_was_added_with() {
    let (mut shop, frame) = placing(Placed::Assembly);
    let drawing = new_drawing(&mut shop);
    let bracket = shop.peer.part;
    add(
        &mut shop,
        drawing,
        SHEET,
        [base(1, bracket, Direction::Front)],
    );
    shop.bring_to_tall();
    let shows = |source| on_view(1, ViewChange::SetSource(source));
    let mut list = PartsTable::new(Uuid::from_u128(6), Uuid::from_u128(1));
    let overrides = ParameterOverrides::new();
    let part = Part {
        source: bracket,
        overrides,
    };
    list.numbers = vec![PartNumber { part, number: 7 }];
    list.placed.insert(7, at(30.0, 40.0));
    let add_list = DrawingTransaction::AddPartsTable(Box::new(list.clone()));
    draw(&mut shop, drawing, [shows(frame), add_list]);
    let table = shop.table;
    shop.on_tall(|shop| draw(shop, drawing, [shows(table)]));
    let mut session = shop.session();
    assert_eq!(
        shown(&session, drawing).seen(Uuid::from_u128(1)).unwrap().0,
        table
    );
    let about = session.review().items().find_map(|item| match &item.about {
        About::Field(about) if about.label == "Model" => Some((**about).clone()),
        _ => None,
    });
    let about = about.unwrap();
    let main = Some(about.inputs[0].value.clone());
    session.choose(&shop.reg, &about.item, main).unwrap();
    assert_eq!(
        *shown(&session, drawing).parts_table(list.id).unwrap(),
        list
    );
}

/// What the item of the field `label` says.
fn says(session: &Session, label: &str) -> String {
    let mut items = session.review().items();
    let of_field =
        |item: &&Item| matches!(&item.about, About::Field(about) if about.label == label);
    items.find(of_field).unwrap().text.clone()
}

#[test]
fn iso_is_no_choice_for_a_view_with_a_side_view() {
    let turned = |direction| on_view(1, ViewChange::SetDirection(direction));
    let (mut shop, drawing) = front();
    let view = side(2, 1);
    let new = DrawingTransaction::AddView { sheet: SHEET, view };
    shop.on_tall(|shop| draw(shop, drawing, [turned(Direction::Top), new]));
    draw(&mut shop, drawing, [turned(Direction::Iso)]);
    let mut session = shop.session();
    let refused = choose(&mut session, &shop, "Direction", "Iso");
    assert_eq!(refused, Err(ChooseError::Value));
    assert_eq!(session.review().left(), 1);
    assert!(says(&session, "Direction").ends_with("The result uses Top."));
    choose(&mut session, &shop, "Direction", "Top").unwrap();
    assert_eq!(session.review().left(), 0);
}

/// Main shows the table Apart. Tall shows the frame, exploded and then assembled again.
fn assembled_on_tall() -> (Workshop, DataId, DataId) {
    let (mut shop, drawing, frame) = chosen_after_the_other_model(Some(WIDE));
    let assembled = on_view(1, ViewChange::SetExplosion(None));
    shop.on_tall(|shop| draw(shop, drawing, [assembled]));
    (shop, drawing, frame)
}

#[test]
fn a_chosen_exploded_view_stays_when_a_model_is_chosen_after_it() {
    let front = Uuid::from_u128(1);
    let held = |drawing: &Drawing| (drawing.seen(front).unwrap().0, drawing.explosion(front));
    for (model, first) in [("Table", true), ("Table", false), ("Frame", true)] {
        let (mut shop, drawing, frame) = assembled_on_tall();
        let source = if model == "Table" { shop.table } else { frame };
        let mut session = shop.session();
        let picks = [("Exploded view", "Assembled"), ("Model", model)];
        let [one, two] = if first { picks } else { [picks[1], picks[0]] };
        choose(&mut session, &shop, one.0, one.1).unwrap();
        choose(&mut session, &shop, two.0, two.1).unwrap();
        session.accept(&mut shop.peer.project, &shop.reg).unwrap();
        assert_eq!(
            held(&merged(&shop, drawing)),
            (source, None),
            "{model} {first}"
        );
    }

    // Chosen after the merge, each as a change of its own.
    let (mut shop, drawing, _) = assembled_on_tall();
    let session = shop.session();
    session.accept(&mut shop.peer.project, &shop.reg).unwrap();
    let table = json!(on_view(1, ViewChange::SetSource(shop.table)));
    for (field, value) in [
        (
            "explosion",
            json!(on_view(1, ViewChange::SetExplosion(None))),
        ),
        ("source", table),
    ] {
        let main = project::BranchId::main();
        let items = shop.peer.project.review_items(&shop.reg, main).unwrap();
        let item = items.iter().find(|item| item.target["field"] == field);
        let chosen = shop.peer.project.choose(&shop.reg, item.unwrap(), &value);
        chosen.unwrap();
    }
    assert_eq!(held(&merged(&shop, drawing)), (shop.table, None));
}

#[test]
fn an_exploded_view_chosen_for_the_other_model_gives_way_and_says_so() {
    let front = Uuid::from_u128(1);
    let (shop, drawing, _) = chosen_after_the_other_model(Some(WIDE));
    let mut session = shop.session();
    choose(&mut session, &shop, "Exploded view", "Wide").unwrap();
    assert_eq!(shown(&session, drawing).explosion(front), Some(WIDE));
    choose(&mut session, &shop, "Model", "Table").unwrap();
    assert_eq!(shown(&session, drawing).explosion(front), Some(APART));
    let said = says(&session, "Exploded view");
    assert!(
        said.contains("You chose") && said.ends_with("the result uses Apart."),
        "{said}"
    );
}

#[test]
fn a_chosen_paper_brings_the_places_on_it() {
    let paper = |paper, x, y| {
        [
            on_sheet(SheetChange::SetPaper(paper)),
            on_view(1, ViewChange::SetPlace(at(x, y))),
            on_note(NoteChange::SetPlace(at(x, y))),
        ]
    };
    let (mut shop, drawing, part) = drawn();
    draw(&mut shop, drawing, paper(Paper::A3, 150.0, 210.0));
    let mut new = base(9, part, Direction::Top);
    if let Shows::Model { at: place, .. } = &mut new.shows {
        *place = at(700.0, 1000.0);
    }
    let new = DrawingTransaction::AddView {
        sheet: SHEET,
        view: new,
    };
    let edit = paper(Paper::A0, 420.0, 590.0).into_iter().chain([new]);
    shop.on_tall(|shop| draw(shop, drawing, edit));
    let mut session = shop.session();
    // The paper chosen last moves what it finds, also a place chosen before.
    choose(&mut session, &shop, "Position", "420, 590 mm").unwrap();
    choose(&mut session, &shop, "Paper", "A3").unwrap();
    let result = shown(&session, drawing);
    let place = |id| match result.view(Uuid::from_u128(id)).unwrap().1.shows {
        Shows::Model { at, .. } | Shows::Section { at, .. } => at.map(Finite::get),
        Shows::Side { .. } => panic!("lies beside its view"),
    };
    assert_eq!(place(1), [150.0, 210.0]);
    let note = result.note(Uuid::from_u128(5)).unwrap().at;
    assert_eq!(note, at(150.0, 210.0));
    // Main never saw this one, so it keeps its share of the paper.
    let [width, height] = result.sheet(SHEET).unwrap().size();
    let [x, y] = place(9);
    assert!(
        x > width / 2.0 && x < width && y > height / 2.0 && y < height,
        "{x} {y}"
    );
    assert_eq!(
        says(&session, "Position"),
        "Both branches changed this. You chose 420, 590 mm, but the result uses 150, 210 mm."
    );
}
