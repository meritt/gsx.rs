import json
import os
import subprocess
import sys
from pathlib import Path

PYTHON = {"python", "wheel"}
CONSUMERS = {"npm", "build", *PYTHON}
ALL = CONSUMERS | {"miri", "instructions", "fuzz", "native"}


def selected(paths):
    checks = set()
    for path in paths:
        if path.startswith("docs/") or path in {"AGENTS.md", "readme.md", ".editorconfig"}:
            continue
        if path.startswith(("packages/npm/", "crates/gsx-wasm/")) or path == ".nvmrc":
            checks.add("npm")
        elif path.startswith("packages/swift/") or path == "Package.swift":
            checks.add("build")
        elif path.startswith("packages/python/"):
            checks.update(PYTHON)
            if path == "packages/python/pyproject.toml":
                checks.add("npm")
        elif path.startswith("crates/gsx-ffi/"):
            checks.update({"build", "miri", "instructions", "fuzz", *PYTHON})
        elif path.startswith("crates/gsx-core/") and path != "crates/gsx-core/Cargo.toml":
            checks.update(CONSUMERS | {"instructions", "fuzz", "native"})
        else:
            return ALL
    return checks


def select(base):
    if base:
        try:
            subprocess.run(["git", "merge-base", "--is-ancestor", base, "HEAD"], check=True)
            paths = subprocess.check_output(["git", "diff", "--name-only", "--no-renames", "-z", base, "HEAD", "--"])
            return selected(paths.decode().split("\0")[:-1])
        except (subprocess.CalledProcessError, UnicodeError):
            pass
    return ALL


def verdict(needs):
    selection = needs["select"]
    if selection["result"] != "success":
        sys.exit(f"select: {selection['result']}")
    checks = set(json.loads(selection["outputs"]["jobs"]))
    if os.environ["GITHUB_REF"] == "refs/heads/main":
        checks = ALL - {"instructions"} | {"rebuild", "assemble"}
    if not checks <= needs.keys():
        sys.exit(f"Verdict is missing selected jobs: {', '.join(sorted(checks - needs.keys()))}")
    failures = []
    for job, result in needs.items():
        expected = "success" if job in checks or job in {"select", "test"} else "skipped"
        if result["result"] != expected:
            failures.append(f"{job}: {result['result']} (expected {expected})")
    if "wheel" in checks and os.environ["GITHUB_EVENT_NAME"] == "pull_request":
        platforms = Path(__file__).resolve().parents[2] / "xtask/wheel-platforms.txt"
        outputs = needs["wheel"]["outputs"]
        for platform in platforms.read_text(encoding="ascii").splitlines()[1:]:
            if outputs.get(platform) != "replayed":
                failures.append(f"wheel: missing replay result for {platform}")
    if failures:
        sys.exit("\n".join(failures))


if __name__ == "__main__":
    if sys.argv[1:] == ["verdict"]:
        verdict(json.loads(os.environ["NEEDS"]))
    else:
        checks = select(os.environ["BASE"])
        print(f"Selected: {', '.join(sorted(checks)) or 'workspace and policy'}")
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
            print(f"jobs={json.dumps(sorted(checks))}", file=out)
