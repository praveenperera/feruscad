# Native assembly guides · P1/P4 acceptance

A maker should be able to print the parts, buy the hardware and follow the checked order from one optional guide. The [adjustable phone stand](../tests/fixtures/assembly-guide/adjustable-phone-stand/) is the first acceptance case.

Generate the guide from the same evaluated design, placements, mates, hardware specifications, procedure and verification report used for export. Regenerate it when any of those inputs change. The JSON snapshots below are expected results for tests only. Generation must work with those files removed.

## What a guide must show

1. Identify the design and evaluated sizes. Show each printed part once with its bed face and rotation. Keep reference parts in the assembly and off the print plate.
2. Show a labeled exploded overview. Give every instance a distinct callout, including identical washers. Each leader must reach the right part. Repeat the same numbers in the inventory and illustrations.
3. List purchased hardware by specification and quantity. Include thread and under-head length for the stand bolt, washer bore, outside diameter and thickness, and locknut thread, height and width across flats. List each tool with its size and the fastener it fits.
4. Show the initial base, then one numbered instruction and illustration per insertion. Highlight the incoming part, its direction of travel and its seat among the parts already installed. Keep later parts out of the way. Show applicable tools and any unresolved questions at the step where they matter.
5. Offer a downloadable `application/pdf` file for the same build. Open it offline and compare the sizes, illustrations, labels, order, print orientations, shopping list, tools, provenance and warnings with the guide. Text must be selectable and callouts readable at page size, without clipping or overlapping labels. An earlier PDF must never appear current after a change or failed build.

## Version 1 comparison data

[The narrow snapshot](../tests/fixtures/assembly-guide/adjustable-phone-stand/narrow.json) defines the required fields and types for this case. It is a projection for comparison, separate from the existing CLI response. Compare JSON values ignoring object key order. Preserve array order. Use millimetres and degrees, with numeric dimensions within 0.001 of the expected value. Compare stock choices, quantities, identifiers and flags exactly.

| Field | Rule |
| --- | --- |
| `version`, `sizes` | Version 1 and resolved CLI values, including defaults. Lengths and angles carry units. |
| `parts`, `part_counts` | Keep design order and CLI `name` and `role`. Join to `parts.json` by `id`. Count each `printed` or `reference` instance once. The one-based position gives its `callout`. |
| `parts[].print` | For printed parts only, the authored local rotation before bed placement. Apply it to the original solid independently of its assembly pose. Exported meshes may already include this rotation. |
| `parts[].offset_mm` | Add this XYZ vector to the assembled position for the exploded view only. Preserve the checked transforms and motion paths. |
| `report` | Copy `report.procedure_coverage` and project the matching `report.answers` order entry to `id`, `verdict` and `excepted`. Preserve warnings and limitations alongside the guide. |
| `steps` | One-based array position gives the step number. Each `part` resolves by name to its callout. Keep the supplied direction of travel and stroke. The start is the final position minus `distance_mm` times the direction unit vector. Generate `instruction` from the current facts. |
| `stack` | Axial order from bolt head to retainer, independent of insertion order. |
| `hardware` | Group purchased instances by full specification in first occurrence order. Each name belongs to one row and `quantity` equals the length of its `parts`. Keep unidentified items separate. |
| `shopping_list`, `tools` | Resolve zero-based hardware row indices to sized purchase lines with quantities. List only identified purchases. Resolve each tool by part name and show its kind, size, source and basis. |
| `missing_information` | Each entry identifies a missing fact by `code`, affected `parts` and one-based `step`. Omit unknown values and explain the flags in plain language. |

### Evidence and limits

`provenance` groups field paths by source. Paths through arrays apply to each row. Hardware rows group facts directly under the same two tags. Tools carry their own `source`. Verification results retain their CLI verdicts independently of these tags.

- **Supplied** means the author or hardware metadata states the fact. This includes evaluated expressions such as the length passed to `screw(.SocketHeadCap, .M6, length)`. The stand explicitly names its washer types and M6 locknut and sets thicknesses and hex dimensions. `reference(...)` alone says nothing about a purchase.
- **Inferred** means derived from those facts. Examples include washer diameters from ring geometry, stack order from coaxial seats, M6 coarse pitch and a 5 mm hex key from the socket head specification, and a 10 mm wrench from the locknut flats. Keep the basis visible. A nominal thread diameter alone cannot identify a drive.
- **Missing** means there is insufficient evidence. Every stand case flags `torque`, `thread_engagement` and `tool_clearance`. The smooth nut bore represents clearance. Bolt projection cannot establish thread engagement. Straight insertion checks cover neither driver swing nor wrench access. Never invent a setting, claim compression or certify tightening from these checks.

For this stand, require `base_parts = ["base"]`, nine steps matching `ordered_parts`, empty `unlisted_parts` and `short_stroke_steps`, and an unexcepted `holds` order answer. Unknown coverage (`null`), omitted parts, short strokes or a failed order cannot yield a fully checked procedure. Preserve rigid groups and resolve playback indices through the actual scene parts. No removal, holding strength or continuous tilt claim follows from these insertions.

## Phone stand refresh tests

Run `feruscad check stand.fcad --file cases.json --variant narrow --json` in the fixture directory. Substitute each variant below. Compare the generated guide with the matching snapshot where present.

| Variant | Clamp width (mm) | Arm thickness (mm) | M6 length (mm) | Step 7 stroke (mm) | Bolt exploded X offset (mm) |
| --- | ---: | ---: | ---: | ---: | ---: |
| `narrow` | 64 | 6 | 90 | 100 | −134 |
| `wide` | 74 | 6 | 100 | 110 | −149 |
| `thicker` | 64 | 8 | 100 | 110 | −148 |
| `wide-thick` | 74 | 8 | 110 | 120 | −163 |
| `threshold` | 65.8 | 6 | 90 | 100 | −134.9 |
| `above` | 65.81 | 6 | 100 | 110 | −144.905 |
| `incomplete` | 64 | 6 | 90 | 100 | −134 |

From left to right the hinge has the **bolt head → flat washer → left arm → 0.5 mm friction washer → clamp → 0.5 mm friction washer → right arm → flat washer → M6 locknut**. Each outer flat washer is 1.6 mm thick. The four printed parts go on the bed base down, left arm on its +X face, right arm on its −X face and clamp on its +Y back.

- Choose the shortest of 90, 100 and 110 mm covering `width + 2 × thickness + 2 × 0.5 + 2 × 1.6 + 6 + 2` mm. The final terms are the retainer height and a design allowance. Measure from under the head. The modeled head adds 6 mm to overall length.
- For this exploded drawing let `g = width / 8 + thickness / 2`. Leave the clamp fixed and lower the base 16 mm. Move the friction washers, arms and flat washers outward along X by `g`, `2g` and `3g` respectively. Shift the retainer right by `4g` and the bolt left by its under-head length plus `4g`.
- Change narrow → wide → thicker → narrow without editing any guide data. Recompute the sizes, part positions, offsets, BOM, shopping list, strokes, instructions and PDF together. Steps 1 and 5 state arm thickness, step 3 gives clamp width and tilt, and step 7 names the selected bolt. Keep counts, callouts, order and print rotations stable. Returning to narrow must reproduce the original comparison data.
- Set `incomplete=true`. The unidentified retainer still participates in checks and appears in the drawing. Keep its quantity, remove the locknut purchase and wrench, flag `hardware_spec` and `tool_size`, and stop at step 9 pending identification. Restoring the locknut clears only those two flags.

Guide generation imposes no part-count or mass caps. Keep the viewer declarative, with no JavaScript plugin API in `viewer.html` and no built-in AI reviewer. Preserve overlap, clearance, insertion and export-order checks. As a negative control, move the bolt step ahead of the clamp in a test copy. The descending clamp must clash with the shaft and block a verified export.
