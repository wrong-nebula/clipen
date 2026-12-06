"""Unit and integration tests for the Clipen cross-engine goal planner."""

from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

from gateway import EXAMPLE, GoalPlanner, find_engine_binary


class GoalPlannerTests(unittest.TestCase):
    def test_backward_plan_only_skips_unrelated_and_preserves_revision(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            planner = GoalPlanner(Path(tmp))
            products = {
                **EXAMPLE["products"],
                "unused_badge": {
                    "engine": "clipen",
                    "code": 'c = circle(10, at=(20,20)) | fill("#fff")',
                    "output": "unused.svg",
                },
            }
            plan = planner.achieve({"goals": ["poster"], "products": products, "plan_only": True})
            self.assertTrue(plan["plan_only"])
            self.assertEqual(plan["revision"], 0)
            self.assertEqual(plan["plan"], ["profile", "solid", "poster"])
            self.assertNotIn("unused_badge", plan["plan"])

    def test_live_clipen_execution_receipts_and_incremental_cache(self) -> None:
        if find_engine_binary("clipen") is None:
            self.skipTest("native clipen binary not built yet")
        with tempfile.TemporaryDirectory() as tmp:
            planner = GoalPlanner(Path(tmp))
            req = {
                "goals": ["badge_ai", "badge_png", "profile_forma"],
                "products": {
                    "badge_ai": {
                        "engine": "clipen",
                        "code": 'artboard(w=120, h=80, units="mm", bg="#0d1322"); card = rect(90, 50, at=(15,15)) | fillet(all, 10, shape="inverted") | fill(linear((15,15),(105,65),"#38bdf8","#7c3aed"));',
                        "output": "badge.ai",
                    },
                    "badge_png": {
                        "engine": "clipen",
                        "code": 'artboard(w=120, h=80, units="mm", bg="#0d1322"); card = rect(90, 50, at=(15,15)) | fillet(all, 10, shape="g2") | fill("#76e891");',
                        "output": "badge.png",
                        "png_size": [240, 160],
                    },
                    "profile_forma": {
                        "engine": "clipen",
                        "code": 'artboard(w=120, h=80, units="mm"); coords("cad"); origin("center"); plate = rect_center(80, 50) | fillet(all, 8, shape="g2") | diff(circle(10), at=(0,0)) | fill("#38bdf8");',
                        "output": "profile.forma",
                    },
                },
            }
            r1 = planner.achieve(req)
            self.assertEqual(r1["revision"], 1)
            self.assertEqual(set(r1["ran"]), {"badge_ai", "badge_png", "profile_forma"})
            self.assertEqual(r1["products"]["badge_png"]["png_size"], [240, 160])
            ai_data = Path(r1["products"]["badge_ai"]["path"]).read_bytes()
            self.assertIn(b"application/vnd.adobe.illustrator", ai_data)
            self.assertIn(b"/ShadingType 2", ai_data)
            forma_src = Path(r1["products"]["profile_forma"]["path"]).read_text(encoding="utf-8")
            self.assertIn("extrude2d", forma_src)

            # Second identical call reuses all 3 cached products
            r2 = planner.achieve({"goals": ["badge_ai", "badge_png", "profile_forma"]})
            self.assertEqual(r2["ran"], [])
            self.assertEqual(len(r2["reused"]), 3)


if __name__ == "__main__":
    unittest.main()
