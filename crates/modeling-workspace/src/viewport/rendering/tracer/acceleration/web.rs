//! A private worker keeps the source trees. Only new triangle arrays and the
//! assembled GPU buffer cross the thread boundary, as transferable buffers.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use glam::Affine3A;
use js_sys::{Array, Float32Array, Uint32Array, Uint8Array};
use scene::Geometry;
use uuid::Uuid;
use wasm_bindgen::prelude::{wasm_bindgen, Closure, JsError, JsValue};
use wasm_bindgen::JsCast;

use super::{sources, Bvh, Forest, MeshCache};
use crate::viewport::web_worker;

pub(super) type Failure = JsValue;

#[derive(serde::Serialize, serde::Deserialize)]
struct Layout {
    ids: Vec<Uuid>,
    instances: Vec<(usize, Affine3A)>,
}

#[derive(Debug)]
pub(super) struct Worker {
    handle: web_sys::Worker,
    known: HashSet<Uuid>,
    reply: Rc<RefCell<Option<JsValue>>>,
    _on_message: Closure<dyn FnMut(web_sys::MessageEvent)>,
    _on_error: Closure<dyn FnMut(web_sys::Event)>,
}

thread_local! {
    static SCRIPT: Result<String, JsValue> = web_worker::script_url(include_str!("web.js"));
    static CACHE: RefCell<MeshCache> = RefCell::new(MeshCache::default());
}

impl Worker {
    pub(super) fn new() -> Result<Self, Failure> {
        let handle = web_worker::start(&SCRIPT.with(Clone::clone)?)?;
        let reply = Rc::new(RefCell::new(None));
        let message = Rc::clone(&reply);
        let error = Rc::clone(&reply);
        let on_message = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(
            move |event: web_sys::MessageEvent| *message.borrow_mut() = Some(event.data()),
        );
        let on_error = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
            *error.borrow_mut() = Some("The BVH worker stopped".into());
        });
        handle.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        handle.set_onerror(Some(on_error.as_ref().unchecked_ref()));
        handle.set_onmessageerror(Some(on_error.as_ref().unchecked_ref()));
        let worker = Self {
            handle,
            known: HashSet::new(),
            reply,
            _on_message: on_message,
            _on_error: on_error,
        };
        worker.handle.post_message(&wasm_bindgen::module())?;
        Ok(worker)
    }

    pub(super) fn send(&mut self, geometry: &Geometry) -> Result<(), Failure> {
        let (meshes, instances) = sources(geometry);
        let layout = Layout {
            ids: meshes.iter().map(|mesh| mesh.id).collect(),
            instances,
        };
        let metadata = serde_json::to_string(&layout).map_err(|error| error.to_string())?;
        let data = Array::new();
        let transfer = Array::new();
        for (i, mesh) in meshes.iter().enumerate() {
            if self.known.contains(&mesh.id) {
                continue;
            }
            let positions = Float32Array::from(bytemuck::cast_slice::<_, f32>(mesh.positions));
            let indices = Uint32Array::from(mesh.indices.as_ref());
            transfer.push(&positions.buffer());
            transfer.push(&indices.buffer());
            data.set(i as u32, Array::of2(&positions, &indices).into());
        }
        self.handle
            .post_message_with_transfer(&Array::of2(&metadata.into(), &data), &transfer)?;
        self.known = layout.ids.into_iter().collect();
        Ok(())
    }

    pub(super) fn receive(&self) -> Result<Option<Forest>, Failure> {
        let Some(reply) = self.reply.take() else {
            return Ok(None);
        };
        let arrays = reply.dyn_into::<Array>()?;
        let roots = arrays.get(0).dyn_into::<Uint32Array>()?.to_vec();
        let bytes = arrays.get(1).dyn_into::<Uint8Array>()?;
        let mut words = vec![[0; 4]; bytes.length() as usize / 16];
        bytes.copy_to(bytemuck::cast_slice_mut(&mut words));
        Ok(Some(Forest::from_words(roots, words)))
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.handle.terminate();
    }
}

/// Runs inside the worker, keeping exactly the source ids sent by the page.
#[wasm_bindgen]
pub fn serve_bvh(metadata: &str, data: &Array) -> Result<Array, JsError> {
    let layout: Layout = serde_json::from_str(metadata)?;
    let forest = CACHE.with_borrow_mut(|cache| {
        cache.assemble(&layout.ids, &layout.instances, |i| {
            let mesh: Array = data.get(i as u32).unchecked_into();
            let positions: Float32Array = mesh.get(0).unchecked_into();
            let indices: Uint32Array = mesh.get(1).unchecked_into();
            Bvh::build(bytemuck::cast_slice(&positions.to_vec()), &indices.to_vec())
        })
    });
    Ok(Array::of2(
        &Uint32Array::from(forest.roots()),
        &Uint8Array::from(forest.bytes()),
    ))
}
