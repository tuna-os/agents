# Releasing

A release is a `vX.Y.Z` tag. `.github/workflows/release.yml` builds it and
publishes a GitHub release with these assets (x86_64 only, as
tuna-os/compass ships):

| Asset | What it is |
| --- | --- |
| `Agents-x86_64.tar.xz` | The app's `/app` tree (`agents/bin`, `agents/share`), built by `flatpak-builder` against `org.gnome.Platform//51`. What FlatPark downloads. |
| `org.tunaos.Agents-x86_64.flatpak` | A single-file bundle: `flatpak install --user ./org.tunaos.Agents-x86_64.flatpak`. |
| `*.sha256` | One `sha256sum` line per asset. |

Before publishing, the workflow installs the bundle, runs `agents --version`
from it and from the tarball inside the GNOME 51 runtime, and checks both print
the tag's version.

## Cutting a release

1. On a branch, set the version in `Cargo.toml` (`[workspace.package]`) and run
   `cargo update -w` so `Cargo.lock` follows.
2. Add a `<release version="X.Y.Z" date="YYYY-MM-DD">` at the top of
   `<releases>` in `data/org.tunaos.Agents.metainfo.xml`, with a short
   description.
3. Merge it, then tag the merge commit and push the tag:
   ```sh
   git tag vX.Y.Z origin/main
   git push origin vX.Y.Z
   ```
   The workflow refuses a tag that disagrees with `Cargo.toml` or the
   metainfo's newest `<release>`.

To try the build without publishing, dispatch a dry run (the default for a
dispatch); the assets land as the run's `release-assets` artifact:

```sh
gh workflow run release.yml --ref <branch> -f dry_run=true
```

If publishing failed, re-run the failed jobs, or dispatch on the tag with
`-f dry_run=false`: it creates the release, or replaces the assets of one
that exists.

## FlatPark

FlatPark lists an app by downloading the developer's own release at install
time (extra-data) and unpacking it into `/app/extra`. Its entry lives in
`registry/org.tunaos.Agents/` of flatpark/flatpark, modelled on
`registry/org.tunaos.compass/`. Compass consumes one asset,
`Compass-x86_64.AppImage`; Agents is a GTK 4/libadwaita app, for which
FlatPark prefers a tarball on the GNOME runtime, so its entry consumes
`Agents-x86_64.tar.xz`.

The entry would contain:

- `flatpark.yml` (draft below).
- `org.tunaos.Agents.yml`: `runtime: org.gnome.Platform`, `runtime-version:
  "51"`, `sdk: org.gnome.Sdk`, `command: agents`, the `finish-args` of
  `packaging/flatpak/org.tunaos.Agents.yml` plus
  `--env=XDG_DATA_DIRS=/app/extra/agents/share:/app/share:/usr/share` (so
  GSettings finds the tarball's compiled schema), and one extra-data source
  between the `# BEGIN/END MANAGED EXTRA-DATA` markers: `filename:
  agents.tar.xz`, `only-arches: [x86_64]`, the release URL, `sha256` and
  `size`. At build time it installs `apply_extra`, the wrapper, and copies of
  the desktop file, metainfo and icons, because extra-data only arrives on the
  user's machine and exports must exist at build time.
- `apply_extra.sh`: `bsdtar --no-same-owner -xf agents.tar.xz`, check
  `agents/bin/agents` is executable, remove the tarball.
- `agents-wrapper`: `exec /app/extra/agents/bin/agents "$@"`.
- `resolve-update.sh`: Compass's resolver with `repo="tuna-os/agents"`, the
  asset name `Agents-x86_64.tar.xz` and `filename: "agents.tar.xz"`.

### Host omp, deliberately unsandboxed

Agents runs the host's `omp` through `flatpak-spawn --host`, which needs
`--talk-name=org.freedesktop.Flatpak`. That permission lets the app run any
command on the host as the user: Agents is effectively unsandboxed, and this
is deliberate. Sign-in has to land where `omp` in a terminal finds it, and omp
updates itself faster than a Flatpak could follow
(`packaging/flatpak/README.md`). FlatPark rejects the permission by default and
asks development tools not to build host bridges, so the entry must declare it
under `policy.dangerous_permissions` and `packaging` (`kind: host-command`), as
Compass does, and the reviewers may ask about it.

### Draft `flatpark.yml`

Kept here as a draft only; nothing is submitted to FlatPark without the
owner's approval.

```yaml
id: org.tunaos.Agents
name: Agents
summary: Sign in to model providers and choose your default coding agent
website: https://github.com/tuna-os/agents
source_url: https://github.com/tuna-os/agents
build:
  manifest: org.tunaos.Agents.yml
  branch: stable
  mode: extra-data
catalog:
  category: Development
  upstream_approved: true
  tags:
    - AI
    - Coding Agent
    - GNOME
update:
  command: ./resolve-update.sh
# The update sweep fetches this file from source_url's default branch and opens
# an issue when its finish-args or modules differ.
upstream:
  manifest: packaging/flatpak/org.tunaos.Agents.yml
policy:
  proprietary: false
  dangerous_permissions:
    # crates/agents-host
    - permission: --talk-name=org.freedesktop.Flatpak
      reason: >-
        Agents runs the host's omp through flatpak-spawn --host for provider
        sign-in, models and chat, so credentials land where omp in a terminal
        finds them. It also probes the host PATH for command-line agents, runs
        flatpak list and gsettings, and opens a terminal for omp login. The
        permission would let it run any command on the host.
packaging:
  - kind: host-command
    detail:
      en: "omp, the agents you start and the terminal for sign-in run on the host through flatpak-spawn, outside the sandbox."
```
