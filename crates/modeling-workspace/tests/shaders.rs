//! Every shader module the viewport builds parses and validates without a GPU.
//!
//! wgpu panics on an invalid module by default, so an error in a glued source that only one
//! renderer compiles would end the app the first time that renderer starts.
//!
//! This checks each module alone, as naga validates it when wgpu creates it. It does not see
//! errors that only creating a pipeline finds, such as an entry point a pipeline names that the
//! module lacks, or a binding the shared pipeline layout does not have. It does not translate
//! the modules to MSL, HLSL, SPIR-V or the GLSL of WebGL 2, and on WebGPU the browser compiles
//! the WGSL itself, without naga.

use iced::wgpu::{
    self,
    naga::{
        front::wgsl,
        valid::{Capabilities, ValidationFlags, Validator},
    },
    wgc::device::create_validator,
};
use modeling_workspace::viewport::{shaders, traced_shaders, RAY_QUERY_SHADER};

fn validate(label: &str, source: &str, mut validator: Validator) {
    let module = wgsl::parse_str(source)
        .unwrap_or_else(|error| panic!("{label}: {}", error.emit_to_string(source)));
    validator
        .validate(&module)
        .unwrap_or_else(|error| panic!("{label}: {}", error.emit_to_string(source)));
}

// iced requests no features.
fn wgpu_validator(downlevel: wgpu::DownlevelFlags) -> Validator {
    create_validator(wgpu::Features::empty(), downlevel, ValidationFlags::all())
}

#[test]
fn every_module_validates_on_a_device_without_downlevel_capabilities() {
    let modules = shaders();
    assert!(modules.iter().any(|(label, _)| *label == "faces"));
    for (label, source) in modules {
        // WebGL 2 and some Vulkan drivers lack half packing, sample shading and cube arrays.
        validate(label, source, wgpu_validator(wgpu::DownlevelFlags::empty()));
    }
}

#[test]
fn every_traced_module_validates_on_a_device_the_tracer_supports() {
    let modules = traced_shaders();
    assert!(modules
        .iter()
        .any(|(label, _)| *label == "primary visibility"));
    for (label, source) in modules {
        // The support check of the tracer requires half packing.
        let downlevel = wgpu::DownlevelFlags::SHADER_F16_IN_F32;
        validate(label, source, wgpu_validator(downlevel));
    }
}

#[test]
fn the_metal_ray_query_module_validates_as_the_metal_backend_validates_it() {
    // Same validator as `Shader::compile` in `rendering/tracer/metal/shader.rs`.
    let validator = Validator::new(
        ValidationFlags::all(),
        Capabilities::default() | Capabilities::RAY_QUERY | Capabilities::SHADER_FLOAT16_IN_FLOAT32,
    );
    validate("Metal ray tracing", RAY_QUERY_SHADER, validator);
}
