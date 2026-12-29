# Certificates

A check reports that two parts keep their gap, but the reader has to trust the program. A certificate contains a proof that a separate program can verify
from the exported files alone. Use one when you receive parts from others, or when you want to be sure that an error in the engine
did not go unnoticed.

```sh
feruscad export box.fcad --out out/box --certificate out/box/certificate.json   # the files and the certificate
feruscad-check certificate out/box out/box/certificate.json                     # verifies every claim independently
```

Certificates are only computed with `--certificate`, so the usual checks take as long as before. `check` accepts the option too, and writes the
certificate for the files that an export of the same model would have.

## What is certified

The certificate identifies every mesh and position in `parts.json`, including reference meshes in `assembled/`. A vertex
is the exact value of the numbers in the file.

| Claim | For | Meaning |
| --- | --- | --- |
| `clearance` | each `clearance` of a design | The parts are nowhere closer than the minimum gap that the fit allows, which is 0.02 mm below the one it names or as `within` specifies. With `pulled`, this applies to the second part after that move |
| `no_overlap` | every two printed pieces that are not pressed together | They share no material, or moving the second one by 0.001 mm or less separates them. That tolerance allows contact, because 32-bit files cannot represent an exact zero gap |
| `contact` | each `rests_on` | The same, and at some point the two are at most 0.001 mm apart, or as far as `within` specifies |

A fit can include a reference part. If no fit covers a pair with a reference part in its finished position, the certificate lists that pair as
`unsupported`. A gap after a pull covers only the moved position.

Each claim has one of three distinct outcomes:

- `certified` includes a proof that the claim holds
- `refuted` includes a witness that it does not: a ball that lies inside both parts, or two points that are too close. For a contact it
  can also be a proof that the parts are apart
- `unsupported` includes a reason. The certificate then gives no information on whether the claim holds

`feruscad` marks a claim as certified or refuted only after the code of `feruscad-check` has accepted its witness, read back from the text of
the certificate and the bytes of the files. A rejected witness makes the claim unsupported.

A certificate does not change the result or the exit status of a check. A design whose checks pass can have claims without a proof.

## The proof

Two parts are clear of each other when one of them can move infinitely far along a straight line without the two ever coming closer than the gap.
Their surfaces then never meet on that path, and at its end the parts are far apart. They therefore share no material at the start
either, which also rules out one part being entirely inside the other.

For parts that are next to each other, one separating plane proves it. A lid on its box or a pin in its hole has no such plane. In that case all
pairs of a triangle of one part and a triangle of the other are divided into cells, and each cell has its own plane:

- All vertices of its triangles of the first part are below the plane, and all those of the second part above it
- The distance between the highest of the first and the lowest of the second is at least the gap
- The direction of motion does not lead back through the plane, so what is above it stays there

`first_order` and `second_order` list all triangles of both parts, and a cell is a contiguous range of each. `steps` begins with one cell that contains all of
both. A step splits the topmost cell in two, or assigns it its plane. A split keeps both halves, so no pair can be omitted.

Parts that touch have no gap at the start. The second one first moves `freed_by_mm` along the direction, which is at most 0.001 mm, and the planes
apply to that displaced position.

## What `feruscad-check` proves again

`feruscad-check certificate FOLDER FILE.json` shares no code with the engine and performs no search. It reads `parts.json`, the STL files
of the parts and the certificate, and

- compares the checksums of the files with those in `parts.json` and in the certificate, and the positions of the parts
- refuses a surface that is not closed, a placement that deforms its part, and an unknown field or version
- checks that each list contains every triangle once, and that the splits and planes use up all cells
- evaluates the comparisons above for every vertex of every triangle
- reports two parts without a claim about them as a fault

Each number is stored as two bounds that are rounded outward, and a comparison counts only where the bounds are conclusive. Rounding can therefore make it
reject a claim that is true by a very small margin, but never accept a false one. No claim can specify a depth of more than 0.001 mm or a gap of
zero.

It prints each claim with `certified`, `refuted`, `unsupported` or `rejected`, which is a witness that proves nothing, followed by the
count of each. The exit status is 0 only when every claim is certified and nothing is missing. For a design with pairs of parts that no claim can
cover it is 1, and the output lists them.

A design with a single piece has no claims. Its certificate is empty, and passes.

## What is unsupported

| `reason` | When |
| --- | --- |
| `no_straight_way` | No straight path separates the parts, or none was found: links of a chain, interlocking hooks, a nut on its screw, a ball in its socket, a snap fit that is engaged |
| `too_many_pieces` | The proof would need more than 60000 steps |
| `too_close` | The gap is so close to its limit that rounding decides |
| `pressed` | A press fit, where parts share material on purpose |
| `body_of_part` | A fit about one body of a part that prints in place, because claims cover whole parts |
| `other_check` | A check of the finished object without a claim: gaps between bodies of one part, a gap on the sides only, paths, rests, play and motion |
| `no_files` | A part that has no files, as a check already reports |
| `stopped` | A step of the search failed |
| `not_confirmed` | `feruscad-check` did not accept the witness that was found |

The search tries the directions of `pulled`, the axes, the normals of the largest faces, and the direction from the center of one part to that of the
other. A pair that separates only in some other direction is reported as `no_straight_way` too. Specifying `pulled` for the fit can help.

Parts that touch along faces parallel to the direction of motion are difficult, because those faces never separate during the move. A lid without any play in
its box is such a pair.

## What a certificate does not cover

- That one part supports another against gravity along `down`, as in `rests_on`. A `contact` certificate proves that the parts touch within
  the stated gap and have no overlap deeper than the stated limit
- That a gap is not too wide. `clearance` in a check has an upper limit too, but the certificate has only the lower one
- Anything about parts on the bed, their bodies, walls, overhangs or motion
- Anything about the 3MF and STL files outside of `parts/`. `feruscad-check parts FOLDER` compares those
- That the parts are the intended ones. It binds the claims to the files and not to the model

## The fields of a certificate

```json
{"format": "feruscad-certificate", "version": 1, "unit": "mm",
 "parts": [{"id": "cup", "assembly_transform": [1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0], "bodies": [{"id": "cup", "sha256": "9f2c.."}]}, ..],
 "claims": [
  {"outcome": "certified", "claim": "clearance", "first": "cup", "second": "lid", "second_moved_mm": [0, 0, 0.5], "min_gap_mm": 0.28,
   "separation": {"kind": "pieces", "way": [0, 0, 1], "first_order": [4, 5, ..], "second_order": [0, 1, ..],
                  "steps": [{"split_first": 12}, {"plane": {"normal": [1, 0, 0], "offset_mm": -17.85}}, ..]}},
  {"outcome": "refuted", "claim": "no_overlap", "first": "cup", "second": "pin", "max_depth_mm": 0.001,
   "witness": {"center_mm": [3.5, 2, 2], "radius_mm": 0.499}},
  {"outcome": "unsupported", "about": "cup and ring ..", "parts": ["cup", "ring"], "reason": "no_straight_way", "text": ".."}
 ]}
```

A separation of kind `plane` has a `normal` and an `offset_mm`, and its direction is the normal. `normal` and `way` have length 1, within a billionth.
A triangle is identified by its index in the STL files of its part, which are read in sequence, starting at 0. Every version of the
format has its own number, and `feruscad-check` refuses unknown ones.
