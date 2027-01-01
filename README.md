# Hinagata

<p align="center">
  <a href="https://hinagata.app/"><img src="site/media/share.jpg" alt="A teal desk lamp shining on a small white model of itself, both made in Hinagata" width="100%"></a>
</p>

Hinagata is a free and open-source parametric CAD application for the desktop and the browser. A hinagata (say hee-na-GA-ta) is a model made at a small scale before the real thing.

It is built with [Rust](https://www.rust-lang.org/) on the [OpenCASCADE](https://dev.opencascade.org/) modeling kernel, with [iced](https://iced.rs/), [wgpu](https://wgpu.rs/) and [WebAssembly](https://webassembly.org/). It aims to be easy to pick up without giving up the power and flexibility of parametric CAD, and it keeps the whole history of a project in a [CRDT](https://crdt.tech/)-based log.

Hinagata is young, but you can use it today to design parts and simple assemblies and export them for 3D printing (STL, 3MF), to other CAD tools (STEP), to renderers (OBJ) or to laser cutters (DXF). Projects you make now keep opening in later versions. Scripting and more are still missing (see Status and Roadmap below).

Hinagata was previously called CADara. Projects saved since 30 November 2026 still open. Exported projects end with `.hinagata` now, and `.cadara` files still import. Projects in the folder `CADara` of your home folder stay there and still open. To use the new name, close the app and rename the whole folder to `Hinagata`. The Flatpak sees only the folder `Hinagata`, so rename yours before you first start it. If you already did, move the new `Hinagata` folder away first. A version from before the new name can import a `.hinagata` file once its name ends with `.cadara`.

<p align="center">
  <img src="docs/screenshots/desktop.png" alt="An assembly of a drybox base and its lid, cut open by a section, on a desktop" width="57%">
  <img src="docs/screenshots/tablet.png" alt="Editing a circular pattern of grip ribs on a tablet" width="24.5%">
  <img src="docs/screenshots/phone.png" alt="A fully defined sketch on a phone" width="16.3%">
</p>

## 🌐 Try It in the Browser

[Open Hinagata](https://cad.hinagata.app/) or [see how it works](https://hinagata.app/). Use a recent version of Chrome, Edge, Firefox or Safari on a computer, tablet or phone.

Your browser saves projects on this device. Choose `Export project…` for a `.hinagata` backup or to open it elsewhere. If Hinagata says that files are missing from the export, keep the original project, add the files again and export once more.

Guests in a live session can keep a copy of every branch, the full history and all available attachments.

**Coming from CADara?** Open [CADara recovery](https://maximmaxim345.github.io/cadara-recovery/) on the same device, in the same browser and profile. Choose **Open CADara** and export each project. In Hinagata, choose **Import** and check the copy before clearing any browser data. The two libraries stay separate.

## 🌟 Key Differentiators

- **🦀 Modern Rust Architecture**: Leveraging Rust's type system for performance and reliability
- **👥 Intuitive UI/UX**: Prioritizing ease of use as a core design principle
- **🔄 Advanced Version Control**: Designed for real-time collaboration and comprehensive history tracking
- **🔓 Fully Open-Source**: Licensed under AGPLv3 to prevent vendor lock-in

## 🎯 Project Goals

Hinagata's vision is both clear and ambitious:

- **👥 User-Friendly**: Redefining ease of use in open-source CAD
- **🚀 Modern Architecture**: Built with Rust's type system to prevent common CAD software bugs
- **📂 Project-Based**: Streamlined project management with linked parts and assemblies
- **🔧 Parametric Design**: Flexible design modifications using a familiar history-based approach
- **💻 Cross-Platform**: Seamless experience across desktop and web platforms
- **👥 Collaboration**: Real-time editing with CRDT-based conflict resolution, even offline
- **🔄 Version Control**: Advanced branching and merging capabilities
- **📜 Version History**: Comprehensive tracking of design evolution, allowing precise historical views
- **🔓 Open-Source**: Your designs remain yours, free from vendor lock-in

## 🆚 Other CAD Software

Commercial tools such as SolidWorks, Fusion and Onshape are polished and complete, but they come with subscriptions and proprietary file formats, and most have no Linux version.

FreeCAD is the most complete open-source parametric CAD application, with a large community and several releases a year. Other open-source tools take different approaches: OpenSCAD, CadQuery and build123d build models from code, CAD Sketcher works inside Blender, and Dune3D, SolveSpace, Chili3D, MitCAD and SolidCraft are interactive modelers.

Hinagata aims for an interface a first-time CAD user can pick up, and runs on the desktop and in the browser.

## 🧭 Core Principles

Hinagata aims to bridge the gap between proprietary polish and open-source flexibility through:

1. **Modern Architecture**

   - Using Rust's type system to prevent common CAD software bugs at compile-time
   - Building on proven technologies like OpenCASCADE
   - Designing for extensibility from the ground up

2. **User Experience**

   - Focusing on intuitive workflows
   - Maintaining compatibility with familiar CAD concepts
   - Prioritizing discoverability of features

3. **Collaboration and Data Security**

   - Advanced version control with branching and merging
   - Offline-first collaboration with CRDT-based sync capabilities
   - Continuous document history and autosave, allowing precise historical views
   - Licensed under AGPLv3 to ensure continued open access

4. **Performance and Reliability**
   - Utilizing wgpu for efficient GPU acceleration across platforms (Metal on macOS, DirectX on Windows, Vulkan on Linux, WebGL/WebGPU on web)
   - Implementing efficient caching and computation strategies

## 🎨 Interface Design

Hinagata's interface is designed with a focus on simplicity and efficiency while maintaining professional-grade functionality. Our UI/UX follows these key principles:

- **Clean and Focused**: Minimalist design that reduces cognitive load
- **Contextual Tools**: Tools and options appear when and where you need them
- **Consistent Layout and Behavior**: Familiar patterns across all workflows
- **Discoverability through Context**: Contextual tooltips and guided lessons, and later a context-aware help system, guide users to discover relevant features and tools.

[View the first interface mockups](docs/interface-design.md)

## 🛣️ Status and Roadmap

### What Works Today

- Projects with folders, Part, Assembly and Drawing documents, autosave, undo and redo for edits within a project. Deleting a project or collection in the browser is permanent
- [History](docs/specs/history.md): a timeline of a document's changes to open any earlier state read only, measure, section and export it
- [Branches](docs/specs/branches.md): try a variant of the whole project beside the original and merge it back, with a review of what both changed
- [AI assistants (MCP)](docs/specs/mcp.md) can edit sketches, parts, assemblies and drawings on a branch you review in History, measure the result and request approval to export STEP and PDF files
- [Live sessions](docs/specs/sessions.md): invite others into a project with a code, let them view or edit, see each other's open drafts and go on offline. On the desktop this works in the local network, over the internet and in the browser it needs a [signaling service](docs/signaling.md). Hinagata's own is free because it only brings the devices together: the project goes from device to device, never through the server. Devices on different networks usually can't connect that way, since the server doesn't tell them their public addresses. Then use the same network, or run a [relay of your own](docs/signaling.md#run-a-relay), such as [coturn](https://github.com/coturn/coturn) or [eturnal](https://eturnal.net), and enter it in Connection settings
- [Comments](docs/specs/comments.md) on faces, edges and parts, with answers
- Sketches with lines, rectangles, circles, arcs, ellipses, splines, slots, polygons and text, constraints and dimensions solved as you draw, trim and extend, fillets and chamfers, offsets and mirror, linear and circular patterns
- Part steps: Extrude, Revolve, Sweep, Loft, Coil (springs and helical cuts), Gear (gears, rings and racks with straight teeth), Rib, Contour flange (bent sheet), Flange (walls bent up from its edges), Convert to sheet (a hollow body bent and ripped open), Fillet, Chamfer, Hole (with ISO metric screw sizes and threads), Thread (real screw and jar lid threads for printing), Shell, Draft (faces tilted for a mold), Lid (a plate with a lip for an open box, which can snap in), Combine (join, cut with a gap for printed fits, intersect), Split, Delete face, Offset face, Move face and Thicken (also on imported bodies), Pattern (mirror, linear, circular), Move, Scale, datum planes, axes and points and reference images, all editable afterwards, with stable references to the faces and edges they use
- Parameters and expressions in step values and sketch dimensions
- Assemblies that place parts and other assemblies, join them with rigid, revolute, slider, cylindrical, planar and ball joints, link two joints to move together like gears, ground them, move the joints of a placed assembly for one placement alone and model parts inline
- A [parts list](docs/specs/assembly.md#parts-list) that counts parts across nested assemblies and patterns, with a row for each variant and CSV export
- [Editing a placed part in place](docs/specs/edit-in-place.md) inside its assembly, the rest of the assembly see-through around it, built with that placement's parameter overrides
- Section views and Measure
- A material for each body, built in or your own, which colors it in the view and in STEP and 3MF files and gives its mass in Measure
- [Drawings](docs/specs/drawings.md) that lay out views of parts and assemblies on a sheet, with side views in first or third angle, sections, dimensions, parts lists, notes and a title block, follow their changes and export as PDF and DXF
- A [ray traced view](docs/specs/ray-traced-view.md) in Parts and Assemblies, with studio lighting, shadows and preview finishes on desktop and WebGPU
- [Flat patterns](docs/specs/flat-pattern.md) of parts bent from sheet, with their size and bend lines, as DXF for a laser cutter
- [3D print](docs/specs/print.md), which lays parts flat on a printer's plate. On desktop it opens a 3MF file in your slicer. In a browser, download the file and open it in your slicer
- STEP and STL import, DXF import into a sketch, export as STEP, STL, 3MF and OBJ, flat faces, sketches and views as DXF, and project export and import as `.hinagata` files
- A desktop app (tested on macOS, Linux and Windows in CI) and a web app, with mouse, touchpad and touch input and layouts for phones and tablets

### Not There Yet

- Syncing between people who are never online at the same time: a session needs its host online
- Scripting

## 🔨 Building and Running

You need a Rust toolchain from [rustup](https://rustup.rs/), [cargo-make](https://github.com/sagiegurari/cargo-make), git, CMake and a C++ compiler. The first build compiles OpenCASCADE and takes a while, unless `cargo make setup` has downloaded a prebuilt one for the checkout.

```bash
cargo make setup              # use a prebuilt OpenCASCADE, again after ci/occt-prebuilt.sha256 or crates/opencascade-sys changes
cargo run -p cadara --all-features  # run the desktop app
cargo make verify             # run the tests and checks
```

The web build also needs a nightly toolchain and a clang that targets wasm32 (for example LLVM from Homebrew). `cargo make` installs the nightly wasm target and `wasm-pack` when they are missing.

```bash
cargo make dev                # build the web app and serve it on http://localhost:8080
cargo make bundle-web         # build the web app as one HTML file in target/web-bundle, to open from disk or send to a tester
```

## 📚 Documentation

- [docs/specs/](docs/specs/): what the app does, one file per area
- [docs/architecture.md](docs/architecture.md): how the crates fit together
- [CLAUDE.md](CLAUDE.md): build commands and conventions
- [docs/debug-driver.md](docs/debug-driver.md): driving the app from scripts to test it
- [docs/interface-design.md](docs/interface-design.md): the first mockups of the interface

## 🤝 Contributing

If you'd like to help, I'd appreciate it. Feel free to open an issue or a pull request, and I'll try to get back to you.

## 📝 Additional Information

The early design notes are in the [notes document](docs/Notes.md). They describe the application as first planned and may not reflect the current implementation.
