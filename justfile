# Development recipes. `just` lists them. Hosts without GTK 4 and
# libadwaita headers (image-based systems) run any of them inside the GNOME
# SDK with `just sdk <recipe>`.

set shell := ["bash", "-euo", "pipefail", "-c"]

schemas := justfile_directory() / "target/schemas"

# List the recipes.
default:
    @just --list

# Format, lint and test the workspace, as CI does.
check: fmt-check clippy test

# Format the code.
fmt:
    cargo fmt --all

# Check formatting.
fmt-check:
    cargo fmt --all -- --check

# Clippy with warnings denied.
clippy:
    cargo clippy --workspace --all-targets -- -D warnings

# Run the tests.
test:
    cargo test --workspace

# Compile the app's GSettings schema for a development run.
schemas:
    mkdir -p {{schemas}}
    cp data/org.tunaos.Agents.gschema.xml {{schemas}}/
    glib-compile-schemas {{schemas}}

# Run the app from the checkout. AGENTS_OMP=/path/to/omp picks another omp.
run *args: schemas
    GSETTINGS_SCHEMA_DIR={{schemas}} cargo run -p agents -- {{args}}

# Run a recipe inside the GNOME 51 SDK (needs org.gnome.Sdk//51 and the rust-stable extension).
sdk +recipe:
    scripts/in-sdk just {{recipe}}

# Build and install the Flatpak for this user.
flatpak:
    flatpak-builder --user --install --force-clean target/flatpak-build packaging/flatpak/org.tunaos.Agents.yml

# Regenerate the Flatpak's crate sources after Cargo.lock changes.
cargo-sources:
    curl -fsSL -o target/flatpak-cargo-generator.py https://raw.githubusercontent.com/flatpak/flatpak-builder-tools/41c20aa10819cdb2a4f3ca171758a96d1955c018/cargo/flatpak-cargo-generator.py
    uv run --with aiohttp --with tomlkit python3 target/flatpak-cargo-generator.py Cargo.lock -o packaging/flatpak/cargo-sources.json

# Validate the desktop file and metainfo.
validate:
    desktop-file-validate data/org.tunaos.Agents.desktop
    appstreamcli validate --no-net data/org.tunaos.Agents.metainfo.xml
