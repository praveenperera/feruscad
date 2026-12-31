# Notices

## Fusion and Inventor file conversion

FerusCAD uses [cadmpeg 0.7.17](https://github.com/cadmpeg/cadmpeg/tree/2b8884d9cf373f605963547cbb2cd374ba763e42)
by the cadmpeg contributors under the [Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0).
The Inventor and Fusion record layouts adapt the contributors’ [format notes](https://github.com/cadmpeg/cadmpeg/tree/2b8884d9cf373f605963547cbb2cd374ba763e42/docs/formats)
under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
The Fusion layouts also use measurements of the contributors’ CC0 Fusion corpus.
FerusCAD uses fewer record types and generates new topology, placement,
browser and result records for fixed solids.

Class identifiers, revisions and base classes use measurements of
[NIST CTC01](https://github.com/cadmpeg/cadmpeg/blob/2b8884d9cf373f605963547cbb2cd374ba763e42/corpus/nist-pmi/README.md)
from the National Institute of Standards and Technology (LicenseRef-NIST-PD).
No reference model is included.

Autodesk, Fusion and Inventor identify file formats. Autodesk, NIST and
the cadmpeg contributors do not endorse or certify this conversion.

## FreeCAD assembly joints

The records and property names for FreeCAD joints adapt the `cadmpeg-codec-freecad` crate of
[cadmpeg](https://github.com/cadmpeg/cadmpeg/tree/71c68fb86c24df517affbbd4332b94ee3fc9c56c)
by the cadmpeg contributors under the [Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0).
FerusCAD changed them to also write joints, to read them from a stream and to refuse incomplete ones.

## SOLIDWORKS and Inventor assembly records

The assembly codecs adapt Apache-2.0 code from the cadmpeg contributors in
[cadmpeg/cadmpeg at 71c68fb86c24df517affbbd4332b94ee3fc9c56c](https://github.com/cadmpeg/cadmpeg/tree/71c68fb86c24df517affbbd4332b94ee3fc9c56c).
The workspace uses cadmpeg dependencies at version 0.7.17.

- FerusCAD adapts the `cadmpeg-codec-sldprt` component, mate and face records
  to write assemblies and equations from rebuilt parts and check each saved face reference.
- FerusCAD adapts the `cadmpeg-codec-inventor` document links, occurrence matrices
  and constraint records to write matching assembly and part documents and check
  their identities, geometry and parameters on readback.

See the [Apache License 2.0](LICENSE). The SOLIDWORKS and Inventor names
identify the target applications. No vendor validation is implied.
