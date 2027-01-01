//! Bodies draw in the color of their material or file, by the rule the viewport asks too.
use super::{common, render, render_of, render_size, Fixture, ModelCache};
use assembly_module::{
    assembly::{AssemblyTransaction, InlinePart},
    AssemblyModule,
};
use image::RgbaImage;
use materials::{linear_from_srgb_hex, plan_add, plan_edit, Look, Material, MaterialChange};
use modeling_module::{
    body::BodyId,
    expression::LengthUnit,
    operation::{extrude::ExtrudeMode, import::read_ahead},
    persistent_data::{ModelingTransaction, SetBodyMaterial},
};
use occara::step::ReadWatch;
use project::{Attachment, BranchId, ChangeBuilder, DataId, DocumentId, FolderPath, UserId};
use serde_json::{json, Value};
use std::{path::Path, sync::Arc};
use uuid::Uuid;
use workspace_kit::ui::thumbnail::{material_base, BASE};

#[path = "../../../occara/tests/common/styled.rs"]
mod styled;

const BRASS: [u8; 3] = [0xC9, 0xA2, 0x4B];
const GLASS: [u8; 3] = [0xDC, 0xE8, 0xEA];
const BLACK: [u8; 3] = [0; 3];

fn linear([r, g, b]: [u8; 3]) -> [f64; 3] {
    linear_from_srgb_hex(&format!("{r:02X}{g:02X}{b:02X}")).unwrap()
}

/// Gives the body of `step` a new material of the color `srgb`.
fn paint(f: &mut Fixture, part: DataId, step: u128, srgb: [u8; 3]) -> Uuid {
    let id = Uuid::new_v4();
    let material = Material {
        id,
        name: format!("{srgb:?} {step}"),
        density: None,
        look: Look {
            base_color: linear(srgb),
            ..Look::default()
        },
        deleted: false,
    };
    f.library(|view, library, cb| plan_add(view, library, material, cb).unwrap());
    let model = ModelCache::new(modules::kinds()).built(&f.view(), part);
    let model = model.unwrap();
    let mut bodies = model.shape_bodies().iter().map(|body| &body.id);
    let id_of = |body: &&BodyId| body.step == Uuid::from_u128(step);
    let body = bodies.find(id_of).unwrap().clone();
    let material = Some(id);
    f.modeling(
        part,
        ModelingTransaction::SetBodyMaterial(SetBodyMaterial { id: body, material }),
    );
    id
}

/// A face of the color `base` looked at from above.
fn from_above(base: [f32; 3]) -> [u8; 4] {
    let shade = 0.4 + 0.6 / (0.4f32 * 0.4 + 0.8 * 0.8 + 1.).sqrt();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let [r, g, b] = base.map(|channel| (channel * shade).round() as u8);
    [r, g, b, 255]
}

fn at(image: &RgbaImage, x: u32) -> [u8; 4] {
    image.get_pixel(x, 100).0
}

/// A Part with a brass cube from X = 0 to 1 and a black one from 2 to 3.
fn two_bodies(f: &mut Fixture) -> (DocumentId, DataId) {
    let (doc, data) = f.part(0.);
    f.bar(data, [2., 3.], 3, ExtrudeMode::NewBody);
    paint(f, data, 2, BRASS);
    paint(f, data, 4, BLACK);
    (doc, data)
}

#[test]
fn each_body_of_a_part_has_the_color_of_its_material() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    f.bar(data, [2., 3.], 3, ExtrudeMode::NewBody);
    let crop = json!({"center_mm":[1.5,0.5,0],"width_mm":4});
    let draw = |f: &Fixture, more: Value| {
        let mut options = json!({"crop":crop});
        options
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        render(f, doc, options).unwrap().1
    };
    let highlight = json!({"focus":{"mode":"highlight","body_step":Uuid::from_u128(4)}});
    let (plain, marked) = (draw(&f, json!({})), draw(&f, highlight.clone()));
    assert_eq!([at(&plain, 50), at(&plain, 150)], [from_above(BASE); 2]);

    paint(&mut f, data, 2, BRASS);
    let one = draw(&f, json!({}));
    let brass = from_above(material_base(BRASS));
    assert_eq!([at(&one, 50), at(&one, 150)], [brass, from_above(BASE)]);
    paint(&mut f, data, 4, BLACK);
    let both = draw(&f, json!({}));
    let black = from_above(material_base(BLACK));
    assert_eq!([at(&both, 50), at(&both, 150)], [brass, black]);
    assert!(black[0] > 40, "its faces can be told apart");

    let isolate = json!({"focus":{"mode":"isolate","body_step":Uuid::from_u128(4)}});
    let alone = draw(&f, isolate);
    assert_eq!([at(&alone, 50)[3], at(&alone, 150)[0]], [0, black[0]]);
    // Orange next to brass would not stand out, so a highlight is alone in having a color.
    assert!(draw(&f, highlight) == marked);

    // The caps of a cut keep the two apart too, with lines darker than their fill.
    let cut = json!({"section":{"normal":[0,0,1],"offset_mm":0.5}});
    let cut = draw(&f, cut);
    for (from, warm) in [(30, true), (130, false)] {
        let caps: Vec<_> = (from..from + 40).map(|x| at(&cut, x)).collect();
        assert!(caps.iter().all(|cap| (cap[0] > cap[2] + 10) == warm));
        assert!(caps.iter().any(|cap| cap[0] > 150) && caps.iter().any(|cap| cap[0] < 90));
    }
}

#[test]
fn the_overview_has_the_same_colors() {
    let mut f = Fixture::new();
    let (doc, _) = two_bodies(&mut f);
    let overview = render_of(
        &mut f.project().fork_replica(UserId::new()),
        "inspect",
        json!({"document":doc,"section":"image"}),
    );
    let (_, image) = overview.unwrap();
    for srgb in [BRASS, BLACK] {
        let top = from_above(material_base(srgb));
        assert!(image.pixels().any(|pixel| pixel.0 == top), "{srgb:?}");
    }
}

#[test]
fn placements_keep_the_colors_of_their_bodies_also_apart() {
    let mut f = Fixture::new();
    let (_, two) = two_bodies(&mut f);
    let (_, single) = f.part(0.);
    let (_, bare) = f.part(0.);
    paint(&mut f, single, 2, GLASS);
    let nested = f.assembly();
    f.place(nested, 1, bare, 0.);
    f.place(nested, 2, two, 2.);
    let (doc, root) = f.document::<AssemblyModule>();
    f.place(root, 3, nested, 0.);
    f.place(root, 4, single, 6.);
    f.place(root, 5, nested, 8.);
    let explosion = Uuid::from_u128(9);
    f.change(root, common::pulled_apart(explosion, 4, [0., 0., 3.]));
    let colors = [BASE, material_base(BRASS), material_base(BLACK)].map(from_above);
    for explosion in [None, Some(explosion)] {
        let mut options = json!({"crop":{"center_mm":[7,0.5,0],"width_mm":14}});
        if let Some(id) = explosion {
            options["explosion"] = json!(id);
        }
        let (_, image) = render_size(&f, doc, options, 1400, 200).unwrap();
        for first in [0, 800] {
            let seen = [50, 250, 450].map(|x| at(&image, first + x));
            assert_eq!(seen, colors);
        }
        assert_eq!(at(&image, 650), from_above(material_base(GLASS)));
    }
}

/// A picture of one part modeled in an Assembly has the colors of its bodies, not of its sibling.
#[test]
fn a_part_modeled_inside_has_the_colors_of_its_bodies() {
    let mut f = Fixture::new();
    let (doc, root) = f.document::<AssemblyModule>();
    let [painted, sibling] = [1, 2].map(|id| {
        let part = f.inline_part(doc);
        let name = "Inside".into();
        let inline = AssemblyTransaction::AddInlinePart(InlinePart { data: part, name });
        f.change(root, inline);
        f.place(root, id, part, 0.);
        part
    });
    f.bar(painted, [2., 3.], 3, ExtrudeMode::NewBody);
    paint(&mut f, painted, 2, BRASS);
    paint(&mut f, painted, 4, BLACK);
    paint(&mut f, sibling, 2, GLASS);
    let top = |srgb| from_above(material_base(srgb));
    let crop = json!({"center_mm":[1.5,0.5,0],"width_mm":4});
    for (part, seen) in [
        (painted, [top(BRASS), top(BLACK)]),
        (sibling, [top(GLASS), [0; 4]]),
    ] {
        let options = json!({"inline_part":part,"crop":crop});
        let (_, image) = render(&f, doc, options).unwrap();
        assert_eq!([at(&image, 50), at(&image, 150)], seen);
        let mut project = f.project().fork_replica(UserId::new());
        let args = json!({"document":doc,"section":"image","inline_part":part});
        let (_, image) = render_of(&mut project, "inspect", args).unwrap();
        for srgb in [BRASS, BLACK, GLASS] {
            let shows = image.pixels().any(|pixel| pixel.0 == top(srgb));
            assert_eq!(shows, seen.contains(&top(srgb)), "{srgb:?}");
        }
    }
}

#[test]
fn an_imported_file_gives_its_colors_until_a_body_has_a_material() {
    const PLATE: [u8; 3] = [0, 160, 80];
    const PIN: [u8; 3] = [30, 60, 220];
    const SECOND_PIN: [u8; 3] = [200, 30, 30];
    let bytes = include_bytes!("../../../occara/tests/data/bracket.step");
    let mut file = styled::Styled::new(bytes.to_vec());
    let solids = file.all("MANIFOLD_SOLID_BREP");
    let usages = file.all("NEXT_ASSEMBLY_USAGE_OCCURRENCE");
    file.color(&solids[0], PLATE);
    file.color(&solids[1], PIN);
    file.color_placed(&usages[2], &solids[1], SECOND_PIN);
    let file = Arc::new(Attachment::new(file.text.into_bytes()));
    let outline = read_ahead(&file, &ReadWatch::new()).unwrap().unwrap();
    let mut f = Fixture::new();
    let mut doc = None;
    f.library(|view, _, cb| {
        let (folder, name) = (FolderPath::Root, Path::new("bracket.step"));
        let unit = LengthUnit::Millimeter;
        doc =
            model_io::step_import::add_assembly(view, cb, &folder, name, file, &outline, unit).ok();
    });
    let options = json!({"view":"isometric"});
    let (_, image) = render(&f, doc.unwrap().0, options).unwrap();
    for srgb in [PLATE, PIN, SECOND_PIN] {
        // Whatever way a face looks, its channels keep their ratio.
        let base = material_base(srgb);
        let is_of = |pixel: &image::Rgba<u8>| {
            let shade = f32::from(*pixel.0[..3].iter().max().unwrap())
                / base.into_iter().fold(0., f32::max);
            let off = |(channel, base): (&u8, f32)| f32::from(*channel) - base * shade;
            pixel[3] == 255
                && shade > 0.39
                && pixel.0.iter().zip(base).all(|pair| off(pair).abs() < 1.5)
        };
        assert!(
            image.pixels().filter(|pixel| is_of(pixel)).count() > 20,
            "{srgb:?}"
        );
    }
}

#[test]
fn a_step_shows_on_a_black_body_as_a_lighter_line() {
    for (srgb, lighter) in [(BLACK, true), (GLASS, false)] {
        let mut f = Fixture::new();
        let (_, part) = f.part(0.);
        paint(&mut f, part, 2, srgb);
        let (doc, root) = f.document::<AssemblyModule>();
        f.place(root, 1, part, 0.);
        let mut upper = common::instance(2, part, 0.5);
        upper.placement.translation[2] = 1.;
        f.change(root, AssemblyTransaction::AddInstance(upper));
        let options = json!({"crop":{"center_mm":[0.5,0.5,0],"width_mm":0.9}});
        let (_, image) = render(&f, doc, options).unwrap();
        let face = from_above(material_base(srgb))[0];
        let row: Vec<u8> = (5..195).map(|x| at(&image, x)[0]).collect();
        let far = |channel: &&u8| channel.abs_diff(face) > 25;
        let lines: Vec<_> = row.iter().filter(far).collect();
        assert!(row.len() > 10 * lines.len(), "the face has its color");
        assert!(!lines.is_empty() && lines.iter().all(|line| (**line > face) == lighter));
    }
}

/// What another branch gives the same material never shows.
#[test]
fn colors_come_from_the_branch_of_the_picture() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    let material = paint(&mut f, data, 2, BRASS);
    let reg = modules::registry();
    let mut project = f.project().fork_replica(UserId::new());
    let main = project.current_branch();
    let own = BranchId::new();
    project.create_branch(own, "Own", &reg).unwrap();
    for (branch, srgb) in [(own, BRASS), (main, BRASS), (main, GLASS), (own, BRASS)] {
        project.switch_branch(branch);
        if srgb == GLASS {
            let view = project.create_view(&reg).unwrap();
            let mut cb = ChangeBuilder::from(&view);
            let color = MaterialChange::SetBaseColor(linear(GLASS));
            let library = materials::library_id(&project);
            plan_edit(&view, library, material, color, &mut cb).unwrap();
            project.apply_changes(cb, &reg).unwrap();
        }
        let args = json!({"document":doc,"view":"top","width_px":200,"height_px":200});
        let (_, image) = render_of(&mut project, "render", args).unwrap();
        assert_eq!(at(&image, 100), from_above(material_base(srgb)));
    }
}
