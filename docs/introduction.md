# cryl

A small tool for generating, encrypting, and managing secrets.

`cryl` allows you to create and renew secrets using a specification. The
specification is a list of steps that `cryl` runs in order. A step can import
existing secrets, generate or renew secrets, and export them, and it can do
other things like writing a manifest of the result. How secrets are kept and
renewed between runs is in the [Renewal](./renewal.md) chapter.

`cryl` can also be used as a Nix flake-parts module or NixOS test module
directly integrating with `sops-nix` to allow you to generate all secrets you
need for all of your NixOS configurations and test them. More on this
integration can be found in the [nix chapter](./nix.md) of this book.

## Installation

`cryl` is available as the default Nix package of the [cryl flake]. `cryl` is
supported on all default systems.

## Invoking

You can invoke `cryl` in two ways:

1. `cryl path <path>`: This tells `cryl` to load the specification from the
   given path. Supported formats are json, yaml and toml. `cryl` automatically
   detects the format of the specification via the file extension.
2. `... | cryl stdin <format>`: This tells `cryl` to load the specification from
   standard input. In this mode you have to tell `cryl` the format of the
   specification.

`cryl` will always take these settings into account:

- `--dry-run` - don't run the steps that send files out of the working directory
  (`copy` and `openbao` exports)
- `--allow-script` - allow the `script` step
- `--log: string = "warn"` - what to log to stderr: a level like `info` or
  `debug`, or filters like `cryl=debug,warn`
- `--max-steps: int = 1024` - maximum allowed steps
- `--max-specification-size: int = (1024 * 1024)` - maximum allowed
  specification size in bytes
- `--envsubst` - replace `$NAME` and `${NAME}` in the specification string with
  environment variables before running. In the sandbox only the variables passed
  with `--env` are replaced, and the rest stay as they are.

### Logging

`cryl` logs to stderr, one JSON object per line, with the text of the event in
`message` and details like the `step` or the `tool` next to it. By default only
warnings and errors are logged. With `info` it logs every step it runs or skips,
and with `debug` it also logs every tool it runs, by name. It never logs the
arguments or the output of a tool, because they can carry secrets.

### Settings in the environment

Every setting in this chapter can also be set in the environment, as `CRYL__`
and the name of the argument in upper case with underscores, for example
`CRYL__MAX_STEPS=2048` or `CRYL__DRY_RUN=true`. Lists have commas between their
items, as in `CRYL__BINDS=./state:/state,./other:/other`. The command line wins
over the environment, which wins over the defaults, and only the arguments you
type take part: one you leave out does not override the environment. An on/off
setting is turned on with `--dry-run` and off with `--dry-run=false`, so the
command line can undo the environment. The value needs the `=`, so that
`--dry-run` before the specification path does not take the path as its value.

The sandbox has an empty environment, so `cryl` resolves the settings outside it
and hands the result in. Environment variables with a single underscore after
`CRYL`, like the `CRYL_INTERNAL_` ones, are for `cryl` itself and are never
settings.

### Sandbox

By default, `cryl` runs in a [bubblewrap] sandbox. In it, the steps see only
what the sandbox mounts: the tools `cryl` runs, an empty working directory, an
empty temporary directory and an empty home directory. There is no network and
the environment is empty. Whatever the steps leave in the working directory is
gone when they finish, so a specification brings files in and sends them out
with `copy` or `openbao` steps.

The whole root of the sandbox is in memory, so a step that writes anywhere that
is not bound from the host leaves nothing on the disk. Every run mounts a
`ramfs` for its root in a mount namespace of its own, which an ordinary user can
do, and the mount is gone when the run ends, also when `cryl` is killed. The
specification reaches the sandbox through a pipe and is never written to the
disk. A `ramfs` is used and not a `tmpfs`, because the kernel can write the
pages of a `tmpfs` to swap, which is on the disk, and it does not let an
ordinary user mount one with `noswap`. The price is that a `ramfs` has no size
limit, so a run can use as much memory as it writes.

The sandbox needs the kernel to allow unprivileged user namespaces, as
`bubblewrap` does. If it cannot start, `cryl` says so and does not run the
steps.

The `--nosandbox` argument can be provided to disable the sandbox. When `cryl`
is running in a sandbox the following arguments will be taken into account:

- `--ro-binds: list<string> = []` - additional read-only bind mounts to add to
  bubblewrap in format `<source>,<source>:<target>,...`
- `--binds: list<string> = []` - additional bind mounts to add to bubblewrap in
  format `<source>,<source>:<target>,...`. This is where a specification imports
  from and exports to.
- `--tools: list<string> = []` - additional list of tool binaries that `cryl` is
  allowed to access via PATH
- `--env: list<string> = []` - environment variables to pass through
- `--allow-net` - allow network while running

Without the sandbox, the steps run in the directory where `cryl` was invoked and
leave their files there. The sandbox is also what keeps secrets in the
environment from reaching the steps, so pass them in by hand with `--env`.

### Additional Commands

In addition to the main commands above, `cryl` provides several other commands:

- `cryl schema`: Print the JSON schema used to validate specifications to
  stdout. This can be useful for IDE integration or validation tools.

- `cryl leak <state file> <secret>`: Mark a secret as leaked in a
  [state file](./renewal.md). The next run makes it again, and what was made
  from it. `--format` is the format of the state file when its extension does
  not say.

- `cryl step <step> [args]`: Run a single step in the current directory without
  the sandbox, with the arguments of the step on the command line. This allows
  you to try any step without a full specification. See the [Steps](steps.md)
  chapter for the available steps and their arguments. Note, however, that while
  `cryl` has safety precautions when running a specification, running a step by
  itself is done with minimal safety precautions: it can read your environment
  and your filesystem like any other program, and the only thing it does is set
  the file permissions on the files it makes.

## Specification

A specification is a list of steps in the order of execution. Here is an example
in TOML format:

```toml
state = "state.toml"

[[steps]]
step = "copy"
direction = "import"
path = "/state"
allow_fail = true
listing = { type = "list", value = ["id", "key", "state.toml"] }

[[steps]]
step = "id"
name = "id"
characters = 16

[[steps]]
step = "key"
name = "key"
characters = 32
lifetime = "90 days"

[[steps]]
step = "copy"
direction = "export"
path = "/state"
listing = { type = "list", value = ["id", "key", "state.toml"] }
```

You run it with a directory mounted at `/state`:

```bash
cryl path spec.toml --binds ./state:/state
```

This specification will instruct `cryl` to do the following:

1. Copy the `id` and the `key` files and the `state.toml` state file from
   `/state` into the working directory while allowing `cryl` to fail if they do
   not exist (useful when generating secrets for the first time)

2. Generate the `id` file with an alphanumeric identifier of 16 characters,
   unless the state says it is already there

3. Generate the `key` file with an alphanumeric key of 32 characters, unless the
   state says it is already there and it is less than 90 days old. Both steps
   write down what they made in `state.toml`.

4. Copy the `id` and the `key` files and the state into `/state`, overwriting
   the files there if they exist

`cryl` validates every specification against the [schema.json] file. All the
steps and their arguments are in the [Steps](./steps.md) chapter.

[schema.json]:
  https://github.com/haras-unicorn/cryl/blob/main/assets/schema.json
[cryl flake]: https://github.com/haras-unicorn/cryl
[bubblewrap]: https://github.com/containers/bubblewrap
