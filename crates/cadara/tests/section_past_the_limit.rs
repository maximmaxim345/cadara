//! A Section on a face whose name nests too deeply to be shared is not saved, and the user is told.

use modeling_module::persistent_user_data::UserChange;
use modeling_module::section_view::{SectionChange, SectionPlane, SectionView};
use modeling_module::topo::name::{CapSide, NameTag, SubshapeKind, TopoName};
use modeling_module::ModelingModule;
use project::{ChangeBuilder, Project};
use std::sync::Arc;
use uuid::Uuid;
use workspace::{Context, DialogPlace, Layout, Request};

const LAYOUT: Layout = Layout {
    window: iced::Size::new(1440.0, 900.0),
    safe_area: iced::Padding::ZERO,
    top: 0.0,
    panels_shown: false,
    column: None,
    drawer: None,
    dialog: DialogPlace::Float {
        at: iced::Point::ORIGIN,
        width: 300.0,
    },
    chip: None,
    under_chip: 0.0,
    bottom: 0.0,
    cube: 0.0,
    card: None,
    bar: iced::Size::ZERO,
    bar_beside_sheet: iced::Size::ZERO,
    strip: 0.0,
    bar_between: false,
    bar_between_beside_sheet: false,
    strip_between: false,
    opened_card: None,
};

/// The end face of `levels` Extrudes, each made from the one before.
fn tower(levels: u128) -> TopoName {
    let name = |step, parents| TopoName {
        step: Uuid::from_u128(step),
        kind: SubshapeKind::Face,
        tag: NameTag::FaceExtrudeCap { side: CapSide::End },
        parents,
    };
    (1..=levels).fold(name(0, vec![]), |below, step| name(step, vec![below]))
}

#[test]
fn a_refused_section_shows_why_and_a_later_one_saves() {
    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let part = view.create_document::<ModelingModule>(&mut cb, "/Tower".try_into().unwrap());
    let (document, data) = (part.id, part.primary);
    project.apply_changes(cb, &reg).unwrap();
    let mut view = Arc::new(project.create_view(&reg).unwrap());
    let mut viewport = viewport::Viewport::new(Arc::clone(&view));

    let mut save = |levels| {
        let mut requests = Vec::new();
        let mut cb = ChangeBuilder::from(&*view);
        let section = SectionView {
            id: Uuid::from_u128(8),
            name: "Section 1".into(),
            plane: SectionPlane::Face(tower(levels)),
            offset: 0.0,
            eye: [0.0; 3],
            flip: false,
            shown: true,
        };
        view.open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .apply_persistent_user(UserChange::Section(SectionChange::Set(section)), &mut cb);
        let mut cx = Context {
            path: std::path::Path::new("/Personal/Tower"),
            document,
            data,
            project: &mut project,
            view: &mut view,
            reg: &reg,
            viewport: &mut viewport,
            shared: &mut (),
            thumbnails: &std::collections::HashMap::new(),
            loading: false,
            shown: true,
            layout: LAYOUT,
            in_place: None,
            requests: &mut requests,
            read_only: None,
            export_stamp: None,
        };
        cx.commit_user_state(cb);
        let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
        (requests, part.persistent_user.sections.len())
    };
    let too_many = "This part is built on its own faces too many times in a row. Start from a plane or an earlier face instead.";
    assert_eq!(save(1001), (vec![Request::FileError(too_many.into())], 0));
    assert_eq!(save(1000), (vec![], 1));
}
