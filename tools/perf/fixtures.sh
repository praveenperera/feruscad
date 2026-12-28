#!/usr/bin/env bash
# run from the fresh input directory under the same limit as the timed commands
set -euo pipefail
ref=$1
root=$2
corpus=$3

cp "$root"/models/benchmarks/{filter-wheel,geared-drive-housing}.fcad .
cp "$root"/models/ladder/marble-track.fcad "$root"/crates/project/tests/fixtures/plate.fcad .
sed 's/part("plate", result)?/part("plate", result)?, reference("spare", cylinder(radius: 4mm, height: 5mm, at: (110mm, 0mm, 0mm))?)?/' plate.fcad > original.fcad
sed 's/height: 5mm/height: 6mm/' original.fcad > spare.fcad
sed '1i // Stock dimensions follow' original.fcad > comment.fcad

# local reference files only, checked before use
copy_fixture() {
    printf '%s  %s\n' "$2" "$corpus/$1" | sha256sum --check --status
    cp "$corpus/$1" "$3"
}
copy_fixture nist-pmi/inventor/INV_nist_ctc_01_asme1_2021.ipt c3716769b86d5fb7db9b65fa4c785c0f98db92258af0a801d544ab7d83251ec3 part.ipt
copy_fixture sldprt/extrude_two_dir_through_all.SLDPRT 7a78729edeb9a982fa0e99e6224c6f0070e0f644e47b8ab4e01251b71f04245e bracket.sldprt
copy_fixture nist-pmi/sldprt/nist_ftc_08_asme1_rc_sw1802.SLDPRT 9b09ab03fb01563c7809f104976b5a5b73a9075ea64db5af79dc487444f025a2 schema.sldprt
copy_fixture f3d/torus_outside.f3d af9986e4087ab3bba03790f2ac10669fcd96fbdbf2831b58b0e88fcf1aca7c3c torus.f3d

# 40,000 disjoint closed tetrahedra, 160,000 triangles
awk 'BEGIN {
    for (i=0; i<200; i++) for (j=0; j<200; j++) {
        x=i*2; y=j*2
        print "v",x,y,0; print "v",x+1,y,0; print "v",x,y+1,0; print "v",x,y,1
        print "f",a+1,a+3,a+2; print "f",a+1,a+2,a+4
        print "f",a+2,a+3,a+4; print "f",a+3,a+1,a+4
        a+=4
    }
}' > grid.obj
"$ref" convert grid.obj --unit mm -o grid.stl --json >/dev/null
"$ref" convert grid.stl --unit mm -o grid.3mf --json >/dev/null
"$ref" convert part.ipt -o part.step --json >/dev/null
[[ $(stat -c %s grid.stl) == 8000084 ]]
