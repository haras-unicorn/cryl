# Design of the overhaul

This is what the `feat/overhaul` branch decided and why. It is a record for the
people who work on cryl, so it is not in the book. `plan.md` has the order of
the work and where it stands.

## Settings (#65, done)

Settings come from the defaults, then the environment, then the command line.
The command line always wins, also over the environment. One struct, `Settings`
in `src/settings.rs`, is both the `clap` arguments and what the `config` crate
merges.

- The environment names are `CRYL__NAME`, with a double underscore. Names with a
  single underscore, like `CRYL_INTERNAL_HANDOFF`, are not settings. They are
  cryl's own.
- There is no settings file and no schema of the settings. The specification is
  the only file, and it stays plain.
- A bare `--dry-run` turns a setting on, and `--dry-run=false` turns it off, so
  the command line can override an environment that turned it on.
- The sandbox hands everything over as one JSON blob in `CRYL_INTERNAL_HANDOFF`:
  the settings, resolved outside, and how cryl was started. The worker inside
  reads nothing else. Every other internal variable follows the same policy:
  `CRYL_INTERNAL_*`, and one blob where possible.
- Logs are JSON lines on stderr with a `message` field, at `warn` by default.
  Tools are logged by name and exit code, never their arguments or output,
  because those can carry secrets.

## Sandbox in CI (#67, done)

The sandbox tests always run. There is no skip when `bwrap` is missing, because a
skipped test of the one thing that protects the secrets is not a test.

## Algorithms (#53, done)

The NSA's CNSA 2.0 is the post-quantum suite, and CNSA 1.0 is the classical
suite it still accepts. The defaults are the best the bundled tools can make.
No algorithm is removed, because servers take years to move. What neither suite
approves keeps working and warns with `tracing::warn!` from the constructor of
the step, so the warning shows at the default level and also in a dry run.

- `tls-*`: `ml-dsa-87` by default, then `ec-p384` and `rsa`. `ec` (P-256) warns.
  OpenSSL 3.5 makes ML-DSA-87 certificates, and chains that mix ML-DSA, EC and
  RSA verify.
- `ssh-key`: `ecdsa-p384` by default. OpenSSH has `ssh-mldsa44-ed25519`, but it
  is ML-DSA-44 and not the 87 the NSA names, and old servers cannot read it, so
  it is not offered. `ed25519` warns.
- `wireguard-key`: warns on every run. WireGuard only has Curve25519. The
  project has started on a post-quantum version, but there is no release, so
  until then the advice is a preshared key on every peer.
- `age-key`: `age-keygen` already makes ML-KEM-768 hybrid keys, so nothing
  changes.
- Hashes are SHA-512: certificate signatures and the manifest. The manifest
  hash lengths changed, which breaks anything that compared them.

## Secrets in memory (#57, proposal)

Steps already go through `Context` for files, directories, tools and random
strings, so the place that files live is one decision in one place. The tools
(`openssl`, `ssh-keygen`, `sops`) read and write files, so a context that keeps
bytes in a map is not enough alone.

Proposal: inside the sandbox, the working directory and the scratch directories
are `tmpfs` mounts (`bwrap --tmpfs`), so nothing is written to disk until a
step exports it. Outside the sandbox (`--nosandbox`) nothing changes, and the
documentation says so. The `Context` trait stays the seam, so a later context
can still do more, for example encrypt what it spills.

Open: what the export step writes when the run is in memory, and whether a
dry run should keep the working directory for inspection.

## Renewal (#52, not started)

Today `renew` is a flag on each step. It is replaced by a state file, and the
flag goes away. This breaks specifications that use `renew`.

- The state file is a plain file. It is imported and exported like any other
  file, and each step that needs it is given its path. How it stays in sync with
  the secrets is the user's concern, and the documentation says so.
- Lifetime is a human-readable duration, for example `90 days`, tracked per
  file and not per step, because a step can write several files.
- Files have version numbers, never hashes of their content, so the state file
  does not help someone who steals it.
- The dependency graph comes from what steps read and write: a file that is
  read by a step makes the files that step writes depend on it.
- A new command marks a secret as leaked. The next run renews it and everything
  that depends on it, then clears the mark.
- An expired file is re-issued, and a leaked one is replaced. For a key pair
  that is the difference between signing the same key again and making a new
  key.

Open: the format of the state file, and what a step does with a file that has no
entry yet.
