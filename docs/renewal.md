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

[files."key.pub"]
version = 3
part_of = "key"

[files.".env"]
version = 1
inputs = { key = 3 }
listings = [{ root = ".", listing = { type = "deep" } }]
```

Each file has these entries:

- `version`: How many times it was made. It is a counter and never a hash, so
  the state does not tell anything about the secret.
- `expires`: When it is made again. Only files with a `lifetime` have it.
- `leaked`: Set by `cryl leak`. It is cleared when the file is made again.
- `inputs`: The versions of the files it was made from, as they were when it was
  made. This is the dependency graph. It is what the step read while it made the
  file, so you do not write it. A file that depends on the state file has the
  input `<state>` too, see below.
- `listings`: The listings the step read files with, and the directory each one
  is of, so a `flat` or `deep` listing can be checked for new files later.
- `part_of`: The secret this file is part of. A step that makes a secret writes
  other files too, like a public key or a certificate, and those are parts of
  the secret: their version goes up with it, and they cannot leak on their own.
  A copy is part of the secret it is a copy of.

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
`toml`) for a file with another name. A relative `state` of the specification is
relative to the directory the run starts in, so it is one file for the whole
run, whatever `working-directory` does: a file made in one directory from a
secret in another is made again with it. A relative `state` of a step is
relative to the working directory of the step.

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

The steps that do not make secrets, `copy`, `openbao` and `working-directory`,
have no state of their own. `copy` writes down its copies in the state, and so
do `sops` and the data steps when they import, see below.

## When a secret is made again

Before a step makes its main file, `cryl` decides one of three things:

- **Replace** it when the file is not in the state, the file is gone, or it
  leaked. The secret is made from nothing, so a key is a new key.
- **Reissue** it when it expired, a file it was made from changed or is gone, or
  a file in the state that it was not made from shows up in a listing it was
  made with. A key that exists stays, and what is made with it, like a
  certificate, is signed again. Steps that make a single file have nothing to
  keep, so for them a reissue is a replacement.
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

Only a secret can leak, and not one of its parts: `cryl leak` refuses a public
key, a certificate or a copy, and names the secret to mark instead. So a public
file can never be marked as leaked, and a part never leaks without its secret.

### Copies

`copy` into the working directory writes down a copy of a file in the state as a
part of that file. So what is made from the copy is made again when the original
is, and a copy can not make a secret look newer than it is. The version of a
copy goes up only when its original changed. Copies of files that are not in the
state, like imports, and copies out of the working directory are not written
down. `copy` uses the state of the specification, or its own `state`, and
without either it writes nothing down.

`sops` and the `json`, `yaml` and `toml` steps do the same when they import: the
files they write are copies of the file they read, so if the state keeps track
of that file (it does when a `sops` step exported it), they are written down as
parts of its secret. It is coarse on purpose, because the state does not know
which secret came from which file. If that secret is made again, what is made
from the imported files is too. A file the state already has as a secret of its
own is left as it is, and so is the state file itself, which keeps no track of
itself. That is the case when the state comes back from a SOPS file that holds
the secrets in it. `openbao` writes nothing down, because a path in OpenBao is
not a file in the state.

This also means the state file can be copied and exported like any other file,
because `copy` is not a step that is kept track of in it. It can also be kept in
a SOPS file and imported with `sops`, because a step reads the state from the
disk when it runs.

### The state file as a source

The state file does not keep track of itself, because its version would change
every time a step is written down, and everything made from it would be made
again on every run. So a step that reads the state file, or lists it (a `deep`
listing of the working directory does), or is made from a file that does, has
the special input `<state>` in the state instead of a version. Such a step gets
another rule: after the last step of a run, the steps that have `<state>` are
made again, in their order, from the state as it ends. Their output then has an
entry for the step itself and for every step after it, wherever they are in the
specification, and writing them down again changes nothing in the state. A step
kept from earlier runs is made again too, because the state can have changed.

Such a step is made from its listing on every run, so unlike the others it also
sees files that are not in the state. A `sops` export of a file that has the
state in it encrypts again only when the content changed, so its encrypted file
stays as it is when nothing did, and a Git diff of it only shows real changes.

### Things to know

- What a step reads through `cryl` is what it is made from, and what it writes
  besides its secret is part of the secret. Files a step reads and writes in its
  own scratch directory do not count. The one exception is `script`: its Nushell
  code reads and writes files on its own, so `cryl` does not see them.
- A step that lists files with `flat` or `deep`, like `env`, is made from the
  files in the state that were in the listing. It is made again when one of them
  changes or is gone, and when a new one shows up.
- Files that are not in the state do not take part. A file that was imported
  with `copy` or `openbao`, and is not made by a step, never makes anything be
  made again, and changing it does not either. Make it a step (for example with
  `text`) if something has to follow it.
- A way around the tracking is a round trip outside of it. `cryl` only follows a
  file while it stays in the working directory and goes through `cryl`. If a
  secret is exported out of it, or to OpenBao, and imported back, the import is
  a new untracked file, and its age is lost. The same goes for what a `script`
  step does with files on its own. This is on purpose, because `cryl` can not
  see what happens outside of its run. Do not do it with a secret that has to
  stay tied to its origin.
- A secret that is no longer made by any step stays in the state. It does no
  harm, but it can be removed from the state by hand.
- The state and the secrets are not kept in sync by `cryl`. When the state is
  lost and the secrets are not, everything is made again, and when the secrets
  are lost and the state is not, only what is gone is. Import and export them
  together.
- The state file lives in the working directory like everything else, so a
  `deep` listing of the directory includes it. List the secrets, or keep the
  state in a directory that is not listed.
