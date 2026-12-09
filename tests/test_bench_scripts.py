import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "scripts"))
import bench_fetch  # noqa: E402
import eval_bench  # noqa: E402

P = os.sep + "cache" + os.sep + "c1" + os.sep + "pkg" + os.sep + "a.py"


def pos(expected="AGL102", line=50):
    return {"id": "c1", "kind": "positive", "expected": expected, "rule_family": "1xx",
            "files": [{"path": "pkg/a.py", "line": line}]}


def neg():
    return {"id": "c1", "kind": "negative", "expected": "none: fixed", "rule_family": "1xx",
            "must_not_report": ["AGL102"], "files": [{"path": "pkg/a.py", "line": None}]}


class ScoringTest(unittest.TestCase):
    def test_hit_within_tolerance(self):
        self.assertEqual(eval_bench.score_case(pos(), [("AGL102", P, 55)]), "hit")

    def test_miss_outside_tolerance_wrong_rule_or_file(self):
        self.assertEqual(eval_bench.score_case(pos(), [("AGL102", P, 56)]), "miss")
        self.assertEqual(eval_bench.score_case(pos(), [("AGL103", P, 50)]), "miss")
        self.assertEqual(eval_bench.score_case(pos(), [("AGL102", "/cache/c1/other.py", 50)]), "miss")

    def test_relative_path_matches(self):
        self.assertEqual(eval_bench.score_case(pos(), [("AGL102", "pkg/a.py", 50)]), "hit")

    def test_null_line_matches_any_line(self):
        self.assertEqual(eval_bench.score_case(pos(line=None), [("AGL102", P, 900)]), "hit")

    def sink_case(self, **kw):
        c = pos()
        c["files"] = [dict({"path": "pkg/a.py", "advisory_line": 1}, **kw)]
        return c

    def test_sink_line_beats_advisory_line(self):
        c = self.sink_case(sink_line=145)
        self.assertEqual(eval_bench.score_case(c, [("AGL103", P, 145)]), "miss")
        self.assertEqual(eval_bench.score_case(c, [("AGL102", P, 145)]), "hit")
        self.assertEqual(eval_bench.score_case(c, [("AGL102", P, 1)]), "miss")  # the old fix-hunk line no longer counts

    def test_sink_tolerance_default_is_3(self):
        c = self.sink_case(sink_line=145)
        self.assertEqual(eval_bench.score_case(c, [("AGL102", P, 148)]), "hit")
        self.assertEqual(eval_bench.score_case(c, [("AGL102", P, 149)]), "miss")
        self.assertEqual(eval_bench.score_case(c, [("AGL102", P, 149)], tolerance=4), "hit")

    def test_sink_line_list_and_null(self):
        c = self.sink_case(sink_line=[10, 200])
        self.assertEqual(eval_bench.score_case(c, [("AGL102", P, 199)]), "hit")
        self.assertEqual(eval_bench.score_case(c, [("AGL102", P, 100)]), "miss")
        self.assertEqual(eval_bench.score_case(self.sink_case(sink_line=None), [("AGL102", P, 900)]), "hit")

    def test_files_without_sink_line_are_context_when_case_is_audited(self):
        c = self.sink_case(sink_line=50)
        c["files"].append({"path": "pkg/b.py", "advisory_line": 7})
        pb = os.sep + "cache" + os.sep + "c1" + os.sep + "pkg" + os.sep + "b.py"
        self.assertEqual(eval_bench.score_case(c, [("AGL102", pb, 7)]), "miss")

    def test_legacy_line_still_used_without_sink_line(self):
        self.assertEqual(eval_bench.score_case(pos(line=50), [("AGL102", P, 55)]), "hit")
        self.assertEqual(eval_bench.score_case(pos(line=50), [("AGL102", P, 56)]), "miss")

    def test_negative_false_and_ok(self):
        self.assertEqual(eval_bench.score_case(neg(), [("AGL102", P, 7)]), "false")
        self.assertEqual(eval_bench.score_case(neg(), [("AGL401", P, 7)]), "ok")
        self.assertEqual(eval_bench.score_case(neg(), []), "ok")

    def test_new_is_a_gap(self):
        self.assertEqual(eval_bench.score_case(pos("new: poisoning"), []), "gap")

    def test_tally_separates_gaps_and_counts(self):
        rows = [(pos(), "hit"), (pos(), "miss"), (neg(), "false"), (pos("new: x"), "gap")]
        t = eval_bench.tally(rows)["1xx"]
        self.assertEqual((t["positives"], t["hits"], t["misses"], t["negatives"], t["false"], t["gaps"]),
                         (2, 1, 1, 1, 1, 1))


class ManifestTest(unittest.TestCase):
    def test_every_case_has_required_fields(self):
        cases = bench_fetch.load_manifest()
        self.assertEqual(len(cases), len({c["id"] for c in cases}))
        for c in cases:
            for key in ("id", "split", "kind", "expected", "rule_family", "files"):
                self.assertIn(key, c, c.get("id"))
            self.assertIn(c["split"], ("dev", "holdout", "holdout2"))
            self.assertIn(c["target"], ("app", "library"), c["id"])
            self.assertTrue(c["source"]["url"].startswith("https://"), c["id"])
            self.assertRegex(c["source"]["ref"], r"^[0-9a-f]{40}$", c["id"])
            self.assertTrue(c["files"] and all(f["path"] for f in c["files"]), c["id"])
            if c["kind"] == "negative":
                self.assertTrue(c["must_not_report"], c["id"])


if __name__ == "__main__":
    unittest.main()


class TargetAndSealTest(unittest.TestCase):
    def test_all_excludes_the_sealed_split_and_holdout2_is_selectable(self):
        cases = bench_fetch.load_manifest()
        self.assertFalse({c["split"] for c in bench_fetch.select(cases, "all")} & {"holdout2"})
        self.assertEqual({c["split"] for c in bench_fetch.select(cases, "holdout2")}, {"holdout2"})
        self.assertTrue(bench_fetch.select(cases, "holdout2"))

    def test_twins_share_split_and_target(self):
        by_id = {c["id"]: c for c in bench_fetch.load_manifest()}
        for c in by_id.values():
            if c.get("pair_of"):
                self.assertEqual((c["split"], c["target"]), (by_id[c["pair_of"]]["split"], by_id[c["pair_of"]]["target"]), c["id"])

    def test_holdout2_is_only_app_cases_and_big_enough(self):
        h2 = bench_fetch.select(bench_fetch.load_manifest(), "holdout2")
        self.assertEqual({c["target"] for c in h2}, {"app"})
        self.assertGreaterEqual(sum(c["kind"] == "positive" for c in h2), 40)
        self.assertGreaterEqual(sum(c["kind"] == "negative" for c in h2), 25)

    def test_target_counts(self):
        rows = [dict(pos(), target="app"), dict(neg(), target="app"), dict(pos(), target="library")]
        self.assertEqual(eval_bench.target_counts(rows),
                         {"app": {"positive": 1, "negative": 1}, "library": {"positive": 1, "negative": 0}})


class AuditedLabelsTest(unittest.TestCase):
    def test_every_positive_has_a_sink_line_and_every_advisory_line_is_kept(self):
        for c in bench_fetch.load_manifest():
            if c["kind"] != "positive":
                continue
            self.assertTrue(any("sink_line" in f for f in c["files"]), c["id"])
            for f in c["files"]:
                self.assertNotIn("line", f, c["id"])
                self.assertIn("advisory_line", f, c["id"])
