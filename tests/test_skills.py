"""Offline negative controls for the two skill scripts."""
from pathlib import Path
import hashlib
import json
import runpy
import unittest
from unittest.mock import patch

root = Path(__file__).resolve().parents[1] / "skills"
flow_check = runpy.run_path(str(root / "business-flow/scripts/validate_flow.py"))["validate"]
review_check = runpy.run_path(str(root / "business-plan-review/scripts/validate_review.py"))["validate"]


def sha(data):
    return hashlib.sha256(data).hexdigest()


class Skills(unittest.TestCase):
    def setUp(self):
        entry = dict(component="reader", input="key", output="row", failure="error",
                     reason="lookup", current="read", target="read", action="reuse",
                     needs=["R"], refs=["E"])
        graph = dict(starts=["A"], ends=["B"], edges=[["A", "B", "ok"]])
        self.flow = dict(request="read", requirements={"R": "read"},
                         evidence={"E": dict(repo="demo", commit="a"*40, path="x",
                                             start=1, end=1, sha256=sha(b"read"))},
                         nodes={"A": entry, "B": dict(entry)}, gaps=[],
                         current=graph, target=dict(graph))
        self.plan = b'{"P":"read"}'
        item = dict(reason="because", check="test", refs=["E"], links=["P"], status="ok")
        self.raw = json.dumps(self.flow).encode()
        self.review = dict(flow_sha256=sha(self.raw), plan_sha256=sha(self.plan),
                           nodes={"A": item, "B": dict(item)},
                           edits={"P": dict(item, links=["A", "B"])},
                           tests={"R": "read it"}, verdict="pass")

    @patch("subprocess.check_output", return_value=b"read")
    def test_path(self, _):
        flow_check(self.flow, root)
        self.flow["target"]["edges"] = []
        with self.assertRaises(ValueError):
            flow_check(self.flow, root)

    @patch("subprocess.check_output", return_value=b"edited")
    def test_drift(self, _):
        with self.assertRaises(ValueError):
            flow_check(self.flow, root)

    def test_missing_edit(self):
        self.assertEqual(review_check(self.raw, self.plan, self.review), "pass")
        self.review["edits"].clear()
        with self.assertRaises(ValueError):
            review_check(self.raw, self.plan, self.review)

    def test_asymmetry(self):
        self.review["edits"]["P"]["links"].pop()
        with self.assertRaises(ValueError):
            review_check(self.raw, self.plan, self.review)

    def test_frozen(self):
        with self.assertRaises(ValueError):
            review_check(self.raw + b" ", self.plan, self.review)

    def test_false_pass(self):
        self.review["nodes"]["A"]["status"] = "wrong"
        with self.assertRaises(ValueError):
            review_check(self.raw, self.plan, self.review)
        self.review["verdict"] = "block"
        self.assertEqual(review_check(self.raw, self.plan, self.review), "block")

    def test_gaps(self):
        self.flow["gaps"] = ["unknown"]
        data = json.dumps(self.flow).encode()
        self.review["flow_sha256"] = sha(data)
        with self.assertRaises(ValueError):
            review_check(data, self.plan, self.review)
        self.review["verdict"] = "insufficient"
        self.assertEqual(review_check(data, self.plan, self.review), "insufficient")
