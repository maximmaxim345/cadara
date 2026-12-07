# CADara

CADara is an open-source parametric CAD application, designed with a focus on simplicity and user experience. Built on the robust [OpenCASCADE](https://dev.opencascade.org/) B-Rep kernel and modern technologies like [Rust](https://www.rust-lang.org/), [iced](https://iced.rs/), [wgpu](https://wgpu.rs/) and [WebAssembly](https://webassembly.org/), with a [CRDT](https://crdt.tech/)-based project history, CADara aims to be a user-friendly open-source CAD solution while maintaining power and flexibility.

CADara is young, but you can use it today to design parts and simple assemblies and export them for 3D printing (STL, 3MF) or to other CAD tools (STEP). Projects you make now keep opening in later versions. Collaboration, drawings and more are still missing (see Status and Roadmap below).

## 🌐 Try It in the Browser

The easiest way to try CADara is in your browser at **[maximmaxim345.github.io/cadara](https://maximmaxim345.github.io/cadara/)**. It works on computers, tablets and phones, with a mouse, touchpad or touch, in an up-to-date Chrome, Edge, Firefox or Safari.

Your projects stay private: they are saved in your browser on that device and never uploaded. Export a project as a `.cadara` file to keep a copy or to open it elsewhere.

## 🌟 Key Differentiators

- **🦀 Modern Rust Architecture**: Leveraging Rust's type system for performance and reliability
- **👥 Intuitive UI/UX**: Prioritizing ease of use as a core design principle
- **🔄 Advanced Version Control**: Designed for real-time collaboration and comprehensive history tracking
- **🔓 Fully Open-Source**: Licensed under AGPLv3 to prevent vendor lock-in

## 🎯 Project Goals

CADara's vision is both clear and ambitious:

- **👥 User-Friendly**: Redefining ease of use in open-source CAD
- **🚀 Modern Architecture**: Built with Rust's type system to prevent common CAD software bugs
- **📂 Project-Based**: Streamlined project management with linked parts and assemblies
- **🔧 Parametric Design**: Flexible design modifications using a familiar history-based approach
- **💻 Cross-Platform**: Seamless experience across desktop and web platforms
- **👥 Collaboration**: Real-time editing with CRDT-based conflict resolution, even offline
- **🔄 Version Control**: Advanced branching and merging capabilities
- **📜 Version History**: Comprehensive tracking of design evolution, allowing precise historical views
- **🔓 Open-Source**: Your designs remain yours, free from vendor lock-in

## 🆚 Current CAD Landscape

The CAD software landscape is divided between proprietary and open-source solutions, each with distinct advantages and limitations.

### Proprietary Solutions

Professional tools like SolidWorks, Fusion 360, and Onshape dominate the market, offering:

- Polished, mostly intuitive user interfaces
- Comprehensive feature sets
- Professional support and training
- Regular updates and improvements

However, they come with significant drawbacks:

- Increasing subscription costs
- Vendor lock-in through proprietary file formats
- Limited platform availability (especially on Linux)
- Risk of feature removal or pricing changes
- Data accessibility concerns if subscriptions lapse

### Existing Open-Source Alternatives

**FreeCAD**

- By far the most solid open source CAD application
- Has made significant progress with version 1.0
- Offers powerful features rivaling commercial solutions
- Large and active community
- Despite its capabilities, FreeCAD's underlying architecture can make it prone to bugs and unexpected behavior
- User experience has been a weak point, but recent initiatives are actively addressing this issue
- Complex workflows can be challenging to master

**Other Applications**

- BRL-CAD: Focus on solid modeling and ray-tracing
- CAD Sketcher: Blender-integrated parametric modeling
- CadQuery: Programming-based approach
- OpenSCAD: Script-based modeling
- Dune3D: Modern codebase with unique non-traditional workflow
- Most rely on CSG or scripting, limiting accessibility

### Core Principles

CADara aims to bridge the gap between proprietary polish and open-source flexibility through:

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

CADara's interface is designed with a focus on simplicity and efficiency while maintaining professional-grade functionality. Our UI/UX follows these key principles:

- **Clean and Focused**: Minimalist design that reduces cognitive load
- **Contextual Tools**: Tools and options appear when and where you need them
- **Consistent Layout and Behavior**: Familiar patterns across all workflows
- **Discoverability through Context**: Contextual tooltips, and later interactive tutorials and a context-aware help system, guide users to discover relevant features and tools.

[View detailed interface mockups](docs/interface-design.md)

## 🛣️ Status and Roadmap

### What Works Today

- Projects with folders, Part and Assembly documents, autosave and undo and redo of every change
- Sketches with lines, rectangles, circles, arcs, slots and polygons, constraints and dimensions solved as you draw, trim and extend, fillets and chamfers, offsets and mirror, linear and circular patterns
- Part steps: Extrude, Revolve, Sweep, Loft, Fillet, Chamfer, Hole, Shell, Pattern (mirror, linear, circular), Move, datum planes and reference images, all editable afterwards, with stable references to the faces and edges they use
- Parameters and expressions in step values and sketch dimensions
- Assemblies that place parts and other assemblies, join them with rigid, revolute, slider and cylindrical joints, ground them and model parts inline
- Section views and Measure
- STEP import, export as STEP, STL and 3MF, and project export and import as `.cadara` files
- A desktop app (tested on macOS, Linux and Windows in CI) and a web app, with mouse, touchpad and touch input and layouts for phones and tablets

### Not There Yet

- Collaboration: the project log is built for it, but projects are single user and nothing syncs between devices
- Branching and merging in the app, and a history list to browse earlier versions
- Assembly features beyond joints, such as planar and ball joints or flexible sub-assemblies
- Drawings, bills of materials and scripting

## 🔨 Building and Running

You need a Rust toolchain from [rustup](https://rustup.rs/), [cargo-make](https://github.com/sagiegurari/cargo-make), git, CMake and a C++ compiler. The first build compiles OpenCASCADE and takes a while, unless `cargo make setup` has downloaded a prebuilt one for the checkout.

```bash
cargo make setup              # use a prebuilt OpenCASCADE, again after ci/occt-prebuilt.sha256 or crates/opencascade-sys changes
cargo run -p cadara           # run the desktop app
cargo make verify             # run the tests and checks
```

The web build also needs a nightly toolchain and a clang that targets wasm32 (for example LLVM from Homebrew). `cargo make` installs the nightly wasm target and `wasm-pack` when they are missing.

```bash
cargo make dev                # build the web app and serve it on http://localhost:8080
```

## 📚 Documentation

- [docs/specs/](docs/specs/): what the app does, one file per area
- [CLAUDE.md](CLAUDE.md): how the code is organized, build commands and conventions
- [docs/debug-driver.md](docs/debug-driver.md): driving the app from scripts to test it
- [docs/interface-design.md](docs/interface-design.md): the mockups the interface follows

## 🤝 Contributing

If you'd like to help, I'd appreciate it. Feel free to open an issue or a pull request, and I'll try to get back to you.

## 📝 Additional Information

The early design notes are in the [notes document](docs/Notes.md). They describe the application as first planned and may not reflect the current implementation.
