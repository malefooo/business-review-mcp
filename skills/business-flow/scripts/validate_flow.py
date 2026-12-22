"""Validate the evidence and directed graphs. Emit a content digest on success."""
import argparse
import hashlib
import json
import re
import subprocess
from pathlib import Path


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def text(value):
    return isinstance(value, str) and bool(value.strip())


def validate(flow, root):
    nodes, evidence, needs = (flow[k] for k in ("nodes", "evidence", "requirements"))
    require(text(flow["request"]) and needs and nodes and evidence, "empty scope")
    require(all(text(v) for v in needs.values()), "empty requirement")
    require(isinstance(flow["gaps"], list) and all(text(x) for x in flow["gaps"]), "gaps")
    for key, e in evidence.items():
        repo, path, sha = e["repo"], e["path"], e["commit"]
        require(re.fullmatch(r"[A-Za-z0-9_-][A-Za-z0-9._-]*", repo)
                and re.fullmatch("[a-f0-9]{40,64}", sha)
                and not Path(path).is_absolute() and ".." not in Path(path).parts, key)
        folder = (root / repo).resolve()
        require(folder.parent == root.resolve(), "repo outside workspace")
        lines = subprocess.check_output(["git", "show", sha + ":" + path],
                                        cwd=folder).splitlines(True)
        a, b = e["start"], e["end"]
        require(1 <= a <= b <= len(lines), f"{key} lines")
        require(hashlib.sha256(b"".join(lines[a-1:b])).hexdigest() == e["sha256"],
                f"{key} evidence changed")
    covered = set()
    for key, n in nodes.items():
        require(re.fullmatch("[A-Za-z][A-Za-z0-9_]*", key), key)
        require(all(text(n[f]) for f in ("component", "input", "output", "failure", "reason")), key)
        require(n["action"] in ("add", "modify", "remove", "reuse", "verify"), key)
        require(n["needs"] and set(n["needs"]) <= needs.keys(), key + " requirements")
        require(set(n["refs"]) <= evidence.keys(), key + " reference")
        if n["action"] != "add":
            require(n["refs"] and text(n["current"]), key + " current evidence")
        else:
            require(n["current"] is None, key)
        if n["action"] != "remove":
            require(text(n["target"]), key + " target")
            covered.update(n["needs"])
        else:
            require(n["target"] is None, key)
    require(covered == needs.keys(), "unmapped requirement")
    for layer in ("current", "target"):
        g = flow[layer]
        ids = {k for k, n in nodes.items() if n[layer]}
        starts, ends = set(g["starts"]), set(g["ends"])
        require(starts and ends and (starts | ends) <= ids, layer + " endpoints")
        for a, b, condition in g["edges"]:
            require(a in ids and b in ids and text(condition), layer + " edge")
        for reverse, initial in [(False, starts), (True, ends)]:
            reached = set(initial)
            while True:
                step = {a if reverse else b for a, b, _ in g["edges"]
                        if (b if reverse else a) in reached}
                if step <= reached:
                    break
                reached.update(step)
            require(ids == reached, f"{layer} disconnected nodes {ids - reached}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("flow", type=Path)
    parser.add_argument("workspace", type=Path)
    args = parser.parse_args()
    data = args.flow.read_bytes()
    validate(json.loads(data), args.workspace)
    print(hashlib.sha256(data).hexdigest())
