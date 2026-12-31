//! What the review of a merge lists of the views of drawings (`docs/specs/branches.md` section 6).

#[path = "../../modules/tests/common/assemblies.rs"]
mod assemblies;
#[path = "../../modules/tests/common/peers.rs"]
mod peers;
#[path = "common/workshop.rs"]
mod workshop;

use drawing_module::{
    Cut, Direction, DrawingModule, DrawingTransaction, Finite, Paper, Scale, Sheet, Shows, Side,
    View,
};
use merge_review::{About, Item};
use project::{ChangeBuilder, DataId};
use serde_json::json;
use uuid::Uuid;
use workshop::{built, delete_source, only, placing, Placed, Workshop};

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
