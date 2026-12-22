# CAM for SolidCraft

This branch adds a desktop CAM workspace and a Rust plugin that runs as a WebAssembly component. The post registry currently includes AltMill. The plugin does not connect to a machine.

## Try the integrated workspace

1. Build the desktop and CLI from this branch with the repository's normal build instructions.
2. Install the Rust target `wasm32-unknown-unknown` and `wasm-tools`. Put the matching `solidcraft-cli` and `wasm-tools` executables on PATH or pass `--cli` and `--wasm-tools`.
3. From this directory run `python tools/package.py`. It validates both component manifests and writes the archives to `$CARGO_TARGET_DIR/packages`, or to `target/packages` when the variable is unset.
4. Install **CAM integrated.zip** under Preferences → Plugins in the desktop from this branch. Check the requested permissions. The integrated build needs no output-folder or network grant.
5. Open a part, select **CAM**, then right-click **Tool library** and **Setups** in the Browser. Add a tool and a setup. Check dimensions and work zero, then add operations in cutting order.
6. Select an operation and use **Show Toolpath** or **Simulate**. Use **Post NC** to inspect the operation and save one program. Set the work offset for that operation before any machine use.

**CAM portable.zip** targets the standard host with the existing plugin sidebar. The portable package uses the host's approved output folder. The workspace overlays, integrated Browser, page controls, inline library, native Save As and animated stock require the desktop changes in this branch. Install only one of these packages per profile.

## Scope

The planner uses three axes, millimetres, flat, ball and roundover tools, one rectangular stock per setup and one program per operation. A setup has a part footprint with optional equal corner fillets, placement and independent XY and Z work origins. Earlier facing cuts update the remaining top. Each new setup starts from the stock supplied by the operator.

| Operation | Supported geometry |
| --- | --- |
| Face | Full blank, one-way or alternating rows |
| Profile | Outside of the part with optional tabs, a single sketch curve, a connected chain, or an inset centreline |
| Pocket | A local rectangle or a selected, upward planar floor with four straight sides and optional equal corner radii |
| Adaptive clearing | Material outside one rectangular or filleted rectangular part, or the adaptive strategy on a pocket |
| Edge finish | Exposed part perimeter with a roundover form, pilot clearance and optional tangent leads |

Use the model's XY plane. A selected path must be a solved connected sketch. A picked floor must belong to the single reference body. The planner rejects ambiguous or unsupported picks. A sharp pocket corner leaves a cutter-radius fillet. It cannot remove a true sharp inside corner. See [workspace conventions](docs/workspace.md) and [planner and post contract](docs/planning.md).

The stock display is a top-down height field. It approximates removed material. It cannot prove fixture, holder, pilot, machine travel or spindle clearance. It does not solve feeds or speeds for a material. Check workholding, tool suitability, stickout, work zero and the posted program independently. The examples are synthetic regression data.

## Test

Run these commands here after building the packages.

```sh
cargo test --locked --workspace
cargo clippy --locked --workspace --all-features --all-targets -- -D warnings
cargo clippy --locked --target wasm32-unknown-unknown --lib --features native-browser -- -D warnings
python tools/package.py --check
python tests/host.py /path/to/solidcraft-cli
```

The host harness builds a disposable test solid with a recess, installs an isolated package, and tests both manifests. The playback tests use the stock removal implementation from the host. Use `cargo run --locked --bin machining-cli -- check examples/plate.json` for planning and NC read-back without a live document. A linked project must be posted inside SolidCraft, where current geometry is available.
