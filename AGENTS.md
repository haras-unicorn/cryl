# AGENTS.md

`cryl` is a Rust tool that imports, generates and exports secrets by running the
steps of a specification (json, yaml or toml), plus a Nix flake module and a
NixOS test module that wire it into `sops-nix`. It is a Cargo workspace inside a
Nix flake built on haraspkgs. `README.md` is the user-facing overview, and
`docs/` is the mdbook.

## Structure

- `src/crates/cryl/`: the only crate, a library and a binary that uses it.
  - The library is `src/lib.rs` and its modules. Its `prelude` has what running
    steps takes, and everything public is meant to be.
  - The binary is `src/main.rs`, `src/cli.rs` with the `clap` structs,
    `src/settings.rs` that merges the settings of a run from the defaults, the
    environment and the command line with the `config` crate, `src/logging.rs`
    that sets up the JSON logs on stderr, `src/run.rs` that reads specifications
    and runs their steps, and `src/sandbox.rs` that runs them again inside
    `bwrap` and hands over the settings and how cryl was started.
  - `src/schema.rs` is the top level type of a specification, and
    `assets/schema.json` is the JSON Schema generated from it.
  - `src/steps/` has one file per step. Each implements the `Step` trait in
    `src/common/step.rs` with its arguments as written in a specification and as
    given to `cryl step`. The `steps!` list in `src/steps/mod.rs` names every
    step once and makes the specification enum and the `cryl step` subcommands
    from it. The steps that make secrets implement `Secret` instead, and the
    list wraps them in `Tracked` (`src/common/tracked.rs`), which gives them the
    `state` and `lifetime` arguments, decides whether to keep, reissue or
    replace what they make, and writes down in the state what they read and
    wrote. A secret that depends on the state file, because it reads it, lists
    it or is made from one that does, or is `Secret::COMPOSITE` (made from files
    the state does not track, like `manifest`), has the special input
    `STATE_INPUT` in the state, and `Secret::settle` makes it again after the
    last step of a run (`Step::settle`, which `run.rs` calls on every `Prepared`
    step), so that it has the state as it ends. `copy` writes down its copies of
    tracked files itself. `sops`, `share` and the data steps (`json`, `yaml`,
    `toml`) have two directions: `export` makes a secret and runs as `Tracked`,
    and `import` makes none, so each is a `Step` that picks one of the two from
    its `direction`, with one flat set of arguments and an error for the ones of
    the other direction. `src/steps/tls.rs` is not a step but what the TLS steps
    share.
  - `src/tools.rs` is the one list of the external tools cryl runs and the
    packages that provide them. Steps run its binaries, the sandbox links them
    in, and the Nix build patches their versions in for the manifest.
  - `src/common/` has what the rest shares: errors, formats, file helpers and
    the OpenSSL configurations, and also:
    - `context.rs`, the `Context` trait that steps run in: the settings of the
      run and the operations steps share (reading, listing and writing files,
      entering a directory, running and finding tools, random strings).
      `DiskContext` implements it on disk.
    - `recorder.rs`, the `Recorder` context that wraps another and writes down
      what a step reads, writes and lists, for `Tracked`.
    - `copies.rs`, `keep_track`, which the steps that write files into the
      working directory from somewhere else call (`copy`, and `sops` on import),
      to write down copies of files the state keeps track of.
    - `listing.rs`, `DirectoryListing` and the pure functions that resolve it to
      files, plus `Node`, the tree of files that `openbao` reads and writes.
    - `state.rs`, the state file: versions, expiry, leaks, what each file was
      made from and which secret it is part of, plus `Renewal` and `Lifetime`
      (parsed with `jiff`). `cryl leak` in `src/run.rs` marks a file as leaked
      in it.
  - `tests/` has the end-to-end tests that run the binary, with their shared
    helpers in `tests/common.rs`.
- `src/nix/`: all the Nix, each file is a haraspkgs flake module.
  - `dev.nix` is the dev shell, its checks, formatters, generated files and
    workflows.
  - `packages.nix` and `overlays.nix` build the static binary, the vendored
    Cargo dependencies and the test images with crane.
  - `lib.nix` has the shared option submodules, the steps type
    (`selfLib.cryl.types.steps`, steps by key that keep the priority of each
    definition instead of merging into one list), and the assembly of a run
    (`rendered`): the steps of the run, its machines and their users, deduped by
    key and working directory, sorted by priority, with `working-directory`
    steps between the working directories and a `copy` of the SOPS files at the
    end. `modules/` has the flake module and the test module built on them.
  - `tests/` has the Nix tests, see Testing.
  - `docs.nix` builds the mdbook and the option docs.
- `docs/`: the mdbook. `flake-or-test-submodule.md` and
  `nixos-or-home-submodule.md` are the option docs, rendered from the Nix
  options, see Generated files.

## Execution

A run is a specification with a list of steps that run in order. The steps that
make secrets keep track of them in a state file, a plain file in the working
directory that the specification imports and exports like any other, from the
`state` of the step or else of the specification. The steps never see the state
of other runs unless the specification brings it in. A `working-directory` step
changes the working directory of the steps after it. A dry run skips the steps
that export. Without `--nosandbox`, the binary starts itself again inside
`bwrap` with an empty environment except for `CRYL_INTERNAL_HANDOFF`, one JSON
blob with the settings, resolved outside, and how cryl was started. That second
process, the worker, sees only what the sandbox mounts and runs the steps. The
root of the sandbox is a `ramfs` that the binary mounts for every run in a mount
namespace of its own, with `unshare` and `mount`, so it needs no root and is
gone with the namespace. The specification reaches `bwrap` through its standard
input. If `CRYL_INTERNAL_HANDOFF` is set, the process is the worker. Environment
variables that start with `CRYL_INTERNAL_` are cryl's own, and the settings are
the ones that start with `CRYL__`. The sandbox construction is in
`src/sandbox.rs`. `cryl step` runs one step, without the sandbox.

The external tools (for example `openssl`, `age-keygen`, `sops`, `ssh-keygen`)
are found on `PATH`. The Nix package wraps the binary so they are there.

## Conventions

- The `#![deny(...)]` attributes at the top of `main.rs` and `lib.rs` are the
  lint policy: no `unwrap`, `expect`, `panic!` or `unsafe`. Errors are
  `CrylError` in `src/common/error.rs`.
- A step that makes a secret implements `Secret` and not `Step`: it says what it
  makes (`secret`), whether it can keep its key when made again (`KEEPS_KEY`)
  and makes it for a `Renewal`. `Tracked` does the rest, so a step never reads
  the state itself. What the secret is made from is what the step read through
  its context, and the other files it wrote are parts of the secret.
- External tools only get files from a `Context::scratch` directory or on
  standard input, never a path in the working directory, so the context sees
  every file a step reads and writes. `script` is the one exception.
- Time comes from `Context::now`, so tests of renewal are deterministic.
- Steps go through their `Context` for files and tools, not through `std::fs` or
  `std::process` directly. Tools are called with an argument list, never a shell
  string.
- Algorithms follow the NSA's CNSA 2.0 and CNSA 1.0, see the Algorithms section
  of `docs/steps.md`. A step never drops an algorithm. The default is the best
  the bundled tools make, and one that neither suite approves calls
  `warn_unapproved` (`src/common/approval.rs`) in the `new` of its step.
- Public items have `///` docs. Explain with names and doc comments rather than
  inline comments.
- A new step needs its file in `src/steps/`, a line in the `steps!` list, and
  then `dev schema`. A new tool needs its constant and package in
  `src/tools.rs`, and the package in the tool set in `src/nix/packages.nix`.

## Testing

- Unit tests are in `mod tests` at the bottom of the file they test.
- End-to-end tests are in `src/crates/cryl/tests/`. They run both with and
  without the sandbox. The OpenBao tests start an OpenBao container with
  `testcontainers`, and the image comes from the dev shell's `test` check.
- Nix unit tests are `self.unitTests`, at the bottom of `src/nix/lib.nix` for
  the assembly of a run, and in `src/nix/tests/flake-module.nix`, which builds a
  small downstream flake with `makeFlake`. They run in the `nix-unit` check.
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

The repository has no `rustfmt.toml`. The `rustfmt` in the shell is a wrapper
that has the settings at the root, and `cargo fmt` and rust-analyzer run it.

## Notes

Tests keep their temporary files, which hold keys, in memory: run them with
`TMPDIR=/dev/shm`, as the `test` check does, for example
`TMPDIR=/dev/shm cargo test <name>`. A test fails when its temporary directory
is not on `tmpfs` or `ramfs`. Do not read, delete or modify test output there.
Use `println!` for debugging instead.
