use modeling_module::operation::sketch::Plane;
use modeling_module::persistent_data::PersistentData;
use modeling_module::section_view::SectionPlane;

mod common;
use common::cube;

#[test]
fn a_section_plane_centers_on_the_model_along_its_normal() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let model = pd.build();
    let offset = SectionPlane::World(Plane::XY)
        .center_offset(&model)
        .expect("the cube has bounds");
    assert!((offset - 0.5).abs() < 1e-3, "offset {offset}");
}
