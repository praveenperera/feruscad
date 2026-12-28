"""Offline Fusion boundary tests. The mock archive stores driving values only"""

import hashlib
import json
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace as NS
from unittest.mock import Mock, patch

core = NS(CustomEventHandler=object)
fusion = NS(
    Design=NS(cast=lambda product: product),
    FeatureHealthStates=NS(HealthyFeatureHealthState=0),
)
with patch.dict(
    sys.modules,
    {"adsk": NS(core=core, fusion=fusion), "adsk.core": core, "adsk.fusion": fusion},
):
    from PlateValidation import PlateValidation as api


class Parameter:
    def __init__(self, mm):
        self.value = mm / 10

    @property
    def expression(self):
        return f"{self.value * 10} mm"

    @expression.setter
    def expression(self, text):
        amount, unit = text.split()
        assert unit == "mm"
        self.value = float(amount) / 10


class Fusion:
    version = "mock"

    def __init__(self):
        self.importManager = self
        self.files = []
        self.computes = 0
        self.open = False
        self.fail = ""
        self.feature = NS(healthState=0, errorOrWarningMessage="broken feature")

    def createFusionArchiveImportOptions(self, filename):
        return Path(filename)

    def importToNewDocument(self, path):
        assert not self.open
        self.files.append(path.name)
        if self.fail == path.name:
            return None
        self.open = True
        self.params = {
            key: Parameter(mm) for key, mm in json.loads(path.read_text()).items()
        }
        self.params.update(half=Parameter(0), rounding=Parameter(0))
        design = NS(
            allParameters=NS(itemByName=self.params.get),
            computeAll=self.compute,
            timeline=NS(count=1, item=lambda i: NS(entity=self.feature)),
            rootComponent=NS(bRepBodies=NS(count=1, item=lambda i: NS(isSolid=True))),
            exportManager=self,
        )
        return NS(products=NS(itemByProductType=lambda name: design), close=self.close)

    def compute(self):
        self.computes += 1
        self.params["half"].value = self.params["width"].value / 2
        self.params["rounding"].value = self.params["fillet"].value
        return self.fail != "compute"

    def close(self, save):
        assert self.open and not save
        self.open = False
        return True

    def createFusionArchiveExportOptions(self, filename):
        assert filename.endswith(".f3d")
        return Path(filename)

    def createSTEPExportOptions(self, filename):
        assert filename.endswith(".step")
        return Path(filename)

    def execute(self, path):
        assert self.open
        self.files.append(path.name)
        if self.fail == path.name:
            return False
        values = {
            k: self.params[k].value * 10
            for k in ("width", "depth", "thickness", "fillet")
        }
        if self.fail == "stale" and path.name == "width.f3d":
            values["width"] = 60
        path.write_text(json.dumps(values))
        return True


class TestFusion(unittest.TestCase):
    def test_addin_request(self):
        app = Mock()
        with (
            tempfile.TemporaryDirectory() as folder,
            patch.object(core, "Application", NS(get=lambda: app), create=True),
            patch.object(api, "REQUEST", Path(folder) / "request"),
            patch.object(api.threading, "Thread") as thread,
            patch.object(api, "execute") as dispatch,
        ):
            api.run(None)
            thread.return_value.start.assert_called_once()
            api.REQUEST.write_text(folder)
            api.watch(app, Mock(wait=Mock(side_effect=[False, True])))
            app.fireCustomEvent.assert_called_once_with(api.EVENT, "")
            handler = app.registerCustomEvent.return_value.add.call_args.args[0]
            handler.notify(None)
            handler.notify(None)
            self.assertFalse(api.REQUEST.exists())
            self.assertEqual(dispatch.call_count, 1)
            self.assertEqual(dispatch.call_args.args, (app, Path(folder)))
            api.stop(None)
            app.unregisterCustomEvent.assert_called_once_with(api.EVENT)
            thread.return_value.join.assert_called_once()

    def simulate(self, fail="", missing=False):
        app = Fusion()
        app.fail = fail
        if fail == "timeline":
            app.feature.healthState = 2
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            values = {"width": 60, "depth": 40, "thickness": 10, "fillet": 3}
            if missing:
                del values["width"]
            (root / "input.f3d").write_text(json.dumps(values))
            api.execute(app, root, native_app_run=False)
            report = json.loads((root / "native.json").read_text())
            self.assertEqual(report["schema"], 2)
            self.assertEqual(
                report["sha256"],
                {
                    file.name: hashlib.sha256(file.read_bytes()).hexdigest()
                    for file in root.iterdir()
                    if file.suffix in {".f3d", ".step"}
                },
            )
            self.assertIs(report["native_app_run"], False)
            self.assertFalse(app.open)
            return app, report

    def test_all_reopens(self):
        app, report = self.simulate()
        self.assertTrue(report["ok"], report)
        self.assertEqual(len(report["sha256"]), 13)
        self.assertEqual(app.computes, 12)
        names = ["nominal", "width", "restored", "thickness", "limit", "accepted"]
        expected = ["input.f3d"]
        for name in names:
            expected.extend([name + ".f3d", name + ".f3d", name + ".step"])
        self.assertEqual(app.files, expected)
        self.assertEqual(
            [
                tuple(
                    row["reopened_mm"][key]
                    for key in ("width", "half", "thickness", "fillet", "rounding")
                )
                for row in report["states"]
            ],
            [
                (60, 30, 10, 3, 3),
                (72, 36, 10, 3, 3),
                (60, 30, 10, 3, 3),
                (60, 30, 12, 3, 3),
                (60, 30, 12, 4, 4),
                (60, 30, 12, 3, 3),
            ],
        )

    def test_failures(self):
        for fail, message in [
            ("input.f3d", "Cannot open"),
            ("missing", "Missing parameter"),
            ("compute", "Compute All failed"),
            ("timeline", "broken feature"),
            ("width.f3d", "Cannot export"),
            ("stale", "width reopen"),
            ("limit.step", "limit STEP"),
        ]:
            with self.subTest(fail=fail):
                _, report = self.simulate(fail, fail == "missing")
                self.assertFalse(report["ok"])
                self.assertIn(message, report["error"])
