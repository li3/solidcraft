# CAM workspace conventions

## Project Browser

Keep Setups, Tool library and Post Processor in the existing Browser. Show each stock and its ordered operations below a setup. A tool number identifies the shared tool in the library. A setup or operation ID stays stable across a rename and a reorder.

Double-click a row to edit it. Use the context menu for duplicate, move, delete, simulate, toolpaths and post. Only show a deletion confirmation when an item will be deleted. A tool in use cannot be deleted. A duplicate tool gets a free number and needs its own verification.

The ribbon starts work. The Browser keeps the model and the machining context together. The integrated plugin has no additional machining panel.

## Editors

Use SolidCraft tokens, form rows, segmented controls, native selection fields and the standard accept and cancel actions. Keep one label column and reserve a scroll gutter. Show engineering units with the label while typing. Do not start scrubbing from a CAM number field. Keep incomplete numeric expressions in the field and report invalid input before accepting it.

| Page | Question it answers |
| --- | --- |
| Model | Which part and finished dimensions does this setup use? |
| Stock | How large is the blank? Are the outside edges exposed? |
| Placement | How far is the part from each reference face? |
| Work zero | Where does the operator set G54? |
| Tool | Which tool, spindle speed, cut feed and plunge feed apply? |
| Geometry | Which sketch curve, chain, analytic outline or floor defines the cut? |
| Heights | Which planes enclose the cut? How high are retract and clearance? |
| Passes | How much material does each pass remove? Which direction does it run? |
| Linking | How does the tool enter and leave the cut? |

Omit pages that have no options. Facing covers the stock. Edge finishing follows the released part perimeter. Outside clearing protects the part outline. Use the same tool editor when the library is open. All changes go through the existing dialog command and one document transaction. Cancel discards the draft.

## Visual feedback

Show the current stock and the three G54 axes while editing placement. Keep the part visible through the stock. On the Heights page, show clearance, retract, top and bottom in the model viewport. All plane labels are relative to the selected work zero. Discard the overlay on close. A visual overlay does not change the document.

Preserve the camera for Show Toolpath. Fit a stock simulation once per setup and restore the preceding view on exit. The stock, tool, cutting path and rapids can be inspected separately. Use the timeline icons for seek and play. The rate selector has feed multiples and fixed durations. Timing is illustrative. A review decision never belongs to a timeline control.

## Output

Show the selected operation, tool, speed, feeds, zero and lowest tip on Post NC. State which verification is missing. Use the current tool data and geometry at export. Do not store a separate operation approval. Block posting if the tool dimensions or work geometry still need verification. Use the operating system's Save As dialog for each file. Do not request a writable directory from the integrated plugin.
