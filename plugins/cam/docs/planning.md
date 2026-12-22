# Geometry, motion and output

## Data and edits

The plugin stores the CAM document in the host's project storage. A project owns a tool library, a post ID and its settings, and an ordered list of setups. Each setup owns one stock, a part placement, and an ordered list of operations. Each operation refers to a tool by number. The operation can override the tool's cutting data. Legacy documents keep their existing paths and IDs. A legacy approval is discarded when loading.

An edit starts from a clone. Validate object IDs, dimensions, tool compatibility, references and strategy constraints before replacing the stored project. A tool or placement change can make an existing operation invalid. The planner checks it again before simulation and posting. Recheck the single-body snapshot and resolved sketch or floor against the current design. If an earlier operation fails, omit the affected setup from playback and report the reason.

## Coordinate system

1. Store the part footprint in part-local coordinates. Apply XY margins once to get stock-local coordinates. Left, right, front and back offsets are inward. A centred offset is signed along the positive axis.
2. Resolve the model bottom from the stock bottom, top or centre. Resolve remaining stock top by applying preceding face operations in order.
3. Evaluate each layer in millimetres above the setup floor. The end plane may also use the start plane, a selected pocket floor, or a form radius. A positive Z offset raises a plane. A negative Z offset lowers it.
4. Calculate the required number of passes from the maximum stepdown. Distribute cuts evenly. Feed to retract and rapid vertically to clearance. Keep lateral rapids at clearance.
5. Subtract the G54 datum once. Convert the decoded program back to world coordinates for display. Top and centre work zeros follow the remaining thickness. Verify and re-establish the chosen datum between programs.

## Clearing and linking

Climb and conventional select opposite travel directions. Both alternates rows or successive depth passes. On a full-width centreline cut both sides engage. The selected direction only controls traversal. A profile accepts direct or on-path ramp entry. A helix needs a checked region that can contain its diameter. Exposed-edge ramps and helices require a lead-in outside the part. A helix has a maximum axial pitch per turn. The cutter must permit the selected entry.

Adaptive pocketing expands from a central opening. Outside clearing starts beyond the stock and contracts toward the protected part. Each lap interpolates between two nested rounded rectangles. A displacement bound limits the radial advance. On an internal arc, the engagement model solves the intersection of the cutter circle with the preceding cleared radius. It reduces the pitch for tighter corners. Opening, small-radius transitions and cleanup use the entry feed where needed. The programmed load is a geometric target. There is no controller feedback or constant-force guarantee. The planner does not support islands, free-form pocket boundaries or rest machining.

## Host and post boundary

The planner emits neutral moves with explicit feeds. The selected post validates its own settings and writes the program. The registry decodes it and compares every coordinate, rapid and feed to the requested path. The geometry checker tests the stock envelope, final depth, rows, tabs and protected walls. Simulation uses this decoded motion.

The desktop computes motion through the existing asynchronous read-command worker. One bounded snapshot can be reused for paths and stock playback. Session, document identity, workspace, provider and approval must match. Edits invalidate the snapshot. A delayed answer from a previous design revision cannot initiate a save. Only a foreground submission can offer a file. The native host accepts a plain suggested name and ASCII program, prompts for a destination, and writes atomically in a file worker.

## AltMill hooks

A post owns its lifecycle events. A tool change happens between separate programs. After tool change runs after the initial clearance move. Before tool change runs near the end, after the normal stop sequence. After program runs before M30. M hooks wrap original M blocks only. Zero means all M numbers. Only comments can follow M30.

Use one ASCII block per line. Parenthesized comments, G17, G21, G54, G90, G94, G4 Pseconds, M7, M8 and M9 are supported. M0 and M5 are restricted to program and tool boundaries or a stopped spindle event. The same hooks cannot recursively trigger one another. All active accessories must be off at the end. Motion, alternate units, coordinate changes and injected program ends are rejected. Hook text and placement must match the decoded program exactly.
