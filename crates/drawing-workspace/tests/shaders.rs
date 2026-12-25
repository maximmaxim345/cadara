//! The shader module of the sheet parses and validates without a GPU, as wgpu validates it on a
//! device without any optional feature.

use drawing_workspace::sheet_view::shaders;
use iced::wgpu::{
    self,
    naga::{front::wgsl, valid::ValidationFlags},
    wgc::device::create_validator,
};

#[test]
fn every_module_validates_on_a_device_without_downlevel_capabilities() {
    for (label, source) in shaders() {
        let module = wgsl::parse_str(source)
            .unwrap_or_else(|error| panic!("{label}: {}", error.emit_to_string(source)));
        create_validator(
            wgpu::Features::empty(),
            wgpu::DownlevelFlags::empty(),
            ValidationFlags::all(),
        )
        .validate(&module)
        .unwrap_or_else(|error| panic!("{label}: {}", error.emit_to_string(source)));
    }
}
