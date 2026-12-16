# Renewal

`cryl` makes a secret once, and then keeps it. It makes it again when it expires
or leaks, and when a secret it was made from changes. To know which, it keeps a
_state file_, which tells nothing about the secrets themselves.

## The state file

The state file is a plain file in `toml`, `yaml` or `json`, and `cryl` reads and
writes it like any other file. It is not hidden somewhere else, so it takes part
in the run like the secrets: import it before the first step that needs it and
export it after the last one, with `copy` or `openbao`. A step that makes a
secret reads the state before it runs and writes it after.

```toml
[files.key]
version = 3
expires = "2027-01-01T00:00:00Z"

[files.certificate]
version = 2
inputs = { key = 3 }
```

Each file has these entries:

- `version`: How many times it was made. It is a counter and never a hash, so
  the state does not tell anything about the secret.
- `expires`: When it is made again. Only files with a `lifetime` have it.
- `leaked`: Set by `cryl leak`. It is cleared when the file is made again.
- `inputs`: The versions of the files it was made from, as they were when it was
  made. This is the dependency graph. It comes from what the steps read, so you
  do not write it.

Files are named in the state by their path relative to the directory of the
state file, so it does not matter where a run starts. `../key` is a file above
the state file.

### Where the state file is

Every step that makes a secret needs a state file from one of two places:

- `state` in the specification applies to all of its steps.
- `state` in a step applies to that step, and wins over the one of the
  specification.

It is an error when a step has neither. A `state` is a path, in the format of
its extension, or a table with the `path` and the `format` (`json`, `yaml` or
`toml`) for a file with another name. Relative paths are relative to the working
directory of the step, so a specification that uses `working-directory` should
give the state file an absolute path.

```toml
state = "state.toml"

[[steps]]
step = "key"
name = "key"
lifetime = "90 days"

[[steps]]
step = "key"
name = "other"
state = { path = "other-state", format = "json" }
```

On the command line, `cryl step` takes `--state`, `--state-format` and
`--lifetime`.

The steps that do not make secrets, `copy`, `openbao`, `working-directory` and
`manifest`, have no state.

## When a secret is made again

Before a step makes its main file, `cryl` decides one of three things:

- **Replace** it when the file is not in the state, the file is gone, or it
  leaked. The secret is made from nothing, so a key is a new key.
- **Reissue** it when it expired, or a file it was made from changed. A key that
  exists stays, and what is made with it, like a certificate, is signed again.
  Steps that make a single file have nothing to keep, so for them a reissue is a
  replacement.
- **Keep** it when none of the above holds.

A file that is not in the state is always made, and then written down in the
state, even when a file with that name is already there. That is also what
happens on the first run, with no state file at all.

A secret that is replaced makes everything made from it change: a leaked root CA
is replaced, and the intermediary CAs and the certificates it signed are
reissued, with their own keys. A secret that expired and was reissued does the
same to what is made from it.

### Lifetime

`lifetime` in a step says how long its secret lasts, in words: `30d`, `2h 30m`,
`1 year 6 months`. Months and years are calendar time in UTC. Without it, the
secret does not expire. The TLS steps also have `days`, which is how long the
certificate is valid for. These are two different things: `days` goes into the
certificate, and `lifetime` is when `cryl` makes it again. Set `lifetime`
shorter than `days`, so the certificate is made again before it expires.

### Leaks

```bash
cryl leak state.toml ./key
```

marks `key` as leaked in `state.toml`. The next run replaces it, reissues what
was made from it, and clears the mark. The name is the path of the file relative
to the state file. Use `--format` when the extension does not say the format.

### Things to know

- What a step reads is what it is made from. A step that lists files with `flat`
  or `deep`, like `sops`, depends on every file in the state, so it is made
  again whenever any of them changes.
- Files that are not in the state do not take part. A file that was imported
  with `copy`, and is not made by a step, never makes anything be made again,
  and changing it does not either. Make it a step (for example with `text`) if
  something has to follow it.
- The state and the secrets are not kept in sync by `cryl`. When the state is
  lost and the secrets are not, everything is made again, and when the secrets
  are lost and the state is not, only what is gone is. Import and export them
  together.
- The state file lives in the working directory like everything else, so a
  `deep` listing of the directory includes it. List the secrets, or keep the
  state in a directory that is not listed.
