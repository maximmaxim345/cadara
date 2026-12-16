use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use metal::{
    objc::{runtime::Sel, Message},
    AccelerationStructure, AccelerationStructureDescriptor,
    AccelerationStructureTriangleGeometryDescriptor, Array, Buffer, BufferRef, CommandBufferRef,
    DeviceRef, InstanceAccelerationStructureDescriptor,
    MTLAccelerationStructureInstanceDescriptor as Instance,
    MTLAccelerationStructureInstanceOptions as Options, MTLIndexType, MTLResourceOptions,
    PrimitiveAccelerationStructureDescriptor,
};
use scene::Geometry;
use uuid::Uuid;

use super::{super::geometry::sources, upload};

// Packed vertices start with the position and end with the encoded shading normal.
const VERTEX_STRIDE: u64 = size_of::<[u32; 4]>() as u64;

#[derive(Debug)]
pub(super) struct Acceleration {
    id: Uuid,
    indices: HashMap<Uuid, u32>,
    pub meshes: Vec<AccelerationStructure>,
    pub instances: AccelerationStructure,
    pending: Mutex<Vec<Build>>,
}

#[derive(Debug)]
pub(super) struct Build {
    descriptor: AccelerationStructureDescriptor,
    destination: AccelerationStructure,
    scratch: Buffer,
}

impl Build {
    fn new(device: &DeviceRef, descriptor: AccelerationStructureDescriptor) -> Option<Self> {
        let sizes = device.acceleration_structure_sizes_with_descriptor(&descriptor);
        if sizes.acceleration_structure_size == 0
            || sizes.build_scratch_buffer_size > device.max_buffer_length()
        {
            return None;
        }
        // Both new methods return a retained object or nil on allocation failure.
        let destination = unsafe {
            device
                .send_message::<_, Option<AccelerationStructure>>(
                    Sel::register("newAccelerationStructureWithSize:"),
                    (sizes.acceleration_structure_size,),
                )
                .ok()??
        };
        let scratch = unsafe {
            device
                .send_message::<_, Option<Buffer>>(
                    Sel::register("newBufferWithLength:options:"),
                    (
                        sizes.build_scratch_buffer_size.max(1),
                        MTLResourceOptions::StorageModePrivate,
                    ),
                )
                .ok()??
        };
        Some(Self {
            descriptor,
            destination,
            scratch,
        })
    }

    fn mesh(
        device: &DeviceRef,
        vertices: &BufferRef,
        offset: u64,
        indices: &[u32],
    ) -> Option<Self> {
        let triangles = AccelerationStructureTriangleGeometryDescriptor::descriptor();
        triangles.set_opaque(true);
        triangles.set_vertex_buffer(Some(vertices));
        triangles.set_vertex_buffer_offset(offset);
        triangles.set_vertex_stride(VERTEX_STRIDE);
        triangles.set_index_buffer(Some(
            upload(device, bytemuck::cast_slice(indices))?.as_ref(),
        ));
        triangles.set_index_type(MTLIndexType::UInt32);
        triangles.set_triangle_count((indices.len() / 3) as u64);
        let descriptor = PrimitiveAccelerationStructureDescriptor::descriptor();
        descriptor.set_geometry_descriptors(Array::from_owned_slice(&[triangles.into()]));
        Self::new(device, descriptor.into())
    }

    fn instances(
        device: &DeviceRef,
        meshes: &[AccelerationStructure],
        instances: &[Instance],
    ) -> Option<Self> {
        const _: () = assert!(size_of::<Instance>() == 64);
        let descriptor = InstanceAccelerationStructureDescriptor::descriptor();
        descriptor.set_instanced_acceleration_structures(Array::from_owned_slice(meshes));
        descriptor.set_instance_count(instances.len() as u64);
        // Metal defines each descriptor as a packed 4x3 matrix followed by four u32s.
        let bytes = unsafe {
            std::slice::from_raw_parts(instances.as_ptr().cast(), size_of_val(instances))
        };
        descriptor.set_instance_descriptor_buffer(upload(device, bytes)?.as_ref());
        Self::new(device, descriptor.into())
    }

    fn encode(command: &CommandBufferRef, builds: &[Self]) {
        if builds.is_empty() {
            return;
        }
        let encoder = command.new_acceleration_structure_command_encoder();
        for build in builds {
            encoder.build_acceleration_structure(
                &build.destination,
                &build.descriptor,
                &build.scratch,
                0,
            );
        }
        encoder.end_encoding();
    }
}

impl Acceleration {
    pub fn of(
        device: &DeviceRef,
        geometry: &Geometry,
        vertices: &BufferRef,
        previous: Option<&Arc<Self>>,
    ) -> Option<Arc<Self>> {
        if let Some(kept) = previous.filter(|old| old.id == geometry.id()) {
            return Some(Arc::clone(kept));
        }
        let previous = previous.filter(|old| old.pending.lock().is_ok_and(|jobs| jobs.is_empty()));
        let (sources, placements) = sources(geometry);
        let mut meshes = Vec::new();
        let mut indices = HashMap::new();
        let mut pending = Vec::new();
        let mut offset = 0;
        for source in &sources {
            let start = offset;
            offset += source.positions.len() as u64 * VERTEX_STRIDE;
            if offset > vertices.length() {
                return None;
            }
            if source.indices.is_empty() || indices.contains_key(&source.id) {
                continue;
            }
            let mesh = if let Some(old) = previous.and_then(|old| old.mesh(source.id)) {
                old.clone()
            } else {
                let build = Build::mesh(device, vertices, start, &source.indices)?;
                let mesh = build.destination.clone();
                pending.push(build);
                mesh
            };
            indices.insert(source.id, u32::try_from(meshes.len()).ok()?);
            meshes.push(mesh);
        }
        let mut instances = Vec::with_capacity(placements.len());
        for ((mesh, transform), occurrence) in placements.into_iter().zip(geometry.occurrences()) {
            // Keep an empty part's slot so that instance_index always names its occurrence.
            let empty = occurrence.world.indices.is_empty();
            instances.push(Instance {
                transformation_matrix: transform.to_cols_array_2d(),
                options: Options::Opaque | Options::TriangleFrontFacingWindingCounterClockwise,
                mask: if empty { 0 } else { 0xff },
                intersection_function_table_offset: 0,
                acceleration_structure_index: if empty {
                    0
                } else {
                    *indices.get(&sources[mesh].id)?
                },
            });
        }
        if instances.iter().all(|instance| instance.mask == 0) {
            return None;
        }
        let build = Build::instances(device, &meshes, &instances)?;
        let instances = build.destination.clone();
        pending.push(build);
        Some(Arc::new(Self {
            id: geometry.id(),
            indices,
            meshes,
            instances,
            pending: Mutex::new(pending),
        }))
    }

    fn mesh(&self, id: Uuid) -> Option<&AccelerationStructure> {
        Some(&self.meshes[*self.indices.get(&id)? as usize])
    }

    pub fn encode(&self, command: &CommandBufferRef) -> Option<Vec<Build>> {
        let mut pending = self.pending.lock().ok()?;
        // Independent mesh builds can run together. End that encoder before building instances.
        if let Some((instances, meshes)) = pending.split_last() {
            Build::encode(command, meshes);
            Build::encode(command, std::slice::from_ref(instances));
        }
        Some(std::mem::take(&mut *pending))
    }
}
