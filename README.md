# cryl

A small tool for generating, encrypting, and managing secrets.

`cryl` allows you to create and renew secrets using a specification. The
specification is a list of steps that `cryl` runs in order: import existing
secrets, generate or renew secrets, export them, and so on.

`cryl` can also be used as a Nix flake module or NixOS test module directly
integrating with `sops-nix` to allow you to generate all secrets you need for
all of your NixOS configurations and test them.

## Installation

`cryl` is distributed as a [Nix flake](https://github.com/haras-unicorn/cryl).

If you are using Nix, you can run it directly:

```bash
nix run github:haras-unicorn/cryl -- path <path-to-spec>
```

Alternatively, download the standalone binary bundle from the
[Releases page](https://github.com/haras-unicorn/cryl/releases).

## Usage

`cryl` runs the steps of a specification file (`json`, `yaml`, or `toml`) one
after the other.

### Modes

1. **File Input**: `cryl path <path>`
2. **Standard Input**: `cat spec.toml | cryl stdin toml`
3. **One step**: `cryl step <step> [args]`, in the current directory and without
   the sandbox

### Sandbox Security

By default, `cryl` executes tasks inside a strictly isolated sandbox. This
prevents the steps from accessing your host filesystem, network, or environment
variables unless explicitly permitted, for example with `--binds` and `--env`.
Use `--nosandbox` to disable this behavior for local testing.

## Specification

The specification defines the sequence of operations. Every specification is
validated against a formal JSON
[schema](https://github.com/haras-unicorn/cryl/blob/main/assets/schema.json) to
ensure correctness before execution.

```toml
state = "state.toml"

[[steps]]
step = "copy"
direction = "import"
path = "/state"
allow_fail = true
listing = { type = "list", value = ["id", "state.toml"] }

[[steps]]
step = "id"
name = "id"
characters = 16
lifetime = "90 days"

[[steps]]
step = "copy"
direction = "export"
path = "/state"
listing = { type = "list", value = ["id", "state.toml"] }
```

Run it with `cryl path spec.toml --binds ./state:/state`. The `state.toml` file
remembers what was made and when, so the next run keeps the id until it is 90
days old, and `cryl leak state.toml id` makes the next run replace it sooner.

## Features

- **Type-Safe**: Written in Rust to eliminate shell-injection and
  argument-parsing bugs.
- **Sandboxed**: Hardened with `bubblewrap` to prevent unauthorized side
  effects.
- **Hermetic**: Bundled with all necessary dependencies (OpenSSL, SSH, Age,
  SOPS, etc.).
- **Auditable**: The `manifest` step records the versions of the tools and the
  hashes of the specification, how `cryl` was started and every output file.

---

_For full documentation, configuration options, and schema references, see the
[official documentation](https://haras-unicorn.github.io/cryl/)._
