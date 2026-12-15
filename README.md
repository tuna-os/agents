# Agents

TunaOS's AI assistant (`org.tunaos.Agents`), a GTK 4 and libadwaita app.

This first version does two things:

- **Accounts**: sign in to the model providers you use (Anthropic, OpenAI, Google, OpenRouter and about a hundred more) and sign out of them. Sign-in goes through Oh My Pi (`omp`), so the credentials are the ones `omp` in the terminal uses.
- **Default Agent**: choose which agent the desktop opens when you ask for help: Agents (recommended), the Claude, ChatGPT/Codex or Antigravity apps, or a command-line agent found on your `PATH`. The default is None, and with None every agent feature stays off. On Tuna Desktop the choice is `org.tuna.shell default-agent`; elsewhere it is this app's own `org.tunaos.Agents default-agent`.

The chat itself comes next (tuna-os/agents#3).

## Requirements

- `omp` 19.6 or later on the host, on `PATH` or in `~/.local/bin`.
- GTK 4.14 and libadwaita 1.5 or later (the Flatpak uses the GNOME 51 runtime).

## Running

```sh
just run                 # the main window
just run --setup         # first-run setup: default agent, then sign-in
just run --prompt "hi"   # how the desktop opens Agents on a prompt
```

Without GTK headers on the host, prefix any recipe with `just sdk` to run it inside the GNOME 51 SDK.

## Flatpak

```sh
just flatpak
flatpak run org.tunaos.Agents
```

The Flatpak runs the host's `omp` through `flatpak-spawn --host`; see [packaging/flatpak/README.md](packaging/flatpak/README.md) for why and for every permission.

## License

GPL-3.0-only.
