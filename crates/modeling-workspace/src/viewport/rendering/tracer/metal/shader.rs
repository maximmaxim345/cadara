use iced::wgpu::naga::{
    back::msl,
    front::wgsl,
    proc::{BoundsCheckPolicies, BoundsCheckPolicy},
    valid::{Capabilities, ValidationFlags, Validator},
    ShaderStage,
};

pub(super) const SIZES: u8 = 6;

#[derive(Debug)]
pub(super) struct Shader {
    pub pipeline: metal::ComputePipelineState,
    pub textures: usize,
    pub minimum_bytes: [usize; 5],
    /// Naga passes storage buffer lengths to Metal in declaration order.
    pub storage: Vec<usize>,
}

impl Shader {
    pub fn compile(device: &metal::DeviceRef, source: &str) -> Result<Self, String> {
        let module = wgsl::parse_str(source).map_err(|error| error.emit_to_string(source))?;
        let info = Validator::new(
            ValidationFlags::all(),
            Capabilities::default()
                | Capabilities::RAY_QUERY
                | Capabilities::SHADER_FLOAT16_IN_FLOAT32,
        )
        .validate(&module)
        .map_err(|error| error.emit_to_string(source))?;
        if !module.entry_points.iter().any(|entry| {
            entry.name == "trace"
                && entry.stage == ShaderStage::Compute
                && entry.workgroup_size == [8, 8, 1]
        }) {
            return Err("Expected a trace compute shader with 8 by 8 workgroups.".to_owned());
        }
        let mut resources = msl::EntryPointResources {
            sizes_buffer: Some(SIZES),
            ..Default::default()
        };
        let mut storage = Vec::new();
        let mut textures = 0;
        let mut minimum_bytes = [0; 5];
        for (_, global) in module.global_variables.iter() {
            let Some(binding) = global.binding else {
                continue;
            };
            let mut slot = msl::BindTarget::default();
            let index = u8::try_from(binding.binding).map_err(|error| error.to_string())?;
            if index < 6 {
                slot.buffer = Some(index);
                if index < 5 {
                    let ty = &module.types[global.ty].inner;
                    minimum_bytes[usize::from(index)] = ty.size(module.to_ctx()) as usize;
                    if index != 0 && ty.is_dynamically_sized(&module.types) {
                        storage.push(usize::from(index - 1));
                    }
                }
            } else {
                slot.texture = Some(index - 6);
                textures = textures.max(usize::from(index - 6) + 1);
            }
            resources.resources.insert(binding, slot);
        }
        let options = msl::Options {
            lang_version: (2, 4),
            fake_missing_bindings: false,
            per_entry_point_map: [("trace".to_owned(), resources)].into(),
            bounds_check_policies: BoundsCheckPolicies {
                buffer: BoundsCheckPolicy::Restrict,
                image_load: BoundsCheckPolicy::Restrict,
                index: BoundsCheckPolicy::Restrict,
                ..Default::default()
            },
            ..Default::default()
        };
        let entry = msl::PipelineOptions {
            entry_point: Some((ShaderStage::Compute, "trace".to_owned())),
            ..Default::default()
        };
        let (source, translation) = msl::write_string(&module, &info, &options, &entry)
            .map_err(|error| error.to_string())?;
        let name = translation.entry_point_names[0]
            .as_ref()
            .map_err(ToString::to_string)?;
        let compile = metal::CompileOptions::new();
        compile.set_language_version(metal::MTLLanguageVersion::V2_4);
        let library = device.new_library_with_source(&source, &compile)?;
        let function = library.get_function(name, None)?;
        Ok(Self {
            pipeline: device.new_compute_pipeline_state_with_function(&function)?,
            storage,
            textures,
            minimum_bytes,
        })
    }
}
