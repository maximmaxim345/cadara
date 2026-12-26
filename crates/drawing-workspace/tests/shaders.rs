//! The shader module of the sheet parses and validates without a GPU, as wgpu validates it on a
//! device without any optional feature.

use drawing_workspace::sheet_view::{shaders, LAYER_SIZE};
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

#[test]
fn a_layer_is_as_large_as_the_shader_reads_it() {
    for (label, source) in shaders() {
        let module = wgsl::parse_str(source).expect("checked above");
        let mut layers = (module.global_variables.iter())
            .map(|(_, layer)| module.types[layer.ty].inner.size(module.to_ctx()));
        assert_eq!(
            layers.next().map(|size| size as usize),
            Some(LAYER_SIZE),
            "{label}"
        );
        assert_eq!(layers.next(), None, "{label} reads nothing else");
    }
}

/// A browser without `WebGPU` gets the shader in the language of `WebGL` 2, as wgpu writes it.
#[cfg(target_os = "linux")]
#[test]
fn every_entry_point_can_be_written_for_web_gl() {
    use wgpu::naga::{
        back::glsl,
        proc::BoundsCheckPolicies,
        valid::{Capabilities, Validator},
        ShaderStage,
    };
    for (label, source) in shaders() {
        let module = wgsl::parse_str(source).expect("checked above");
        let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .expect("checked above");
        let options = glsl::Options {
            version: glsl::Version::Embedded {
                version: 300,
                is_webgl: true,
            },
            ..glsl::Options::default()
        };
        for (shader_stage, name) in [
            (ShaderStage::Vertex, "vs_stroke"),
            (ShaderStage::Fragment, "fs_stroke"),
        ] {
            let pipeline = glsl::PipelineOptions {
                shader_stage,
                entry_point: name.into(),
                multiview: None,
            };
            let mut written = String::new();
            let policies = BoundsCheckPolicies::default();
            glsl::Writer::new(&mut written, &module, &info, &options, &pipeline, policies)
                .and_then(|mut writer| writer.write())
                .unwrap_or_else(|error| panic!("{label} {name}: {error}"));
            assert!(written.starts_with("#version 300 es"), "{written}");
        }
    }
}
