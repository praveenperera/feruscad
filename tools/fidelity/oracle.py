"""Read one synthetic artifact with Open CASCADE, without sewing or healing"""

import io
import json
import os
import sys
from pathlib import Path
from zipfile import ZipFile

import OCP
from OCP.Bnd import Bnd_Box
from OCP.BRep import BRep_Builder, BRep_Tool
from OCP.BRepAdaptor import BRepAdaptor_Curve
from OCP.BRepAlgoAPI import BRepAlgoAPI_Common, BRepAlgoAPI_Cut
from OCP.BRepBndLib import BRepBndLib
from OCP.BRepCheck import BRepCheck_Analyzer
from OCP.BRepFilletAPI import BRepFilletAPI_MakeFillet
from OCP.BRepGProp import BRepGProp
from OCP.BRepPrimAPI import BRepPrimAPI_MakeCylinder
from OCP.BRepTools import BRepTools
from OCP.GeomAbs import GeomAbs_Circle
from OCP.gp import gp_Ax2, gp_Dir, gp_Pln, gp_Pnt
from OCP.GProp import GProp_GProps
from OCP.IFSelect import IFSelect_RetDone
from OCP.IGESControl import IGESControl_Reader
from OCP.STEPControl import STEPControl_Reader
from OCP.TopAbs import (
    TopAbs_EDGE,
    TopAbs_FACE,
    TopAbs_SHELL,
    TopAbs_SOLID,
    TopAbs_VERTEX,
)
from OCP.TopExp import TopExp_Explorer
from OCP.TopoDS import TopoDS, TopoDS_Shape


def read(path):
    if path.suffix == ".FCStd":
        with ZipFile(path) as archive:
            for name in archive.namelist():
                if name.endswith(".brp"):
                    shape = TopoDS_Shape()
                    BRepTools.Read_s(
                        shape, io.BytesIO(archive.read(name)), BRep_Builder()
                    )
                    if shape.IsNull():
                        raise ValueError("empty BREP")
                    yield shape
        return
    reader = IGESControl_Reader() if path.suffix == ".iges" else STEPControl_Reader()
    if reader.ReadFile(str(path)) != IFSelect_RetDone or not reader.TransferRoots():
        raise ValueError("no readable roots")
    yield reader.OneShape()


def parts(shape, kind, avoid=None):
    it = (
        TopExp_Explorer(shape, kind)
        if avoid is None
        else TopExp_Explorer(shape, kind, avoid)
    )
    while it.More():
        yield it.Current()
        it.Next()


def volume(shape):
    props = GProp_GProps()
    # changing the integration origin between edits introduces drift on trimmed faces
    plane = gp_Pln(gp_Pnt(0, 0, 0), gp_Dir(0, 0, 1))
    error = BRepGProp.VolumePropertiesGK_s(shape, props, plane, 1e-10, True, True)
    if error < 0:
        raise ValueError("volume integration failed")
    return props.Mass()


def bounds(shape):
    box = Bnd_Box()
    BRepBndLib.AddOptimal_s(shape, box, False, False)
    return box.Get()


def sound(shape):
    return (
        not shape.IsNull()
        and BRepCheck_Analyzer(shape).IsValid()
        and len(list(parts(shape, TopAbs_SOLID))) == 1
        and not any(parts(shape, TopAbs_FACE, TopAbs_SOLID))
        and all(BRep_Tool.IsClosed_s(s) for s in parts(shape, TopAbs_SHELL))
    )


def bore(case, box):
    x, y, z, u, v, w = box
    center = ((x + u) / 2, (y + v) / 2, (z + w) / 2)
    # keep the bottom of the new hole inside material, away from seams and voids
    start = {
        "torus": (0, 8, 0),
        "spring": (-5, 0, 8),
        "octant-cut": (-2, -1, 0),
        "quarter-cut": (-2, -1, 0),
        "cavity": (5.8, 5.8, 0),
        "void": (1, 1, 5),
        "cone-tip-hole": (1.7, 1.3, 15),
    }.get(case, center)
    height = 1.0 if case == "spring" else w - start[2] + 1
    axis = gp_Ax2(gp_Pnt(*start), gp_Dir(0, 0, 1))
    return BRepPrimAPI_MakeCylinder(axis, 0.25, height).Shape(), start


def round_bottom(shape, start):
    for raw in parts(shape, TopAbs_EDGE):
        edge = TopoDS.Edge_s(raw)
        curve = BRepAdaptor_Curve(edge)
        if curve.GetType() != GeomAbs_Circle:
            continue
        circle = curve.Circle()
        if (
            circle.Location().Distance(gp_Pnt(*start)) > 1e-6
            or abs(circle.Radius() - 0.25) > 1e-6
        ):
            continue
        fillet = BRepFilletAPI_MakeFillet(shape)
        fillet.Add(0.05, edge)
        fillet.Build()
        if fillet.IsDone() and sound(fillet.Shape()):
            return volume(fillet.Shape()) - volume(shape)
    return None


def edit(solid, case):
    tool, start = bore(case, bounds(solid))
    cut = BRepAlgoAPI_Cut(solid, tool)
    common = BRepAlgoAPI_Common(solid, tool)
    if not (
        cut.IsDone()
        and common.IsDone()
        and sound(cut.Shape())
        and sound(common.Shape())
    ):
        return None
    result = {
        "removed": volume(solid) - volume(cut.Shape()),
        "common": volume(common.Shape()),
        "fillet_delta": None,
    }
    try:
        result["fillet_delta"] = round_bottom(cut.Shape(), start)
    except (RuntimeError, ValueError):
        result["fillet_delta"] = None
    return result


def measure(path, case):
    roots = list(read(path))

    def all_of(kind, avoid=None):
        return [s for root in roots for s in parts(root, kind, avoid)]

    solids = all_of(TopAbs_SOLID)
    if not solids:
        raise ValueError("no solids")
    shells = all_of(TopAbs_SHELL)
    valid = all(BRepCheck_Analyzer(s).IsValid() for s in roots)
    report = {
        "valid": valid,
        "solids": len(solids),
        "faces": len(all_of(TopAbs_FACE)),
        "shells": len(shells),
        "open_shells": sum(not BRep_Tool.IsClosed_s(s) for s in shells),
        "loose_faces": len(all_of(TopAbs_FACE, TopAbs_SOLID)),
        "edge_mm": max(
            BRep_Tool.Tolerance_s(TopoDS.Edge_s(e)) for e in all_of(TopAbs_EDGE)
        ),
        "vertex_mm": max(
            BRep_Tool.Tolerance_s(TopoDS.Vertex_s(v)) for v in all_of(TopAbs_VERTEX)
        ),
        "volume": sum(map(volume, solids)) if valid else None,
        "bounds": sorted(map(bounds, solids)),
        "edits": [],
    }
    for solid in solids:
        try:
            result = edit(solid, case)
        except (RuntimeError, ValueError):
            result = None
        report["edits"].append(result)
    return report


if __name__ == "__main__":
    if OCP.__version__ != "7.9.3.1":
        sys.exit("requires OCP 7.9.3.1")
    if len(sys.argv) > 1:
        # native readers print progress to stdout, keep JSON on a separate descriptor
        output = os.fdopen(os.dup(1), "w")
        os.dup2(2, 1)
        json.dump(measure(Path(sys.argv[1]), sys.argv[2]), output, allow_nan=False)
        output.close()
