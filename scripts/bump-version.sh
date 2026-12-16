#!/bin/bash
# Moves every version source to X.Y.Z and commits it as "chore: bump to vX.Y.Z":
#   - the workspace Cargo.toml ([workspace.package] version; `agents
#     --version` reports it), and the workspace crates' entries in Cargo.lock;
#   - a new <release> at the top of the metainfo's <releases>, dated today.
#
# auto-release.yaml runs it, then tags the commit and starts release.yml.
# Usage: scripts/bump-version.sh X.Y.Z
set -euo pipefail

new="${1:?usage: scripts/bump-version.sh X.Y.Z}"
[[ "$new" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "not X.Y.Z: $new" >&2; exit 1; }

cd "$(dirname "${BASH_SOURCE[0]}")/.."
metainfo=data/org.tunaos.Agents.metainfo.xml

if ! git diff --cached --quiet; then
    echo "refusing to bump: the index has staged changes" >&2
    exit 1
fi
if grep -q "<release version=\"${new}\"" "$metainfo"; then
    echo "the metainfo already has a ${new} release" >&2
    exit 1
fi

# The `^version` anchor matches the [workspace.package] line alone; dependency
# versions are inline tables or indented.
sed -i "s/^version = \"[^\"]*\"/version = \"${new}\"/" Cargo.toml
# Only the workspace members' lock entries change; no other crate moves.
cargo update --workspace
# AppStream's <releases> is a history, newest first.
sed -i "0,/^\(\s*\)<releases>\$/s||&\n\1  <release version=\"${new}\" date=\"$(date -u +%F)\"/>|" "$metainfo"

grep -q "^version = \"${new}\"$" Cargo.toml || { echo "Cargo.toml was not updated" >&2; exit 1; }
grep -q "<release version=\"${new}\"" "$metainfo" || { echo "the metainfo was not updated" >&2; exit 1; }

git add Cargo.toml Cargo.lock "$metainfo"
git commit -q -m "chore: bump to v${new}"
echo "bumped to v${new}"
