# Flatpak packaging

`org.tunaos.Agents.yml` builds Agents on the GNOME 51 runtime with the
rust-stable SDK extension. `cargo-sources.json` declares every crate, so the
build has no network access. It is generated from `Cargo.lock`, not committed:
CI generates it before every Flatpak build, and `just cargo-sources` does the
same locally (both pin the generator to one flatpak-builder-tools commit).

```sh
just flatpak                 # build and install for this user
flatpak run org.tunaos.Agents
```

## How omp is reached

Agents does not bundle omp (docs/adr/0001-host-omp.md). It runs the **host's** omp with
`flatpak-spawn --host --watch-bus <path-to-omp> --mode rpc --no-session --no-extensions`
for sign-in and models, and with
`--mode rpc --allow-home --approval-mode always-ask --cwd <home>` for the chat,
so every tool that writes or runs something asks first:

- Sign-in must land where every other omp-based tool finds it: omp keeps
  credentials in the user's home on the host. A bundled omp would sign in to
  a private copy inside `~/.var/app`, and `omp` in the terminal (and every
  agent built on it) would not see it.
- omp updates itself and moves faster than a Flatpak release could follow.
- `--watch-bus` ends the host process when Agents exits.

omp is looked up once per run on the host's `PATH` plus `~/.local/bin` and
Linuxbrew (a session started by a display manager often lacks them). If it
is not found, the Accounts page says so and how to install it. The
authorization page is opened with `gtk::UriLauncher`, which inside the
sandbox goes through the OpenURI portal; omp's loopback callback listens on
the host, where the browser is.

## Permissions

| Permission | Why | Could it be narrower? |
| --- | --- | --- |
| `--share=ipc`, `--socket=wayland`, `--socket=fallback-x11`, `--device=dri` | A GTK app's display. | No. |
| `--talk-name=org.freedesktop.Flatpak` | `flatpak-spawn --host` for: omp (sign-in, models), the `PATH` probe for command-line agents, `flatpak list` (which agent apps are installed), `gsettings` for Tuna's `org.tuna.shell default-agent`, and the terminal for `omp login <provider>`. | Not without giving up the host's omp. It is equivalent to running unsandboxed commands as the user, so everything run through it is a fixed program with arguments, never a shell string built from input. |

| `--filesystem=~/.omp/agent/sessions:ro` | The chat's sidebar lists omp's saved sessions; RPC mode has no command that lists them. | Already one folder, read-only. |

No network permission: the app itself talks to nothing; omp on the host does.
Opening links (sign-in pages, `appstream://` for Install) uses the OpenURI
portal and needs no permission.

## The default-agent setting inside the sandbox

Inside the Flatpak, GSettings only sees the runtime's and the app's schemas,
and writes to a keyfile under `~/.var/app`. Tuna's `org.tuna.shell` therefore
goes through `gsettings` on the host: `gsettings list-keys org.tuna.shell`
decides the backend, then `get`/`set default-agent`. Off Tuna, the app's own
`org.tunaos.Agents default-agent` is used; inside the Flatpak it lives in the
sandbox's keyfile.
