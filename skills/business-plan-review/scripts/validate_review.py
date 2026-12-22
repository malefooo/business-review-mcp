"""Check a bidirectional review against the frozen inputs, without executing them."""
import hashlib
import json
import sys
from pathlib import Path


def check(ok, message):
    if not ok:
        raise ValueError(message)


def validate(flow_bytes, plan_bytes, review):
    for name, data in [("flow", flow_bytes), ("plan", plan_bytes)]:
        check(hashlib.sha256(data).hexdigest() == review[name + "_sha256"], name + " changed")
    flow, plan = json.loads(flow_bytes), json.loads(plan_bytes)
    nodes, edits = review["nodes"], review["edits"]
    check(plan and plan.keys() == edits.keys(), "missing or extra edit")
    check(flow["nodes"].keys() == nodes.keys(), "incomplete node review")
    check(flow["requirements"].keys() == review["tests"].keys(), "requirement coverage")
    for item in [*plan.values(), *review["tests"].values()]:
        check(isinstance(item, str) and item.strip(), "empty plan or test")
    verdict = "insufficient" if flow["gaps"] else "pass"
    for group, other in [(nodes, edits), (edits, nodes)]:
        for key, item in group.items():
            links, status = item["links"], item["status"]
            check(status in ("ok", "reuse", "missing", "wrong", "extra", "unknown"), key)
            check(isinstance(links, list) and set(links) <= other.keys(), key + " links")
            check(all(key in other[x]["links"] for x in links), key + " asymmetric")
            check(item["reason"].strip() and item["check"].strip(), key + " explanation")
            check(set(item["refs"]) <= flow["evidence"].keys(), key + " evidence")
            if status != "unknown":
                check(item["refs"] or (group is nodes and flow["nodes"][key]["action"] == "add"),
                      key + " unsupported")
            if status == "ok":
                check(links, key + " no counterpart")
            if status == "reuse":
                check(group is nodes and flow["nodes"][key]["action"] in ("verify", "reuse"),
                      key + " reuse conflicts with required change")
            if status in ("missing", "wrong", "extra"):
                verdict = "block"
            elif status == "unknown" and verdict == "pass":
                verdict = "insufficient"
    check(verdict == review["verdict"], "inconsistent verdict")
    return verdict


if __name__ == "__main__":
    if len(sys.argv) != 4:
        sys.exit("usage: validate_review.py flow.json plan.json review.json")
    flow, plan, review = [Path(p).read_bytes() for p in sys.argv[1:]]
    print("Structure valid. Business verdict =", validate(flow, plan, json.loads(review)))
