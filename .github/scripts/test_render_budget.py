import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import render_budget  # noqa: E402

SCENE = {"passes": 6, "draws": 6, "copies": 1, "instance_bytes": 3000, "allocations": 0, "ms": 10.0}


def scenes(**changes) -> dict:
    return {"glass_8": {**SCENE, **changes}}


class RenderBudgetTests(unittest.TestCase):
    def test_equal_budgets_pass(self) -> None:
        self.assertEqual(render_budget.compare(scenes(), scenes())[1], [])

    def test_a_seeded_regression_fails(self) -> None:
        _, failures = render_budget.compare(scenes(), scenes(passes=12))
        self.assertEqual(len(failures), 1)
        self.assertIn("passes 6 -> 12", failures[0])

    def test_fifteen_percent_is_the_line(self) -> None:
        self.assertEqual(render_budget.compare(scenes(instance_bytes=1000), scenes(instance_bytes=1150))[1], [])
        self.assertEqual(len(render_budget.compare(scenes(instance_bytes=1000), scenes(instance_bytes=1151))[1]), 1)

    def test_exactly_fifteen_percent_passes_despite_float_rounding(self) -> None:
        # 2880 * 1.15 == 3311.9999999999995 in floats; the limit is exact.
        self.assertEqual(render_budget.compare(scenes(instance_bytes=2880), scenes(instance_bytes=3312))[1], [])
        self.assertEqual(len(render_budget.compare(scenes(instance_bytes=2880), scenes(instance_bytes=3313))[1]), 1)

    def test_a_new_allocation_fails_from_zero(self) -> None:
        self.assertEqual(len(render_budget.compare(scenes(), scenes(allocations=1))[1]), 1)

    def test_time_is_reported_but_never_gated(self) -> None:
        lines, failures = render_budget.compare(scenes(), scenes(ms=500.0))
        self.assertEqual(failures, [])
        self.assertTrue(any("ms (not gated)" in line for line in lines))

    def test_a_missing_scene_fails_and_a_new_one_does_not(self) -> None:
        self.assertEqual(len(render_budget.compare(scenes(), {})[1]), 1)
        lines, failures = render_budget.compare({}, scenes())
        self.assertEqual(failures, [])
        self.assertTrue(any("new scene" in line for line in lines))

    def test_a_missing_or_invalid_head_counter_fails(self) -> None:
        for bad in ({"instance_bytes": None}, {"instance_bytes": -1}, {"instance_bytes": 1.5}, {"instance_bytes": True}):
            head = scenes(**bad)
            if bad["instance_bytes"] is None:
                del head["glass_8"]["instance_bytes"]
            with self.subTest(bad=bad):
                self.assertTrue(render_budget.compare(scenes(), head)[1])

    def test_a_missing_base_counter_fails(self) -> None:
        base = scenes()
        del base["glass_8"]["draws"]
        self.assertTrue(render_budget.compare(base, scenes())[1])

    def test_a_new_scene_must_be_complete_and_zero_is_valid(self) -> None:
        incomplete = {"fresh": {"passes": 1}}
        self.assertTrue(render_budget.compare({}, incomplete)[1])
        self.assertEqual(render_budget.compare(scenes(allocations=0, copies=0), scenes(allocations=0, copies=0))[1], [])
        self.assertEqual(render_budget.compare({}, {"fresh": {**SCENE, "copies": 0}})[1], [])

    def test_the_command_line_exit_status(self) -> None:
        with tempfile.TemporaryDirectory() as d:
            a, b = Path(d, "a.json"), Path(d, "b.json")
            a.write_text(json.dumps(scenes()))
            b.write_text(json.dumps(scenes(draws=60)))
            script = Path(render_budget.__file__)
            run = lambda x, y: subprocess.run([sys.executable, str(script), str(x), str(y)], capture_output=True).returncode
            self.assertEqual(run(a, a), 0)
            self.assertEqual(run(a, b), 1)


if __name__ == "__main__":
    unittest.main()
