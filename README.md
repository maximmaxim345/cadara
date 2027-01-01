# Hinagata

Hinagata is a free, open-source parametric CAD app for parts, assemblies and drawings. It runs on macOS, Windows, Linux and the web. Projects are stored locally, with full history and branching.

[![The desk lamp in Hinagata with a brass preview finish and its parts and joints on the left](docs/screenshots/desk-lamp.png)](https://cad.hinagata.app/?open=lamp)

[Web app](https://cad.hinagata.app/) · [Desktop releases](https://github.com/maximmaxim345/hinagata/releases) · [Website](https://hinagata.app/)

## Features

- **[Sketch](docs/specs/sketch.md)** a profile with dimensions and constraints. Use parameters to drive several dimensions from one value.
- **Model parts** with extrusions, lofts, sweeps, threads and gears. [Unfold sheet metal](docs/specs/flat-pattern.md) and export the flat pattern as DXF.
- **[Assemble parts](docs/specs/assembly.md)** with joints, [edit a part in place](docs/specs/edit-in-place.md) and export a parts list.
- **[Create drawings](docs/specs/drawings.md)** with section views, dimensions and tolerances. Export sheets as PDF or DXF.
- **[Exchange files](docs/specs/export.md)** with other CAD tools using STEP. Import DXF sketches, read and write STL models, export OBJ files or [lay out a print plate](docs/specs/print.md) for your slicer as 3MF.
- **[Revisit an earlier version](docs/specs/history.md)** or start a [branch](docs/specs/branches.md) from it. Try a change yourself or ask an [AI assistant](docs/specs/mcp.md), then review the result before merging.
- **[Work together](docs/specs/sessions.md)** in a live session and leave [comments](docs/specs/comments.md) on the model.

## Build from source

Hinagata is built in Rust on OpenCASCADE. Install [rustup](https://rustup.rs/), [cargo-make](https://github.com/sagiegurari/cargo-make), Git, CMake and a C++ compiler. The Rust package is still called `cadara`.

```sh
cargo make setup
cargo run -p cadara --all-features
cargo make verify
```

Setup downloads a prebuilt OpenCASCADE when available. Run it again after changes to `ci/occt-prebuilt.sha256` or `crates/opencascade-sys`. Otherwise the first build may compile the kernel from source.

For the web, install nightly Rust and Clang with wasm32 support. Run `cargo make dev` to serve the app at http://localhost:8080 or `cargo make bundle-web` for a standalone HTML file in `target/web-bundle`.

## Documentation

[Backups and migration from CADara](docs/moving-from-cadara.md) · [Feature specifications](docs/specs/) · [Architecture](docs/architecture.md) · [Development guide](CLAUDE.md) · [Debug driver](docs/debug-driver.md)

## Contributing

Issues and pull requests are welcome.

Hinagata is licensed under the [GNU Affero General Public License v3](LICENSE).
