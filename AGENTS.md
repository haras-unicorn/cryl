# AGENTS.md

`cryl` is a Rust tool that imports, generates and exports secrets from a
specification (json, yaml or toml), plus a Nix flake module and a NixOS test
module that wire it into `sops-nix`. It is a Cargo workspace inside a Nix flake
built on haraspkgs. `README.md` is the user-facing overview, and `docs/` is the
mdbook.

## Structure

- `src/crates/cryl/`: the only crate, both a library and a binary.
  - `src/main.rs` is the entry point and `src/cli.rs` has the `clap` structs.
  - `src/run.rs` runs a specification. `src/dispatch.rs` maps the importer,
    generator and exporter names in a specification to their code.
  - `src/schema.rs` has the specification types, and `assets/schema.json` is the
    JSON Schema generated from them.
  - `src/manifest.rs` has the manifest written next to the outputs: cryl
    version, tool versions, hashes of the specification, the working directory
    and every output.
  - `src/versions.rs` records the versions of the external tools a run used.
  - `src/{importers,generators,exporters}/` hold one file per importer,
    generator and exporter. `src/common/` has what they share: errors, formats,
    file helpers and the `openssl` helpers.
  - `tests/` has the end-to-end tests that run the binary.
- `src/nix/`: all the Nix, each file is a haraspkgs flake module.
  - `dev.nix` is the dev shell, its checks, formatters, generated files and
    workflows.
  - `packages.nix` and `overlays.nix` build the static binary, the vendored
    Cargo dependencies and the test images with crane.
  - `lib.nix` has the shared option submodules, and `modules/` has the flake
    module and the test module built on them.
  - `tests/` has the Nix tests, see Testing.
  - `docs.nix` builds the mdbook and the option docs.
- `docs/`: the mdbook. `flake-or-test-submodule.md` and
  `nixos-or-home-submodule.md` are the option docs, rendered from the Nix
  options, see Generated files.

## Execution

A run is a specification with three phases in order: imports, generations and
exports. Without `--nosandbox`, the binary starts itself again inside `bwrap`
with `CRYL_SANDBOX` set and an empty environment. That second process, the
worker, sees only what the sandbox mounts and runs the phases. If `CRYL_SANDBOX`
is already set, the process is the worker. The sandbox construction is in
`src/run.rs`.

The external tools (for example `openssl`, `age`, `sops`, `ssh-keygen`) are
found on `PATH`. The Nix package wraps the binary so they are there.

## Conventions

- The `#![deny(...)]` attributes at the top of `main.rs` and `lib.rs` are the
  lint policy: no `unwrap`, `expect`, `panic!` or `unsafe`. Errors are
  `CrylError` in `src/common/error.rs`.
- Tools are called with `std::process::Command` and an argument list, never a
  shell string.
- Public items have `///` docs. Explain with names and doc comments rather than
  inline comments.
- A new importer, generator or exporter needs its module, a `dispatch.rs` entry,
  a variant in `schema.rs`, and then `dev schema`.

## Testing

- Unit tests are in `mod tests` at the bottom of the file they test.
- End-to-end tests are in `src/crates/cryl/tests/`. They run both with and
  without the sandbox. The OpenBao tests start an OpenBao container with
  `testcontainers`, and the image comes from the dev shell's `test` check.
- Nix unit tests are `self.unitTests` (for example
  `src/nix/tests/flake-module.nix`), which build a small downstream flake with
  `makeFlake`. They run in the `nix-unit` check.
- NixOS tests are `self.nixosTests`, one file per test in `src/nix/tests/`, and
  each one is the check `nixos-test-<name>`. Those that only need systemd run as
  containers (`nixos`, `multi`, `shared`). Those that log in over ssh and start
  a systemd user service are VM nodes (`home`, `inherited`, `separate`), because
  containers have no PAM.

## Commands

Assume you are already running inside the default nix development shell.

- format: `dev format`
- check: `dev check`. It runs clippy, the tests, the schema check, the static
  linking check, spelling, Markdown, Nix and formatting, and the generated
  files. The same checks are in `nix flake check`.
- check Markdown links: `dev check-links` (separate because it needs the
  network)
- regenerate `assets/schema.json`: `dev schema` (the schema check fails when it
  is out of date)

The binary itself is not in the shell: use `cargo run`. Plain `cargo` commands
work for something more specific, for example `cargo test <name>`.

## Generated files

The shell is declared in `src/nix/dev.nix`. It generates `.gitignore`,
`.gitattributes`, `.envrc`, `.release-plz.toml`, `LICENSE.md`,
`CODE_OF_CONDUCT.md`, `CONTRIBUTING.md`, `.github/workflows/*.yaml` and
`.cargo/config.toml` when it starts, and also the two option docs in `docs/`
(`flake-or-test-submodule.md` and `nixos-or-home-submodule.md`), so edit the
declaration and the options, and not those files. `.cargo/config.toml` is a link
to the vendored Cargo dependencies (`cryl-vendor`), so `cargo` works offline in
the shell and in the checks. `Cargo.lock` is changed with `cargo`, and
`assets/schema.json` with `dev schema`.

## Notes

Many tests use `/tmp`. Do not read, delete or modify test output there. Use
`println!` for debugging instead.
