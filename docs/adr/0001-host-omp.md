# 1. The chat runs the host's omp through `flatpak-spawn --host`

- Status: accepted
- Date: 2026-12-16
- Issue: tuna-os/agents#3

## Context

Agents is a Flatpak. Its chat (#3) is a frontend for Oh My Pi (`omp --mode
rpc`), a coding agent: it reads files, edits them and runs commands. The
Flatpak could reach an omp in one of two ways:

1. **Host omp**: run the user's own omp on the host with
   `flatpak-spawn --host --watch-bus` (needs `--talk-name=org.freedesktop.Flatpak`).
2. **Bundled omp**: ship omp in the Flatpak and run it inside the sandbox.

Sign-in and model listing (#1) already use the host's omp, because
credentials must land where `omp` in the terminal finds them.

## Decision

The chat runs the **host's** omp, the same one sign-in uses, as
`omp --mode rpc --allow-home --approval-mode always-ask --cwd $HOME`
(`omp_rpc::CHAT_ARGS`, `omp_rpc::Launcher::chat`).

- One omp, one set of credentials, models, settings, extensions and saved
  sessions: a chat started in Agents can be resumed with `omp` in a
  terminal and the other way round.
- A coding agent confined to the sandbox would see only `~/.var/app` and the
  runtime, not the user's projects, toolchains or `PATH`: it could not do
  what users ask a coding agent to do. Giving the sandbox `--filesystem=home`
  plus host commands would be the host omp in all but name, with a stale copy.
- omp updates itself faster than a Flatpak release could follow.

Because the host omp has the user's full access, the chat never lets it act
silently: it always passes `--approval-mode always-ask` (omp's default is
`yolo`), so every tool that writes or runs something asks first, and the app
shows each `extension_ui_request` as a dialog whose dismissal is a refusal
(`crates/agents/src/dialogs.rs`). A request the app cannot show is declined,
never left waiting or approved.

The session list is read from omp's session folder
(`~/.omp/agent/sessions`), since RPC mode has no command that lists them;
the Flatpak gets read-only access to that folder only.

## Consequences

- Agents needs omp installed on the host. When it is missing the chat says
  so and how to install it; nothing else breaks.
- `--talk-name=org.freedesktop.Flatpak` is a sandbox escape. Everything run
  through it is a fixed program and argument list, never a shell string built
  from input (packaging/flatpak/README.md).
- A bundled, sandboxed omp stays possible later as a separate "confined"
  mode with its own credentials; it would not replace this one.
