# AGENTS.md

## 1. Core Architecture

- **Workspace Structure**: the crates are in `src/crates/*`. The `cryl` crate
  has `src/crates/cryl/src/main.rs` (entry point), `src/crates/cryl/src/lib.rs`
  (common utilities), and
  `src/crates/cryl/src/{importers,generators,exporters}/*.rs`. The Nix code is
  in `src/nix`.
- **Manifest Layout**: Omit script-source embedding. Focus on:
  - `version`: SemVer of `cryl`.
  - `environment`: Map of `{ tool_name: version_or_hash }`.
  - `spec_hash`: SHA256 of the input specification file.
  - `output_hashes`: Map of `file_path: sha256_hash`.
- **Tool Execution**: Use a `CommandBuilder` trait in `lib.rs` to standardize
  how tools are called (with/without `bwrap`).

## 2. Directory Layout

```text
src/crates/cryl/src/
├── main.rs            # CLI Entry & Command Router
├── lib.rs             # Common traits, Error types, Bwrap logic
├── generators/        # tls.rs, sops.rs, ssh.rs, wireguard.rs, etc.
├── importers/         # vault.rs, copy.rs
├── exporters/         # vault.rs, copy.rs
└── tests/             # Unit and E2E integration tests
```

## 3. Development Standards

- **Clap/Serde**: All commands use `clap` structs; all manifests use `serde` for
  serialization.
- **Dry/Modular**: Common tool execution logic (e.g., `openssl` interaction,
  file saving, sandbox mounting) resides in `lib.rs`.
- **Safety**: No magic shell strings. Every argument is passed as a
  `Vec<String>` to `std::process::Command`.
- **Rust safety**: check the disallowed directives from `main.rs` - no `unwrap`
  and `panic!` allowed

## 4. Testing Requirements

- **Unit Tests**: Every generator/importer must have tests verifying the
  arguments passed to the underlying binary (mock the `Command` runner if
  necessary).
- **Nix Tests**: the flake module and the NixOS test module are tested with
  `self.nixosTests` in `src/nix/tests`, one file per test, and each one is the
  check `nixos-test-<name>`. `nixos`, `multi` and `shared` run as containers.
  `home`, `inherited` and `separate` run as VM nodes, because they log in over
  ssh and start a systemd user service.
- **E2E Tests**:
  - `sandbox_test`: Run a simple generation task with `bwrap` enabled.
  - `native_test`: Run the same task without `bwrap`.
  - Verification: Assert that output file hashes match expected results.

## 5. Execution Strategy

- **Manager/Worker Pattern**:
  - If `env::var("CRYL_SANDBOX")` is empty:
    - Manager constructs `bwrap` args, mounts the current binary as
      `/proc/self/exe`, and executes.
  - If `CRYL_SANDBOX` is "1":
    - Worker runs the requested generator/importer function directly.

## 6. Documentation

- Use standard `///` docstrings for all public modules and functions.
- Avoid inline commentary; rely on descriptive function names (e.g.,
  `execute_openssl_root_ca(...)` instead of `run_openssl_command`).

## 7. Commands

Assume you are already running inside the default nix development shell.

- format: `dev format`
- check: `dev check`. It runs clippy, the tests, the schema check, the static
  linking check, spelling, Markdown, Nix and formatting, and the generated
  files. The same checks are in `nix flake check`.
- check Markdown links: `dev check-links` (separate because it needs the
  network)
- regenerate `assets/schema.json`: `dev schema` (the schema check fails when it
  is out of date)

The shell is declared in `src/nix/dev.nix`. It generates `.gitignore`,
`.gitattributes`, `.envrc`, `.release-plz.toml`, `LICENSE.md`,
`CODE_OF_CONDUCT.md`, `CONTRIBUTING.md`, `.github/workflows/*.yaml` and
`.cargo/config.toml` when it starts, so edit the declaration and not those
files. `.cargo/config.toml` is a link to the vendored Cargo dependencies
(`cryl-vendor`), so `cargo` works offline in the shell and in the checks. The
binary itself is not in the shell: use `cargo run`.

You can also use `cargo` commands when you need something more specific (ie.
testing a specific function with `cargo test`).

A lot of tests use `/tmp` for testing but please never try to read, delete or
modify test output from there - actually never read `/tmp`. You can always just
use `println!` for debugging.
