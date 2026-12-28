"""Fusion add-in for local archive round trips"""

import hashlib
import json
import math
import threading
from pathlib import Path

import adsk.core
import adsk.fusion

EVENT = "FerusCAD.PlateValidation"
REQUEST = Path.home() / ".feruscad-plate-request"
PLAN = json.loads(Path(__file__).with_name("plan.json").read_text(encoding="utf-8"))
_handler = None
_worker = None


def open_archive(app, path):
    manager = app.importManager
    options = manager.createFusionArchiveImportOptions(str(path))
    doc = manager.importToNewDocument(options)
    if not doc:
        raise RuntimeError(f"Cannot open {path.name}")
    return doc


def compute(doc, state, edits):
    design = adsk.fusion.Design.cast(
        doc.products.itemByProductType("DesignProductType")
    )
    if not design or not design.timeline.count:
        raise RuntimeError("No editable timeline")
    expected = {key: state[key] for key in ("width", "thickness", "fillet")}
    expected.update(depth=40, half=state["width"] / 2, rounding=state["fillet"])
    params = {key: design.allParameters.itemByName(key) for key in expected}
    for key, parameter in params.items():
        if not parameter:
            raise RuntimeError(f"Missing parameter {key}")
    for key, mm in edits.items():
        params[key].expression = f"{mm} mm"
    if not design.computeAll():
        raise RuntimeError("Compute All failed")
    healthy = adsk.fusion.FeatureHealthStates.HealthyFeatureHealthState
    for index in range(design.timeline.count):
        item = design.timeline.item(index).entity
        if hasattr(item, "healthState") and item.healthState != healthy:
            raise RuntimeError(f"Timeline {index}: {item.errorOrWarningMessage}")
    bodies = design.rootComponent.bRepBodies
    if bodies.count != 1 or not bodies.item(0).isSolid:
        raise RuntimeError("Expected one solid")
    # Fusion stores lengths in cm regardless of display units
    actual = {key: param.value * 10 for key, param in params.items()}
    for key, mm in expected.items():
        if not math.isclose(actual[key], mm, abs_tol=1e-6):
            raise RuntimeError(f"{key} is {actual[key]} mm, expected {mm}")
    return design.exportManager, actual


def export(manager, path):
    create = (
        manager.createFusionArchiveExportOptions
        if path.suffix == ".f3d"
        else manager.createSTEPExportOptions
    )
    if not manager.execute(create(str(path))) or not path.stat().st_size:
        raise RuntimeError(f"Cannot export {path.name}")


def digest(path):
    result = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(65536), b""):
            result.update(block)
    return result.hexdigest()


def execute(app, folder, *, native_app_run):
    report = {
        "schema": 2,
        "sha256": {},
        "app": "fusion",
        "version": app.version,
        "native_app_run": native_app_run,
        "ok": False,
        "states": [],
    }
    doc = None
    stage = "input"
    try:
        try:
            source = folder / "input.f3d"
            report["sha256"][source.name] = digest(source)
            doc = open_archive(app, source)
            for state in PLAN:
                name = state["name"]
                stage = f"{name} edit"
                manager, _ = compute(doc, state, state["edit"])
                stage = f"{name} save"
                saved = folder / f"{name}.f3d"
                export(manager, saved)
                if not doc.close(False):
                    raise RuntimeError("Close failed")
                doc = None
                report["sha256"][saved.name] = digest(saved)
                stage = f"{name} reopen"
                doc = open_archive(app, saved)
                manager, actual = compute(doc, state, {})
                stage = f"{name} STEP"
                step = folder / f"{name}.step"
                export(manager, step)
                report["sha256"][step.name] = digest(step)
                report["states"].append({"name": name, "reopened_mm": actual})
        finally:
            if doc and not doc.close(False):
                raise RuntimeError("Close failed")
        report["ok"] = True
    except Exception as exc:  # noqa: BLE001 - report all Fusion API failures to the waiting CLI
        report["error"] = f"{stage}: {exc}"
    # publish only after the last document has closed
    temp = folder / "native.tmp"
    temp.write_text(json.dumps(report, indent=2, allow_nan=False), encoding="utf-8")
    temp.replace(folder / "native.json")


class Handler(adsk.core.CustomEventHandler):
    def notify(self, args):
        if REQUEST.is_file():
            folder = Path(REQUEST.read_text(encoding="utf-8"))
            REQUEST.unlink()
            execute(adsk.core.Application.get(), folder, native_app_run=True)


def watch(app, stopped):
    # only the main thread may touch documents
    while not stopped.wait(1):
        if REQUEST.is_file():
            app.fireCustomEvent(EVENT, "")


def run(context):
    global _handler, _worker
    app = adsk.core.Application.get()
    _handler = Handler()
    app.registerCustomEvent(EVENT).add(_handler)
    stopped = threading.Event()
    thread = threading.Thread(target=watch, args=(app, stopped), daemon=True)
    _worker = stopped, thread
    thread.start()


def stop(context):
    global _handler, _worker
    if _worker:
        stopped, thread = _worker
        stopped.set()
        thread.join()
        _worker = None
    adsk.core.Application.get().unregisterCustomEvent(EVENT)
    _handler = None
