Agents (`org.tunaos.Agents`) is TunaOS's AI assistant: a Rust GTK4/libadwaita app, shipped as a Flatpak on FlatPark and preinstalled by Ohio. Oh My Pi (`omp`) is its backend for sign-in and models. This file explains the general rules; for everything else, read the code and its module docs.

## Layout

The Cargo workspace is in `crates/`:

- `omp-rpc`: the client for `omp --mode rpc` (JSON lines on stdio). No GTK, no async runtime: process I/O runs on its own threads and its futures can be polled by glib's main context. The chat builds on its `Client` and `Event` stream, so keep it general.
- `agents-chat`: the chat's model without GTK: omp's agent events folded into a `Transcript`, and reply Markdown into blocks a label shows. Tested against `crates/omp-rpc/tests/fixtures/chat_*.transcript`.
- `agents-registry`: TunaOS's shared agent registry and the rules of the `default-agent` setting (which ids, which backend, what may be written). Pure logic.
- `agents-host`: running programs on the host from the sandbox (`flatpak-spawn --host`), PATH probing, `flatpak list`, GVariant strings, terminal choice. Blocking; call it off the main loop.
- `agents`: the app. Presentation only: it turns state into libadwaita widgets.

A decision a test would want to check belongs in a crate that can be tested without a display. Architecture decisions are recorded in `docs/adr/`.

## Shared contracts

These strings are shared with Tuna Desktop and Compass. Never rename them.

- Agent ids: `agents`, `claude-desktop`, `codex-desktop`, `antigravity` (desktop apps) and `omp`, `claude`, `codex`, `gemini`, `opencode`, `copilot`, `agy`, `crush`, `grok`, `pi` (CLIs). `crates/agents-registry/tests/registry.rs` pins them.
- `org.tuna.shell default-agent` (Tuna's, written with host `gsettings` when the host has the key) and `org.tunaos.Agents default-agent` (ours, elsewhere). The default is `""`: no agent, and every agent feature stays off. Only `""` or a registry id is ever written.
- `agents --prompt <text>` and `--new-window` are how the desktop opens Agents on a prompt.

## Rules

- **Opt-in.** Nothing AI is on until the user picks an agent. Never write a default other than `""`.
- **omp is the host's.** Sign-in stores credentials where the `omp` CLI finds them. Never bundle omp or read its credential files directly; go through RPC.
- **Never block the main loop.** Host commands go through `gio::spawn_blocking`; omp calls are futures.
- **No `unsafe`** (`unsafe_code = "forbid"`). Every crate uses `[lints] workspace = true`. Clippy's `all` group is denied; fix the code rather than adding `#[allow]`, and when an allow is right, scope it and say why.
- **Errors** are `thiserror` enums in library crates. Log through `tracing`, never `println!` except for CLI output (`--version`).
- **Absence** is `Option`, not a sentinel, unless an external format fixes the sentinel (the setting's `""`).
- **HIG.** libadwaita widgets (`AdwPreferencesDialog`, `AdwAlertDialog`, `AdwToolbarView`), Header Case for buttons and titles, sentence case for descriptions, `…` for buttons that open more input, tooltips on icon-only buttons, a confirmation only for irreversible actions (signing out deletes a credential).
- **Strings** are English and not translated yet. Keep each sentence whole, with `format!` placeholders, so moving to gettext stays mechanical.

## Tests

- `omp-rpc` is tested against `fake-omp` (`src/bin/fake-omp.rs`), which replays `tests/fixtures/*.transcript`. Fixtures captured from the real omp say so in their header and name the version; scrub account labels and emails. Never complete a real sign-in or sign out a real account to make a fixture.
- A new omp behaviour the client depends on gets a transcript and a test in the same change.

## Checks

`just check` runs what CI runs: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`. On a host without GTK 4/libadwaita headers, run it in the GNOME SDK: `just sdk check`. Run `just validate` after touching `data/`.

## Working alongside Hive

This repository is worked by Hive, an automated agent fleet that claims issues labelled `stage/010-actionable` + `approved-direction`. If you are an agent that is not Hive, feed and unblock that pipeline rather than running a parallel one. Canonical guidance: <https://github.com/tuna-os/.github/blob/main/AGENTS.md#working-alongside-hive>
