# Motion clearance and contact certificates

`feruscad check model.fcad --certify-motion` asks for a certificate for each motion clearance
requirement. The command succeeds when the regular checks pass and every requested motion claim
is certified. Add `--json` to get the full proofs in `motion_certificates`. A design with no
motion requirements has an empty list. When checking variants or the ends of size ranges,
certification also applies to the builds that the command checks there.

A model can give one moving part and one stationary part to either requirement. Add the returned
requirement to the design's `requirements` list.

```fcad
slide_clearance(moving: drawer, still: guide, along: X, from: 0mm, to: 40mm, gap: 0.5mm)
turn_clearance(moving: lid, still: frame, around: Z, from: 10deg, to: 100deg, gap: 0.5mm)
```

For Rust models, call `Motion::certify_clearance(gap, Options::default())` for one motion or
`Design::certify_motion(Options::default())` for the design's motion requirements. The SDK
supports any number of participating parts and a signed drive ratio on each track. A certificate
accepted by `feruscad::motion_certificate::verify(&certificate)` proves the gap for its embedded
claim. To read a CLI proof into `motion_certificate::Certificate`, deserialize the `certificate`
field of a certified entry using `serde_json` with its `float_roundtrip` feature.

## Paths in Rust

`PathChain::certify_clearance` checks the whole path against each named obstacle
separately. Stationary obstacles may touch one another. `PathOutcome::Holds`
contains a `PathCertificate` with one proof per obstacle. To check a saved JSON
certificate, deserialize it with `float_roundtrip` enabled and call
`path.replay(&moving, &obstacles, gap, &certificate)` with the same starting solid,
obstacles in the same order and the same gap. Replay checks that each proof
matches the requested geometry and path. This covers the specified path alone.
An assembly order still needs its own checks.

## Replay and scope

Run `feruscad-check motion proof.json` on an individual certificate, including the
`certificate` object from a model check. The checker reads up to 16 MiB and exits with
status 0 on acceptance, 1 for an unreadable file, invalid JSON or a rejected proof, and
2 for a usage error. Invalid input has a diagnostic. A failed proof prints `rejected`.
The Rust entry points are
`feruscad_check::motion_certificate::{verify, verify_contact}`. Both use the embedded
geometry alone. Compare the meshes, names, tracks, ranges and gap with the intended model.
The checker tests edge closure for partitioned parts. It does not establish manifold
topology, freedom from self-intersections or identity with an exported file. A changed
claim may have a valid proof of its own.

| Request | Coverage |
| --- | --- |
| Single drive | A stationary part, fixed-direction slide or fixed-axis turn per part, in either traversal direction |
| Interleaved parts | Closed, edge-balanced triangle partitions whose full-depth prisms can be separated |
| Sequential path | Closed segments covering the unit interval, one drive per part on each segment |
| Positive clearance | At least the requested distance in mm between every pair, including co-moving and stationary parts |
| Zero clearance | Strict separation throughout |
| Contact | Nonpenetration and an upper gap bound at one supplied pose |
| Drive-position alignment and play, assembly order, removal and tool sweeps | No replay certificate. Design motion certification returns unsupported for drive-position checks |
| Simultaneous moves on one part, sampled paths, bent shapes, contact permissions during motion, joins, press fits, rest and climb | Unsupported |
| Exact curved surfaces, deformation and physical tolerances | Outside the claim |

## Covering a slot

An ordinary part represents the convex hull of all its vertices. A part with a
`partition` also lists `triangles` (triples of zero-based vertex indices), `hulls`
(nonempty groups of triangle indices) and an extrusion `axis` (0, 1 or 2).
Each facet must occur exactly once and every vertex must be used. Each triangle must
have nonzero area. For every directed edge, its reverse must occur equally often.
Endpoints match by exact coordinates, even across different vertex indices. Removing
the two caps of a cube leaves all eight vertices in use but fails this closure check.

The checker constructs each convex hull from the group's corners at both extremes
of the **whole part** along
that axis. Each triangle lies inside its prism. A ray from an interior point along the
axis reaches a boundary triangle with the same projection, so its prism contains the
interior point too. This prevents a false clearance for a body hidden inside a solid.

For example, a U-shaped guide extruded along Z can leave a central channel open even
when the guide's outer hull encloses the pin. After an inconclusive whole-hull search,
the SDK keeps convex parts whole. It tries splitting one concave part at a time into
single-triangle prisms, then all concave parts together. It tries Z, Y and X only if
the pair count fits the interval budget. Use `partitioned` for an explicit
cover. The checker consumes `pairs` in segment order, then lexicographic unordered part
order, then nested hull order with the second hull varying fastest. Each combination
requires a complete proof, even if two prisms coincide.

## Chaining motion

Use `feruscad::motion_certificate::certify(claim, options)` or supply the claim as JSON.

```sh
feruscad certify-motion path.json > proof.json
feruscad-check motion proof.json
```

`certify-motion` writes a proof only if it fits the checker's 16 MiB limit,
including the final newline. If the proof is larger, the command returns status 1
and prints a JSON error with status `unsupported`. Check the exit status before
you use the redirected output as a proof.

This example slides a point along X, then turns it about Z. Replace the vertex lists
with the full geometry of the parts for a solid clearance claim.

```json
{
  "range": [0, 1], "gap": 1,
  "parts": [
    {"name":"tip", "vertices":[[1,0,0]], "track":{"kind":"still"}},
    {"name":"post", "vertices":[[0,8,0]], "track":{"kind":"still"}}
  ],
  "segments": [
    {"range":[0,0.4], "tracks":[
      {"kind":"slide","direction":[1,0,0],"ratio":4}, {"kind":"still"}]},
    {"range":[0.4,1], "tracks":[
      {"kind":"turn","through":[0,0,0],"direction":[0,0,1],"ratio":90}, {"kind":"still"}]}
  ]
}
```

In a chain all base tracks are still. A stationary track takes only `{"kind":"still"}`.
Segment boundaries meet exactly from 0 to 1.
Local drive always runs from 0 to 1, so a ratio specifies the full signed travel
in mm along the stored slide vector or in degrees around the normalized turn axis.
Each increment acts in world space. The checker applies the previous endpoint
transform to every vertex with outward rounding before preparing the next segment.
There is no independent restart pose. An absent or empty segment list preserves the
original single-drive format. Existing SDK moves driven simultaneously by one parameter
keep their original semantics.

## Contact at a fixed pose

Run the same commands with a contact request or call `certify_contact([surface(&a),
surface(&b)], target_gap)` on placed solids. Each surface lists its triangles directly.
This small example uses two facets.

```json
{"surfaces":[[[[0,0,0],[4,0,0],[0,4,0]]],[[[1,1,0.125],[2,1,0.125],[1,2,0.125]]]],"target_gap":0.125}
```

The checker requires all corners of the two surfaces to lie on opposite closed sides
of a coordinate plane. The proof's `witnesses` field gives one of three kinds of evidence.

- For zero gap, two zero-based triangle indices select facets on that same plane.
  The checker uses exact two-dimensional orientation tests to prove the facets overlap.
  A shared point, a shared edge or two crossing edges suffice. Parallel facets can
  also prove a positive gap if their projections overlap and the exact distance
  between their planes is at most the target.
- A vertex can rest on a level facet or lie above it. For example,
  `{"triangles":[0,0],"corner":{"second":0}}` selects triangle 0 on each surface
  and corner 0 of the second triangle. Use `first` for a corner of the first triangle.
  The opposite triangle must have nonzero area and be perpendicular to the chosen
  axis. The checker tests exactly that the vertex projects inside the triangle or
  on its boundary and that the distance along the axis is at most the target.
- For positive gaps, two point records can instead give a `triangle` index, three
  barycentric `weights` in [0, 1] with exact sum one, and an approximate `point`.
  The checker encloses each weighted point with outward rounding. The supplied
  coordinates must lie in those intervals. Only the recomputed points determine
  the upper bound on distance, which must be at most the target. If the interval
  straddles the target, the checker compares squared distances exactly.

The search considers vertex-to-triangle and edge-to-edge pairs for meshes with at
most one million triangle pairs. Oblique support and sustained contact are outside
this check. A pose supplied separately carries no proof that a path ends there.

## How a span is proved

Before splitting a drive interval, the search tries wider gaps between the hulls at
the midpoint if the first plane leaves too little room for motion.
Each subinterval supplies a plane normal. At its midpoint the verifier projects every vertex
of both moved hulls onto that normal. The lowest projection of the second hull minus the highest
of the first gives a separation lower bound. The verifier then subtracts the largest possible
loss from the midpoint to either end.

- A slide uses its signed rate times its direction. The loss for both slides is bounded by the
  magnitude of their relative velocity projected along the normal, times the drive distance.
- For a turn, the speed of each point is bounded by the largest vertex radius times the absolute
  angular speed in radians. The verifier recomputes that radius from cross products with the
  normalized axis. A point cannot move farther than its arc length, so its projected movement
  is at most the radius times the angle traveled times the normal's length.

The checker encloses every arithmetic result by rounding outwards in binary64. It encloses sine
and cosine by quadrant reduction and a Taylor series with an explicit remainder. It checks both
serialized bounds against its recomputation, subtracts the loss conservatively, and compares with
the gap times the normal's length. Span endpoints must exactly meet in ascending order and cover
both ends of the range for every pair. Missing pairs, holes, overlaps, invalid numbers and bad
witnesses are rejected. The checker performs no geometry search.

## When a proof cannot be made

`Unsupported` identifies a track, claim or numeric input outside the subset. The checker accepts
finite coordinates, drive endpoints, rates and nonnegative gaps bounded in magnitude by one
million in their respective units. The default search examines at most 4,096 subintervals per
search attempt across all pairs and segments, and subdivides at most 24 times down any branch. A failed search returns
`NotClear`. It can report a drive value and a measured gap as a diagnostic when it finds a
possible violation. That diagnostic is separate from the independently verified clearance
proof. A time, work or precision limit also yields `NotClear`, so it never passes as certified.

The ordinary motion checks continue to use the existing geometry engine's whole-range search,
including support for types of motion and contact beyond this certificate format. That search
can supply a verdict without furnishing a proof that another program can replay.
