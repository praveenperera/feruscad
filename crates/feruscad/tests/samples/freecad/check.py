"""Opens documents in FreeCAD, checks what is in them, and changes sizes there

`cases.json` in the folder that FERUSCAD_CASES names says what each document has to be, as
tests/fcstd.rs writes it. The last line is `all good` when nothing is wrong. It is in Python because
FreeCAD has no other interface to its documents
"""

import json
import os

import FreeCAD
import Part


wrong = []


def tell(case, what):
    wrong.append(what)
    print(f"WRONG {case}: {what}")


def body(doc, name):
    """The one object with this label that nothing but a part or a body holds"""
    found = [
        own
        for own in doc.Objects
        if own.Label == name and hasattr(own, "Shape") and own.TypeId != "App::Part"
    ]
    assert len(found) == 1, f"{len(found)} objects are called {name}"
    return found[0]


def check_box(case, name, shape, wanted):
    box = shape.optimalBoundingBox(False)
    found = [box.XMin, box.YMin, box.ZMin, box.XMax, box.YMax, box.ZMax]
    if max(abs(a - b) for a, b in zip(found, wanted)) > 1e-5:
        tell(case, f"{name} has the box {found}, not {wanted}")


def check_solids(case, doc, wanted):
    for own in wanted:
        shape = body(doc, own["name"]).Shape
        name = f"{own['name']} "
        if shape.isNull() or not shape.isValid():
            tell(case, name + "is no valid shape")
            continue
        if len(shape.Solids) != 1 or len(shape.Shells) != own.get("shells", 1):
            tell(case, f"{name}has {len(shape.Solids)} solids and {len(shape.Shells)} shells")
        off = shape.Volume / own["volume"] - 1
        if abs(off) > own.get("slack", 1e-9):
            tell(case, f"{name}has a volume of {shape.Volume}, not {own['volume']}")
        if "box" in own:
            check_box(case, name, shape, own["box"])
        print(f"{case}: {name}volume {shape.Volume:.6f}, wanted {own['volume']:.6f}")


def recompute(case, doc):
    doc.recompute(None, True)
    for own in doc.Objects:
        if own.State != ["Up-to-date"]:
            tell(case, f"{own.Name} is {own.State}: {own.getStatusString()}")
    for sketch in doc.findObjects("Sketcher::SketchObject"):
        if sketch.solve() != 0:
            tell(case, f"{sketch.Name} has no solution")
        if sketch.ConflictingConstraints or sketch.RedundantConstraints:
            tell(case, f"{sketch.Name} has conflicting or redundant constraints")
        if sketch.MalformedConstraints or not sketch.FullyConstrained:
            tell(case, f"{sketch.Name} has bad constraints or is not fully constrained")


def change(case, doc, edit):
    """Does what a person does in a dialog of FreeCAD"""
    own = doc.getObject(edit["object"])
    if "constraint" in edit:
        kind, old = edit["constraint"]
        found = [
            i
            for i, one in enumerate(own.Constraints)
            if one.Type == kind and abs(one.Value - old) < 1e-9
        ]
        assert len(found) == 1, f"{own.Name} has {len(found)} constraints {kind} of {old}"
        own.setDatum(found[0], FreeCAD.Units.Quantity(edit["value"], FreeCAD.Units.Length))
    elif edit["property"] == "Edges":
        own.Edges = [(number, edit["value"], edit["value"]) for number, _, _ in own.Edges]
    else:
        setattr(own, edit["property"], edit["value"])


def check(folder, case):
    name = case["file"]
    doc = FreeCAD.openDocument(os.path.join(folder, name))
    recompute(name, doc)
    check_solids(name, doc, case["bodies"])
    types = [own.TypeId for own in doc.Objects]
    for kind, count in case["objects"].items():
        if types.count(kind) != count:
            tell(name, f"{types.count(kind)} objects of the type {kind}, not {count}")
    sketches = doc.findObjects("Sketcher::SketchObject")
    found = [[own.GeometryCount, own.ConstraintCount] for own in sketches]
    if found != case["sketches"]:
        tell(name, f"sketches with these elements and constraints: {found}")
    for part, wanted in case["places"].items():
        own = [own for own in doc.findObjects("App::Part") if own.Label == part][0]
        check_box(name, f"{part} in its place", Part.getShape(own), wanted)
    for edit in case["edits"]:
        change(name, doc, edit)
        recompute(name, doc)
        check_solids(f"{name} with {edit['object']} {edit['value']}", doc, edit["bodies"])
    # what FreeCAD saves again is the same model
    again = os.path.join(folder, "again-" + name)
    doc.saveAs(again)
    FreeCAD.closeDocument(doc.Name)
    doc = FreeCAD.openDocument(again)
    recompute(name, doc)
    check_solids(f"{name} saved again", doc, (case["edits"] or [case])[-1]["bodies"])
    FreeCAD.closeDocument(doc.Name)


def main():
    folder = os.environ["FERUSCAD_CASES"]
    with open(os.path.join(folder, "cases.json"), encoding="utf-8") as file:
        cases = json.load(file)
    for case in cases:
        try:
            check(folder, case)
        except Exception as error:  # the other documents still count
            tell(case["file"], repr(error))
    print(f"{len(wrong)} wrong" if wrong or not cases else "all good")


main()
