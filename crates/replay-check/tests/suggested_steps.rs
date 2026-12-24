//! `Suggest steps` of the Explode dialog gives the same steps for the assemblies of the desk
//! lamp example natively and on the web.

use assembly_module::assembly::AssemblyTransaction;
use assembly_module::build::{BuiltAssembly, SourceError, Sources};
use assembly_module::explosion::{ExplodeStep, Exploded, Explosion, Extent};
use assembly_module::session::AssemblySession;
use assembly_module::tool::ItemTool;
use assembly_module::AssemblyModule;
use modeling_module::expression::ParameterOverrides;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::ModelingModule;
use module::DataSection;
use project::{DataId, Project, ProjectView};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write;
use std::io::Read;
use std::sync::Arc;
use uuid::Uuid;
use wasm_bindgen_test::wasm_bindgen_test;

/// Builds each placed document once, with its own values and the triangles the app gives a part
/// before it places it.
struct Built<'v> {
    view: &'v ProjectView,
    models: RefCell<HashMap<DataId, Arc<BuiltModel>>>,
}

impl Sources for Built<'_> {
    fn built(
        &self,
        data: DataId,
        _overrides: &ParameterOverrides,
    ) -> Result<Arc<BuiltModel>, SourceError> {
        if let Some(model) = self.models.borrow().get(&data) {
            return Ok(Arc::clone(model));
        }
        let model = if let Some(part) = self.view.open_data_by_id::<ModelingModule>(data) {
            let model = Arc::new(part.persistent.build());
            model_mesh::rich_mesh::triangulate(&model);
            model
        } else {
            let assembly = self.view.open_data_by_id::<AssemblyModule>(data);
            let assembly = assembly.ok_or(SourceError::Missing)?;
            assembly.persistent.build(None, self).model
        };
        self.models.borrow_mut().insert(data, Arc::clone(&model));
        Ok(model)
    }
}

/// The pairs of parts whose boxes reach into each other where they show.
fn overlaps(built: &BuiltAssembly) -> usize {
    let boxes: Vec<_> = built
        .model
        .occurrences
        .iter()
        .filter_map(|o| o.placed_shape()?.bounding_box())
        .collect();
    let pairs = boxes.iter().enumerate().map(|(n, (a_low, a_high))| {
        let meets = |(low, high): &&([f64; 3], [f64; 3])| {
            (0..3).all(|i| a_low[i] < high[i] - 1e-3 && low[i] < a_high[i] - 1e-3)
        };
        boxes[..n].iter().filter(meets).count()
    });
    pairs.sum()
}

#[wasm_bindgen_test(unsupported = test)]
fn the_desk_lamp_assemblies_come_apart_as_recorded() {
    wasm_libc::init();
    let archive = include_bytes!("../../cadara/tests/data/baselines/example-desk-lamp.cadara");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&archive[..])).expect("a zip archive");
    let mut log = Vec::new();
    zip.by_name("project.log")
        .expect("the archive holds a project")
        .read_to_end(&mut log)
        .expect("the project unpacks");
    let registry = modules::registry();
    let project = Project::from_bytes(&log, &registry).expect("the baseline loads");
    let view = project
        .create_view(&registry)
        .expect("the baseline replays");
    let sources = Built {
        view: &view,
        models: RefCell::default(),
    };

    let mut recorded = String::new();
    let mut documents: Vec<_> = view.documents().collect();
    documents.sort_by_key(|document| document.path().map(|path| format!("{path:?}")));
    for document in documents {
        let Some(assembly) = view.open_data_by_id::<AssemblyModule>(document.primary()) else {
            continue;
        };
        let mut assembly = assembly.persistent.clone();
        let session = AssemblySession::default();
        let together = assembly.build(None, &sources);
        let steps = ItemTool::new(&assembly, &session).suggested_steps(&together);
        let places = together.places();
        for step in &steps {
            writeln!(recorded, "{}", line(&assembly, step, &places)).expect("a string takes text");
        }
        let id = Uuid::from_u128(1);
        assembly.apply(AssemblyTransaction::AddExplosion(Explosion {
            id,
            name: "Suggested".into(),
            steps,
            trails: false,
        }));
        let session = AssemblySession {
            exploded: Some(Exploded {
                explosion: id,
                extent: Extent::APART,
            }),
            ..AssemblySession::default()
        };
        let apart = assembly.build(Some(&session), &sources);
        writeln!(
            recorded,
            "overlapping boxes: {} together, {} apart\n",
            overlaps(&together),
            overlaps(&apart)
        )
        .expect("a string takes text");
    }
    assert_eq!(recorded.trim(), RECORDED.trim(), "\n{recorded}");
}

/// `step` with its parts by their place in the assembly, counted from 1.
fn line(
    assembly: &assembly_module::assembly::Assembly,
    step: &ExplodeStep,
    places: &assembly_module::explosion::Places,
) -> String {
    let instances = assembly.instances().iter();
    let parts: Vec<usize> = instances
        .zip(1..)
        .filter(|(instance, _)| step.instances.contains(&instance.id))
        .map(|(_, n)| n)
        .collect();
    let along = step.along.direction(places).expect("its part is there");
    let [x, y, z] = [along.x, along.y, along.z].map(|c| (c * 1e3).round() / 1e3 + 0.0);
    let each = if step.evenly { " each" } else { "" };
    format!("{parts:?} along {x} {y} {z} by {}{each}", step.distance)
}

const RECORDED: &str = "\
[4] along 0 -1 0 by 220
[3, 4] along 0 -1 0 by 140
[2, 3, 4] along 0 0 1 by 130
overlapping boxes: 3 together, 0 apart

[7] along 1 0 0 by 250
[4] along 1 0 0 by 200
[6] along 1 0 0 by 120
[3] along 0 0 1 by 120
[5] along 0 0 1 by 80
[2] along 0 0 -1 by 120
overlapping boxes: 11 together, 0 apart

[2] along 0 0 1 by 30
overlapping boxes: 1 together, 0 apart

[5, 6] along -1 0 0 by 140
[7] along 1 0 0 by 330
[8, 9] along -1 0 0 by 70
[3, 4] along 1 0 0 by 270
[22] along 1 0 0 by 50
[10] along 1 0 0 by 210
[18, 19] along 1 0 0 by 150
[20, 21] along 1 0 0 by 100
[12, 13] along 1 0 0 by 50
[16, 17] along 0 0 -1 by 340
[14, 15] along 0 0 -1 by 280
[11] along 0 0 -1 by 220
[2] along 0 0 -1 by 120
overlapping boxes: 40 together, 0 apart

[1] along 0 0 -1 by 230
[11] along 0 0 -1 by 110
[2] along 0 0 -1 by 170
[10] along 0 0 -1 by 130
[3, 4] along 0 0 -1 by 50
[8, 9] along 0 0 1 by 110
[12, 13] along 0 0 1 by 50
[16, 17] along -1 0 0 by 400
[20, 21, 24, 25] along -1 0 0 by 260
[18, 19, 22, 23] along -1 0 0 by 190
[5, 6] along -1 0 0 by 390
[14, 15] along -1 0 0 by 130
overlapping boxes: 49 together, 0 apart";
