use super::{
    picking::{pick, screen_ray},
    rich_mesh::RichMesh,
    state::ModelingViewportState,
};

/// A plain `F` press frames the scene. Focused text fields capture it
/// before it reaches the viewport.
pub(super) fn is_fit_key(event: &iced::Event) -> bool {
    matches!(
        event,
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. })
            if modifiers.is_empty() && *key == iced::keyboard::Key::Character("f".into())
    )
}

/// Frames the first body to appear in an empty scene. A step still being
/// edited in its dialog waits for its final size, and every fit waits
/// until the application reports the free part of the view.
pub(super) fn fit_new_body(state: &mut ModelingViewportState, mesh: &RichMesh, in_sketch: bool) {
    if state.preview.is_some() || state.free_frame.is_none() {
        return;
    }
    let has_body = !mesh.mesh.indices.is_empty();
    if has_body && !state.had_body && !in_sketch {
        state.fit_all();
    }
    state.had_body = has_body;
}

/// Frames the scene once the dialog requesting it shows in `session`, if the scene reaches under the dialog.
pub(super) fn fit_if_covered(
    state: &mut ModelingViewportState,
    session: &modeling_module::session_data::SessionData,
    bounds: iced::Rectangle,
) {
    let Some((step, cover)) = state.fit_if_covered else {
        return;
    };
    if session.draft.as_ref().map(|d| d.step.id) != Some(step) {
        return;
    }
    state.fit_if_covered = None;
    let Some((min, max)) = state.scene_bounds else {
        return;
    };
    let corners = (0..8).filter_map(|i| {
        let corner = glam::Vec3::select(
            glam::BVec3::new(i & 1 != 0, i & 2 != 0, i & 4 != 0),
            max,
            min,
        );
        state
            .camera
            .world_to_screen(corner.to_array().map(f64::from), bounds)
    });
    let Some(screen) = corners
        .map(|p| iced::Rectangle::new(p, iced::Size::ZERO))
        .reduce(|a, b| a.union(&b))
    else {
        return;
    };
    let cover = iced::Rectangle {
        x: cover.x.mul_add(bounds.width, bounds.x),
        y: cover.y.mul_add(bounds.height, bounds.y),
        width: cover.width * bounds.width,
        height: cover.height * bounds.height,
    };
    if screen.intersects(&cover) {
        state.fit_all();
    }
}

/// Zooms toward the model point under the cursor, or toward the focal
/// plane where the cursor misses the model.
pub(super) fn wheel_zoom(
    state: &mut ModelingViewportState,
    delta: iced::mouse::ScrollDelta,
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) {
    let clip = state.section.as_ref().and_then(|s| s.clip(mesh));
    let cursor = state.cursor_position;
    let camera = &mut state.camera;
    let (y, per_step) = match delta {
        iced::mouse::ScrollDelta::Lines { x: _, y } => (y, 0.15),
        iced::mouse::ScrollDelta::Pixels { x: _, y } => (y, 0.005),
    };
    let ray = screen_ray(camera, cursor, bounds);
    let point = pick(mesh, camera, cursor, bounds, clip).map_or_else(
        || camera.focal_point(ray.origin, ray.dir),
        |hit| ray.origin + ray.dir * hit.t,
    );
    camera.zoom_at((-y * per_step).exp(), point);
}
