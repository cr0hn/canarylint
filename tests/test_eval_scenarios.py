"""Regression tests for the scenario evaluation's treatment of extra findings."""

import contextlib
import importlib.util
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch


SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "eval_scenarios.py"
spec = importlib.util.spec_from_file_location("eval_scenarios", SCRIPT)
evaluation = importlib.util.module_from_spec(spec)
spec.loader.exec_module(evaluation)


class ScenarioEvaluationTests(unittest.TestCase):
    def test_same_rule_at_unexpected_location_is_reported_as_extra(self):
        with tempfile.TemporaryDirectory() as root:
            scenario = Path(root) / "case"
            scenario.mkdir()
            (scenario / "expected.json").write_text(json.dumps({
                "scenario": "case",
                "description": "a finding and an unreviewed finding",
                "files": ["app.py"],
                "expected": [{"rule": "AGL101", "file": "app.py", "line": 3}],
                "must_not_report": [],
            }), encoding="utf-8")
            findings = [("AGL101", "app.py", 3), ("AGL101", "app.py", 9)]
            output = io.StringIO()
            with patch.object(evaluation, "SCENARIOS_DIR", root), \
                 patch.object(evaluation, "run_scanner", return_value=(findings, None)), \
                 contextlib.redirect_stdout(output):
                evaluation.main()
            self.assertIn("hit=1 miss=0 false=0 extra=1", output.getvalue())
            self.assertIn("extra: AGL101 app.py:9", output.getvalue())


if __name__ == "__main__":
    unittest.main()
