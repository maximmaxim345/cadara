//! A merge reviewed before it is written (`docs/specs/branches.md` sections 5 to 8 and 11).

#[path = "common/peers.rs"]
mod peers;

use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::{ExtrudeChange, ExtrudeExtent};
use modeling_module::operation::ModelingChange;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::ModelingModule;
use peers::{bracket, commit_all, depth, depth_of, Peer, EXTRUDE};
use project::{
    AcceptMergeError, Access, BranchId, ChooseError, MergeProposal, MergeSide, ModuleRegistry,
    Project, ReviewItem, WriteRefusal,
};
use serde_json::{json, Value};

fn set(name: &str, text: &str) -> ModelingTransaction {
    ModelingTransaction::SetParameter(Parameter::new(name, text))
}

fn typed(expression: Option<&str>) -> ModelingTransaction {
    ModelingTransaction::SetExpression {
        step_id: EXTRUDE,
        input: Input::Number(Number::Depth),
        expression: expression.map(|text| Expression::new(text, Units::default())),
        settled: None,
    }
}

const fn extent(extent: ExtrudeExtent) -> ModelingTransaction {
    ModelingTransaction::Edit {
        step_id: EXTRUDE,
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(extent)),
    }
}

fn extent_field() -> Value {
    json!({ "step": EXTRUDE, "field": "Extrude.SetExtent" })
}

fn depth_field() -> Value {
    json!({ "step": EXTRUDE, "input": { "Number": "Depth" } })
}

/// The bracket with a branch Tall from its present state, open on Main.
fn workshop(reg: &ModuleRegistry) -> (Peer, BranchId) {
    let mut peer = bracket(reg);
    let tall = BranchId::new();
    peer.project.create_branch(tall, "Tall", reg).unwrap();
    peer.project.open_branch(BranchId::main());
    (peer, tall)
}

/// The workshop with 8 mm and the parameter `shelf` on Main, 12 mm and `top` on Tall.
fn edited(reg: &ModuleRegistry) -> (Peer, BranchId) {
    let (mut peer, tall) = workshop(reg);
    peer.commit(reg, depth(8.0));
    peer.commit(reg, set("shelf", "1"));
    on(&mut peer, tall, |peer| {
        peer.commit(reg, depth(12.0));
        peer.commit(reg, set("top", "48"));
    });
    (peer, tall)
}

/// Edits on `branch`, back on Main after.
fn on(peer: &mut Peer, branch: BranchId, edits: impl FnOnce(&mut Peer)) {
    peer.project.open_branch(branch);
    edits(peer);
    peer.project.open_branch(BranchId::main());
}

/// What a project shows of the part: its depth and the parameters besides `w`.
fn shown(project: &Project, peer: &Peer, reg: &ModuleRegistry) -> (f64, Vec<String>) {
    let view = project.create_view(reg).unwrap();
    let data = view.open_data_by_id::<ModelingModule>(peer.part).unwrap();
    let names = data.persistent.parameters().iter().map(|p| p.name.clone());
    let mut names: Vec<String> = names.filter(|name| name != "w").collect();
    names.sort();
    (
        peers::resolved_depth(data.persistent).expect("the depth evaluates"),
        names,
    )
}

fn named(names: &[&str]) -> Vec<String> {
    names.iter().map(ToString::to_string).collect()
}

fn propose(peer: &Peer, tall: BranchId, reg: &ModuleRegistry) -> MergeProposal {
    let proposal = peer.project.propose_merge(reg, tall).unwrap();
    let unmerged = peer.project.unmerged_changes(reg, tall).unwrap();
    assert_eq!(unmerged, proposal.brings(reg));
    proposal
}

fn only_item(proposal: &MergeProposal) -> ReviewItem {
    let [item] = proposal.items() else {
        panic!("one item, not {:?}", proposal.items());
    };
    item.clone()
}

#[test]
fn a_proposal_shows_before_source_and_result_and_writes_nothing() {
    let reg = modules::registry();
    let (peer, tall) = edited(&reg);
    let log = peer.project.log().len();
    let mut proposal = propose(&peer, tall, &reg);

    let shown = |project: &Project| shown(project, &peer, &reg);
    assert_eq!(shown(proposal.before()), (8.0, named(&["shelf"])));
    assert_eq!(shown(proposal.source()), (12.0, named(&["top"])));
    assert_eq!(shown(proposal.result()), (12.0, named(&["shelf", "top"])));

    let item = only_item(&proposal);
    assert_eq!((item.data, &item.target), (peer.part, &depth_field()));
    let values: Vec<&Value> = item.alternatives.iter().map(|(_, v)| v).collect();
    assert_eq!(values, [&json!(8.0), &json!(12.0)]);
    assert_eq!(
        proposal.sides(&reg, &item.keys),
        [Some(MergeSide::Into), Some(MergeSide::From)]
    );
    assert_eq!(item.current, Some(json!(12.0)));

    proposal.choose(&reg, &item, Some(json!(8.0))).unwrap();
    assert_eq!(shown(proposal.result()), (8.0, named(&["shelf", "top"])));
    assert_eq!(proposal.chosen(&item), Some(&json!(8.0)));
    assert_eq!(proposal.left().count(), 0);
    proposal.choose(&reg, &item, None).unwrap();
    assert_eq!(shown(proposal.result()).0, 12.0);
    assert_eq!(proposal.left().count(), 1);

    drop(proposal);
    assert_eq!(peer.project.log().len(), log);
}

#[test]
fn a_branch_without_changes_brings_nothing_though_it_has_a_name() {
    let reg = modules::registry();
    let (mut peer, tall) = workshop(&reg);
    assert!(propose(&peer, tall, &reg).brings_nothing(&reg));
    on(&mut peer, tall, |peer| {
        peer.commit(&reg, depth(12.0));
    });
    let written = propose(&peer, tall, &reg).brings(&reg);
    assert_eq!(written.len(), 1, "the depth");
}

#[test]
fn a_merge_without_a_choice_leaves_one_item_and_one_with_a_choice_none() {
    let reg = modules::registry();
    for choice in [None, Some(8.0), Some(12.0)] {
        let (mut peer, tall) = edited(&reg);
        let mut proposal = propose(&peer, tall, &reg);
        if let Some(value) = choice {
            let item = only_item(&proposal);
            proposal.choose(&reg, &item, Some(json!(value))).unwrap();
        }
        let before = peer.project.log().len();
        let merged = proposal.accept(&mut peer.project, &reg).unwrap();
        assert_eq!(merged.settled, usize::from(choice.is_some()));
        assert_eq!(
            peer.project.log().len() - before,
            1 + usize::from(choice.is_some())
        );

        let bytes = peer.project.to_bytes(&reg).unwrap();
        let loaded = Project::from_bytes(&bytes, &reg).unwrap();
        let items = loaded.review_items(&reg, BranchId::main()).unwrap();
        assert_eq!(items.len(), usize::from(choice.is_none()));
        assert_eq!(
            shown(&loaded, &peer, &reg),
            (choice.unwrap_or(12.0), named(&["shelf", "top"]))
        );
        assert_eq!(
            shown(proposal.result(), &peer, &reg),
            shown(&loaded, &peer, &reg)
        );
    }
}

#[test]
fn the_source_stays_as_the_review_showed_it() {
    let reg = modules::registry();
    let (mut peer, tall) = edited(&reg);
    let proposal = propose(&peer, tall, &reg);
    on(&mut peer, tall, |peer| {
        peer.commit(&reg, set("late", "1"));
    });
    assert!(proposal.is_current(&peer.project, &reg));
    proposal.accept(&mut peer.project, &reg).unwrap();
    assert_eq!(
        shown(&peer.project, &peer, &reg).1,
        named(&["shelf", "top"])
    );

    let next = propose(&peer, tall, &reg);
    assert!(!next.brings_nothing(&reg));
    assert_eq!(
        shown(next.result(), &peer, &reg).1,
        named(&["late", "shelf", "top"])
    );
    next.accept(&mut peer.project, &reg).unwrap();
    assert!(propose(&peer, tall, &reg).brings_nothing(&reg));
}

#[test]
fn a_renamed_branch_leaves_the_proposal_as_it_is() {
    let reg = modules::registry();
    let (mut peer, tall) = edited(&reg);
    let proposal = propose(&peer, tall, &reg);
    peer.project.rename_branch(tall, "High", &reg).unwrap();
    assert!(proposal.is_current(&peer.project, &reg));
    proposal.accept(&mut peer.project, &reg).unwrap();

    let proposal = propose(&peer, tall, &reg);
    peer.project.rename_branch(tall, "Tall", &reg).unwrap();
    peer.commit(&reg, set("rail", "1"));
    assert!(!proposal.is_current(&peer.project, &reg));
}

#[test]
fn an_edit_of_the_open_branch_waits_for_another_look_at_the_result() {
    let reg = modules::registry();
    let (mut peer, tall) = edited(&reg);
    let mut proposal = propose(&peer, tall, &reg);
    let item = only_item(&proposal);
    proposal.choose(&reg, &item, Some(json!(8.0))).unwrap();
    peer.commit(&reg, set("rail", "1"));
    on(&mut peer, tall, |peer| {
        peer.commit(&reg, set("late", "1"));
    });
    let written = peer.project.log().len();
    assert_eq!(
        proposal.accept(&mut peer.project, &reg),
        Err(AcceptMergeError::Moved)
    );
    assert_eq!(peer.project.log().len(), written);

    assert_eq!(proposal.refresh(&peer.project, &reg).unwrap(), []);
    assert_eq!(
        shown(proposal.result(), &peer, &reg),
        (8.0, named(&["rail", "shelf", "top"]))
    );
    // A new depth on Main competes with Tall's instead, so the choice no longer fits.
    peer.commit(&reg, depth(9.0));
    let dropped = proposal.refresh(&peer.project, &reg).unwrap();
    assert_eq!(dropped.len(), 1);
    let item = only_item(&proposal);
    assert!(item.alternatives.iter().any(|(_, v)| *v == json!(9.0)));
    assert_eq!(proposal.left().count(), 1);
    proposal.accept(&mut peer.project, &reg).unwrap();
}

#[test]
fn an_undo_of_the_merge_keeps_the_choice() {
    let reg = modules::registry();
    let (mut peer, tall) = edited(&reg);
    let mut proposal = propose(&peer, tall, &reg);
    let item = only_item(&proposal);
    proposal.choose(&reg, &item, Some(json!(12.0))).unwrap();
    proposal.accept(&mut peer.project, &reg).unwrap();

    peer.project.undo();
    assert_eq!(shown(&peer.project, &peer, &reg), (12.0, named(&["shelf"])));
    assert_eq!(peer.items(&reg), []);
    let part = peer.part;
    peer.project.undo_in(part);
    assert_eq!(depth_of(&peer, &reg), 8.0);
    peer.project.redo();
    assert_eq!(
        shown(&peer.project, &peer, &reg),
        (12.0, named(&["shelf", "top"]))
    );
    assert_eq!(peer.items(&reg).len(), 1);
    peer.project.redo_in(part);
    assert_eq!(peer.items(&reg), []);
}

#[test]
fn a_left_item_stays_until_a_choice_settles_it() {
    let reg = modules::registry();
    let (mut peer, tall) = edited(&reg);
    propose(&peer, tall, &reg)
        .accept(&mut peer.project, &reg)
        .unwrap();

    peer.commit(&reg, depth(76.0));
    let item = peer.items(&reg).remove(0);
    assert_eq!(item.current, Some(json!(76.0)));
    let values: Vec<&Value> = item.alternatives.iter().map(|(_, v)| v).collect();
    assert_eq!(values, [&json!(8.0), &json!(12.0)]);

    peer.project.choose(&reg, &item, &json!(8.0)).unwrap();
    assert_eq!((peer.items(&reg), depth_of(&peer, &reg)), (vec![], 8.0));
    let part = peer.part;
    peer.project.undo_in(part);
    assert_eq!(peer.items(&reg), [item]);
    assert_eq!(depth_of(&peer, &reg), 76.0);
    peer.project.redo_in(part);
    assert_eq!(peer.items(&reg), []);
}

#[test]
fn an_item_goes_with_a_competing_change_and_comes_back_on_redo() {
    let reg = modules::registry();
    let mut alex = bracket(&reg);
    let mut robin = alex.fork(2);
    alex.commit(&reg, depth(8.0));
    robin.commit(&reg, depth(12.0));
    peers::sync(&mut [&mut alex, &mut robin], &reg);
    let items = alex.items(&reg);
    assert_eq!(items.len(), 1);

    let part = robin.part;
    robin.project.undo_in(part);
    peers::sync(&mut [&mut alex, &mut robin], &reg);
    assert_eq!(alex.items(&reg), []);
    robin.project.redo_in(part);
    peers::sync(&mut [&mut alex, &mut robin], &reg);
    assert_eq!(alex.items(&reg), items);
}

/// The items after `main` on Main and `on_tall` on Tall, each written as one entry.
fn items_of(
    main: Vec<ModelingTransaction>,
    on_tall: Vec<ModelingTransaction>,
) -> Vec<(Value, Option<Value>)> {
    let reg = modules::registry();
    let (mut peer, tall) = workshop(&reg);
    commit_all(&mut peer, &reg, main);
    on(&mut peer, tall, |peer| {
        commit_all(peer, &reg, on_tall);
    });
    let proposal = propose(&peer, tall, &reg);
    let items = proposal.items().iter();
    items
        .map(|i| (i.target.clone(), i.current.clone()))
        .collect()
}

#[test]
fn a_number_is_one_field_however_it_was_typed() {
    assert_eq!(items_of(vec![depth(8.0)], vec![depth(8.0)]), []);
    let width = json!({ "text": "w / 2", "units": Units::default() });
    let typed_and_plain = [
        (vec![depth(5.0)], vec![typed(Some("w / 2"))], &width),
        (vec![typed(Some("w / 2"))], vec![depth(5.0)], &width),
        (
            vec![typed(Some("w / 2"))],
            vec![depth(5.0), typed(None)],
            &json!(5.0),
        ),
    ];
    for (main, on_tall, now) in typed_and_plain {
        let items = items_of(main, on_tall);
        assert_eq!(items, [(depth_field(), Some(now.clone()))]);
    }
    assert_eq!(
        items_of(vec![typed(Some("w / 2"))], vec![typed(Some("w/2"))]).len(),
        1
    );
}

#[test]
fn a_depth_and_its_kind_are_two_fields() {
    let kind = extent_field();
    let fields = |main, on_tall| -> Vec<Value> {
        let items = items_of(vec![main], vec![on_tall]);
        items.into_iter().map(|(target, _)| target).collect()
    };
    let symmetric = |depth| extent(ExtrudeExtent::Symmetric { depth });
    assert_eq!(fields(depth(8.0), depth(12.0)), [depth_field()]);
    assert_eq!(
        fields(depth(8.0), symmetric(8.0)),
        std::slice::from_ref(&kind)
    );
    let mut both = fields(depth(8.0), symmetric(12.0));
    both.sort_by_key(ToString::to_string);
    assert_eq!(both, [kind.clone(), depth_field()]);
    // Through all has no depth to choose.
    assert_eq!(
        fields(depth(8.0), extent(ExtrudeExtent::ThroughAll)),
        [kind]
    );
}

#[test]
fn a_chosen_number_takes_the_place_of_an_expression() {
    let reg = modules::registry();
    let (mut peer, tall) = workshop(&reg);
    peer.commit(&reg, typed(Some("w / 2")));
    on(&mut peer, tall, |peer| {
        peer.commit(&reg, depth(7.25));
    });
    let mut proposal = propose(&peer, tall, &reg);
    let item = only_item(&proposal);
    for (_, value) in item.alternatives.clone() {
        proposal.choose(&reg, &item, Some(value.clone())).unwrap();
        let expected = if value.is_number() { 7.25 } else { 5.0 };
        assert_eq!(shown(proposal.result(), &peer, &reg).0, expected);
        let open = proposal.result().review_items(&reg, BranchId::main());
        assert_eq!(open.unwrap(), []);
    }
    assert_eq!(
        proposal.choose(&reg, &item, Some(json!("not a number"))),
        Err(ChooseError::Value)
    );
}

/// The item of `proposal` for the field `target`, `None` when it lists none.
fn listed(proposal: &MergeProposal, target: &Value) -> Option<ReviewItem> {
    let mut items = proposal.items().iter();
    items.find(|item| item.target == *target).cloned()
}

fn targets(proposal: &MergeProposal) -> Vec<&Value> {
    proposal.items().iter().map(|item| &item.target).collect()
}

/// The value the change of one of its inputs that `is` finds stores.
fn input(item: &ReviewItem, is: impl Fn(&Value) -> bool) -> Value {
    let mut values = item.alternatives.iter().map(|(_, value)| value);
    values.find(|value| is(value)).unwrap().clone()
}

/// The extent of the bracket after the merge of a proposal, with its open items.
fn merged(peer: &mut Peer, proposal: &MergeProposal, reg: &ModuleRegistry) -> ExtrudeExtent {
    let left: Vec<ReviewItem> = proposal.left().cloned().collect();
    let chosen = proposal.items().len() - left.len();
    let merged = proposal.accept(&mut peer.project, reg).unwrap();
    assert_eq!(merged.settled, chosen);
    assert_eq!(peer.items(reg), left);
    peers::extent_of(peer, reg)
}

/// Main makes the extent symmetric, 20 mm deep. Tall makes it 30 mm deep, then through all.
fn deep_or_through(reg: &ModuleRegistry) -> (Peer, BranchId) {
    let (mut peer, tall) = workshop(reg);
    peer.commit(reg, extent(ExtrudeExtent::Symmetric { depth: 20.0 }));
    on(&mut peer, tall, |peer| {
        peer.commit(reg, depth(30.0));
        peer.commit(reg, extent(ExtrudeExtent::ThroughAll));
    });
    (peer, tall)
}

fn is_symmetric(value: &Value) -> bool {
    value.to_string().contains("Symmetric")
}

#[test]
fn a_choice_lists_the_item_it_opens() {
    let reg = modules::registry();
    let (mut peer, tall) = deep_or_through(&reg);
    let mut proposal = propose(&peer, tall, &reg);
    let kind = only_item(&proposal);
    assert_eq!(kind.target, extent_field());
    let symmetric = input(&kind, is_symmetric);

    let choice = Some(symmetric.clone());
    assert_eq!(proposal.choose(&reg, &kind, choice).unwrap(), []);
    assert_eq!(targets(&proposal), [&extent_field(), &depth_field()]);
    let left: Vec<&Value> = proposal.left().map(|item| &item.target).collect();
    assert_eq!(left, [&depth_field()]);

    let deep = listed(&proposal, &depth_field()).unwrap();
    proposal.choose(&reg, &deep, Some(json!(30.0))).unwrap();
    // Choosing the first again keeps the choice it opened.
    let again = proposal.choose(&reg, &kind, Some(symmetric));
    assert_eq!(again.unwrap(), []);
    assert_eq!(proposal.chosen(&deep), Some(&json!(30.0)));
    assert_eq!(proposal.left().count(), 0);

    let extent = merged(&mut peer, &proposal, &reg);
    assert_eq!(extent, ExtrudeExtent::Symmetric { depth: 30.0 });
}

#[test]
fn a_choice_taken_back_gives_back_the_one_it_opened() {
    let reg = modules::registry();
    let (mut peer, tall) = deep_or_through(&reg);
    let mut proposal = propose(&peer, tall, &reg);
    let kind = only_item(&proposal);
    let symmetric = input(&kind, is_symmetric);
    proposal.choose(&reg, &kind, Some(symmetric)).unwrap();
    let deep = listed(&proposal, &depth_field()).unwrap();
    proposal.choose(&reg, &deep, Some(json!(30.0))).unwrap();

    let given_back = proposal.choose(&reg, &kind, None).unwrap();
    assert_eq!(given_back, std::slice::from_ref(&deep));
    assert_eq!(targets(&proposal), [&extent_field()]);
    assert_eq!(proposal.left().count(), 1);
    assert_eq!(
        proposal.choose(&reg, &deep, Some(json!(30.0))),
        Err(ChooseError::Stale)
    );
    let extent = merged(&mut peer, &proposal, &reg);
    assert_eq!(extent, ExtrudeExtent::ThroughAll);
}

#[test]
fn a_choice_that_takes_a_field_away_leaves_it_not_open() {
    let reg = modules::registry();
    let edited = || {
        let (mut peer, tall) = workshop(&reg);
        peer.commit(&reg, depth(8.0));
        peer.commit(&reg, extent(ExtrudeExtent::ThroughAll));
        on(&mut peer, tall, |peer| {
            peer.commit(&reg, extent(ExtrudeExtent::Symmetric { depth: 12.0 }));
        });
        let proposal = propose(&peer, tall, &reg);
        assert_eq!(targets(&proposal), [&extent_field(), &depth_field()]);
        (peer, proposal)
    };
    let through = |item: &ReviewItem| input(item, |value| !is_symmetric(value));

    let (mut peer, mut proposal) = edited();
    let kind = listed(&proposal, &extent_field()).unwrap();
    proposal.choose(&reg, &kind, Some(through(&kind))).unwrap();
    assert_eq!(targets(&proposal), [&extent_field()]);
    assert_eq!(proposal.left().count(), 0);
    let extent = merged(&mut peer, &proposal, &reg);
    assert_eq!(extent, ExtrudeExtent::ThroughAll);

    // A depth chosen before stays chosen.
    let (mut peer, mut proposal) = edited();
    let deep = listed(&proposal, &depth_field()).unwrap();
    proposal.choose(&reg, &deep, Some(json!(8.0))).unwrap();
    let kind = listed(&proposal, &extent_field()).unwrap();
    proposal.choose(&reg, &kind, Some(through(&kind))).unwrap();
    assert_eq!(proposal.chosen(&deep), Some(&json!(8.0)));
    assert_eq!(proposal.left().count(), 0);
    let extent = merged(&mut peer, &proposal, &reg);
    assert_eq!(extent, ExtrudeExtent::ThroughAll);
}

#[test]
fn a_choice_that_can_not_be_written_tells_why() {
    let reg = modules::registry();
    let (mut peer, tall) = edited(&reg);
    let mut proposal = propose(&peer, tall, &reg);
    let item = only_item(&proposal);
    proposal.choose(&reg, &item, Some(json!(8.0))).unwrap();
    let wrong = proposal.choose(&reg, &item, Some(json!("not a number")));
    assert_eq!(wrong, Err(ChooseError::Value));
    // The choice before it stays.
    assert_eq!(proposal.chosen(&item), Some(&json!(8.0)));

    propose(&peer, tall, &reg)
        .accept(&mut peer.project, &reg)
        .unwrap();
    let item = peer.items(&reg).remove(0);
    peer.project.set_access(Access::View);
    assert_eq!(
        peer.project.choose(&reg, &item, &json!(8.0)),
        Err(ChooseError::Refused(WriteRefusal::ViewOnly))
    );
}
