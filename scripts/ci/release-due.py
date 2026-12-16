#!/usr/bin/env python3
"""Decides whether main has shipped anything since the last release, and what
version the next one is.

auto-release.yaml runs this daily. Adapted from tuna-os/compass. The last
release is the version in the workspace Cargo.toml: a bump commit moves it,
and the commit it lands in is tagged `v<version>`.

- If `v<version>` is not tagged yet, that version has never been released:
  the release is `initial`, of that version as it is, with no bump.
- Otherwise a release is due when a file that ends up in what users install
  changed since the tag: the app's crates, data/ (desktop file, metainfo,
  schema, icons), the Flatpak manifest, the lockfile and toolchain. Tests,
  examples, docs and CI do not make a release on their own.

The bump is `minor` when a commit in the range says it adds a feature
(`feat:`/`feat(...)` or `!:`/`BREAKING CHANGE`, the Conventional Commits
markers), else `patch`. A dispatch may ask for a level outright.

Prints `bump=<initial|patch|minor|major|none>`, `version=<X.Y.Z>` and
`reason=<sentence>`, also to $GITHUB_OUTPUT when set. `--selftest` checks the
rules without git.
"""

from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys

# Paths whose changes reach what users install.
SHIPPED_PREFIXES = (
    "crates/",
    "data/",
    "packaging/flatpak/",
)
SHIPPED_FILES = ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml")

# Inside those, what never ships.
NOT_SHIPPED = (
    re.compile(r"^crates/[^/]+/(tests|benches|examples)/"),
    # The replay omp the client's tests run against.
    re.compile(r"^crates/omp-rpc/src/bin/fake-omp\.rs$"),
    re.compile(r"\.md$"),
)

FEATURE = re.compile(r"^feat(\([^)]*\))?!?:")
BREAKING = re.compile(r"^[a-z]+(\([^)]*\))?!:|BREAKING[ -]CHANGE", re.MULTILINE)

LEVELS = ("patch", "minor", "major")
VERSION = re.compile(r'^version = "([0-9]+)\.([0-9]+)\.([0-9]+)"$')


def shipped(paths: list[str]) -> list[str]:
    """The paths in `paths` that reach what users install."""
    return [
        path
        for path in paths
        if (path.startswith(SHIPPED_PREFIXES) or path in SHIPPED_FILES)
        and not any(rule.search(path) for rule in NOT_SHIPPED)
    ]


def level(messages: list[str], requested: str) -> str:
    """The bump for commits with these full messages. Before 1.0 a breaking
    change is a minor bump, as SemVer's 0.y.z allows."""
    if requested in LEVELS:
        return requested
    if any(FEATURE.search(message) or BREAKING.search(message) for message in messages):
        return "minor"
    return "patch"


def bumped(version: str, bump: str) -> str:
    major, minor, patch = (int(part) for part in version.split("."))
    if bump == "major":
        return f"{major + 1}.0.0"
    if bump == "minor":
        return f"{major}.{minor + 1}.0"
    if bump == "patch":
        return f"{major}.{minor}.{patch + 1}"
    return version


def cargo_version(text: str) -> str:
    """The [workspace.package] version: the only unindented `version =` line."""
    for line in text.splitlines():
        found = VERSION.match(line)
        if found:
            return ".".join(found.groups())
    raise SystemExit("Cargo.toml names no X.Y.Z version")


def git(*args: str) -> str:
    return subprocess.run(
        ["git", *args], check=True, capture_output=True, text=True
    ).stdout


def decide(requested: str) -> tuple[str, str, str]:
    with open("Cargo.toml", encoding="utf-8") as cargo:
        current = cargo_version(cargo.read())
    tag = f"v{current}"
    if subprocess.run(["git", "rev-parse", "--verify", "--quiet", f"{tag}^{{commit}}"],
                      capture_output=True).returncode != 0:
        return "initial", current, f"{tag} (Cargo.toml's version) was never released"
    changed = shipped(git("diff", "--name-only", f"{tag}..HEAD").split())
    if not changed and requested not in LEVELS:
        return "none", current, f"nothing that ships changed since {tag}"
    messages = git("log", "--format=%B%x00", f"{tag}..HEAD").split("\x00")
    bump = level([message.strip() for message in messages if message.strip()], requested)
    return bump, bumped(current, bump), f"{len(changed)} shipped file(s) changed since {tag}"


def selftest() -> None:
    checks = [
        (shipped(["crates/agents/src/window.rs"]) == ["crates/agents/src/window.rs"], "app code ships"),
        (shipped(["crates/omp-rpc/tests/client.rs"]) == [], "tests do not"),
        (shipped(["crates/omp-rpc/tests/fixtures/login.transcript"]) == [], "test fixtures do not"),
        (shipped(["crates/omp-rpc/src/bin/fake-omp.rs"]) == [], "the fake omp does not"),
        (shipped(["crates/a/benches/x.rs", "crates/a/examples/b.rs"]) == [], "benches and examples do not"),
        (shipped(["docs/releasing.md", "AGENTS.md", "packaging/flatpak/README.md"]) == [], "docs do not"),
        (shipped([".github/workflows/ci.yml", "scripts/ci/release-due.py", "justfile"]) == [], "CI does not"),
        (shipped(["packaging/flatpak/org.tunaos.Agents.yml"]) != [], "the Flatpak manifest does"),
        (shipped(["data/org.tunaos.Agents.gschema.xml"]) != [], "the schema does"),
        (shipped(["Cargo.lock"]) == ["Cargo.lock"], "a dependency update does"),
        (level(["fix: a thing"], "auto") == "patch", "a fix is a patch"),
        (level(["Scaffold the chat window"], "auto") == "patch", "an unmarked commit is a patch"),
        (level(["fix: a", "feat(chat): b"], "auto") == "minor", "a feature is a minor"),
        (level(["refactor!: drop x"], "auto") == "minor", "a breaking change before 1.0 is a minor"),
        (level(["chore: x\n\nBREAKING CHANGE: y"], "auto") == "minor", "a breaking footer too"),
        (level(["fix: a"], "major") == "major", "a requested level wins"),
        (level(["featurette: no"], "auto") == "patch", "only the feat marker counts"),
        (bumped("0.1.0", "patch") == "0.1.1", "patch bumps the last part"),
        (bumped("0.1.3", "minor") == "0.2.0", "minor resets patch"),
        (bumped("0.4.2", "major") == "1.0.0", "major resets both"),
        (cargo_version('[workspace.package]\nversion = "0.3.1"\n'
                       'serde = { version = "1" }\n') == "0.3.1", "the workspace version is read"),
    ]
    failed = [name for ok, name in checks if not ok]
    for name in failed:
        print(f"FAIL: {name}", file=sys.stderr)
    if failed:
        raise SystemExit(1)
    print(f"selftest: {len(checks)} checks ok")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--bump", default="auto", choices=("auto", *LEVELS))
    parser.add_argument("--selftest", action="store_true")
    args = parser.parse_args()
    if args.selftest:
        selftest()
        return
    bump, version, reason = decide(args.bump)
    lines = [f"bump={bump}", f"version={version}", f"reason={reason}"]
    print("\n".join(lines))
    output = os.environ.get("GITHUB_OUTPUT")
    if output:
        with open(output, "a", encoding="utf-8") as out:
            out.write("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
