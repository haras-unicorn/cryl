# Steps

A specification is a list of steps, and `cryl` runs them in order. Every step is
a table with its name in the `step` field and its arguments next to it:

```toml
[[steps]]
step = "text"
name = "greeting"
text = "Hello from cryl!"
```

This chapter lists all the steps. The same arguments are in the [schema.json]
file, and `cryl step <name> --help` shows them as command line arguments.

Some things hold for many steps:

- Paths are relative to the working directory, which the `working-directory`
  step changes.
- Steps that make secrets keep them from run to run, and make them again when
  they expire or leak. They have `state` and `lifetime` arguments for it, see
  the [Renewal](./renewal.md) chapter. `copy`, `openbao` and `working-directory`
  do not make secrets.
- Files with a `private` name are readable only by their owner.

## Directory listing

Some steps take a listing. It tells `cryl` which files to read, and it is one of
the following:

- `flat`: all files of the directory, without its subdirectories.

  ```toml
  listing = { type = "flat" }
  ```

- `deep`: all files of the directory and of its subdirectories, recursively.

  ```toml
  listing = { type = "deep" }
  ```

- `list`: the files in the list. It is an error if one is missing.

  ```toml
  listing = { type = "list", value = ["file1", "subdir/file2"] }
  ```

- `map`: the files in the map values, under the map keys. It is an error if one
  is missing. A step decides what a key becomes. For example, in `copy` it is
  the path the file gets on the other side.

  ```toml
  listing = { type = "map", value = { key1 = "file1", key2 = "subdir/file2" } }
  ```

Steps that turn files into names make them from the paths: `env` and `mustache`
join the parts with `_` and upper case them (so `subdir/file1` is
`SUBDIR_FILE1`). A `map` listing leaves the keys as they are.

A step that makes a secret leaves the secret and its other files out of its
`flat` and `deep` listings, so that it is not made from itself.

## Files

### copy

Copies files between the working directory and another directory, overwriting
the files on the side they go to. This is how a specification brings in what
exists and sends out what it made. The `path` has to be mounted in the sandbox
with `--binds` or `--ro-binds`.

- `direction` (`"import"` or `"export"`): Whether files come into the working
  directory or go out of it.
- `path` (`path`): The directory on the other side.
- `listing` (`DirectoryListing`): The files to copy. It is read on the side the
  files come from: `path` on import, the working directory on export. Its keys
  are the paths the files get on the other side, so a `map` listing renames
  them, and subdirectories are copied as subdirectories. A copy of one file
  inside the working directory is an import from `.` with a one entry `map`.
- `allow_fail` (`boolean`, `= false`): Succeed without copying when the
  directory or a listed file is missing. Useful on the first run, when nothing
  exists yet.
- `state` (`StateFile`, optional): The state file copies are written down in.
  Without it, the `state` of the specification. Without either, copies are not
  written down.

A copy into the working directory of a file in the state is written down as part
of that file, so what is made from the copy follows the original. See
[Renewal](./renewal.md#copies).

### openbao

The same as `copy`, but the other side is an [OpenBao] KV path. Subdirectories
become KV paths under `path`, and files become keys of the secret at their
directory. It uses [`medusa`] and the OpenBao CLI (`bao`), and they both read
the address and the token from `VAULT_ADDR` and `VAULT_TOKEN`. `bao` also reads
`BAO_ADDR` and `BAO_TOKEN`, but `medusa` does not, so use the `VAULT_` names.
Pass them into the sandbox with `--env`, and turn the network on with
`--allow-net`.

- `direction`, `listing`, `allow_fail`: As in `copy`.
- `path` (`string`): The KV path, for example `kv/my-app`.

### working-directory

Makes a directory, with its parents, and makes it the working directory of the
steps that follow. Use it to keep the files of different parts of a
specification apart.

- `path` (`path`): The new working directory. A relative path is relative to the
  current working directory.

### manifest

Writes a manifest of the working directory. Run it after `working-directory` to
make the manifest of a subdirectory. It records what helps to audit and detect
tampering:

- `cryl_version`: The version of `cryl`.
- `cli_hash`: SHA512 hash of the command line `cryl` was started with, before
  the sandbox.
- `working_directory_hash`: SHA512 hash of the canonical working directory
  `cryl` was started in, before the sandbox.
- `spec_hash` and `spec_format`: SHA512 hash and format of the specification.
- `tools`: The version and the path of every tool `cryl` can run.
- `environment_hashes`: SHA512 hashes of the environment variables `cryl` was
  started with, by name, before the sandbox.
- `output_hashes`: SHA512 hashes of all the files in the working directory,
  except the manifest itself.

Arguments:

- `path` (`path`): Where to write the manifest.
- `format` (`"json"`, `"yaml"` or `"toml"`, optional): The format of the
  manifest. Without it, the extension of `path` decides.
- `state` (`StateFile`, optional): As in the other steps that make secrets, with
  the `state` of the specification as the default.

The manifest is made from every file of the working directory, also the ones the
state does not keep track of, so it is made again at the end of every run, from
the files as they end, wherever it is in the specification. It has no time in
it, so it only changes when what it hashes does, and the hashes of how `cryl`
was started are the ones of the last run. Manifests of subdirectories are made
before the ones above them, so those hash them as they end.

## Writing files

### text

Writes a text file.

- `name` (`path`): The file to write.
- `text` (`string`): The content.

### json, yaml and toml

Write a value as a file in the format of the step, or read such a file, in the
`direction` it says. Without one it is `export`.

- `direction` (`"export"` or `"import"`, `= "export"`): `export` writes the
  file, and `import` reads it.
- `name` (`path`): The file.
- `value` (`object`, optional): The content on `export`, and the template the
  file is read with on `import`. The step has this or a `listing`.
- `listing` (`DirectoryListing`, optional): The files to write on `export`, or
  to read from the file on `import`, as a tree. The step has this or a `value`.
- `state` (`StateFile`, optional): As in the other steps that make secrets on
  `export`, and as in `sops` on `import`.

A string in `value`, all of it, that is `<<cryl:file:path>>` is a placeholder
for the content of the file at `path`, and nothing is trimmed. Keys are never
placeholders. That is how secrets get into a file: the `.env`, the `yaml` that
`sops` encrypts, or the state file itself.

```toml
[[steps]]
step = "yaml"
name = "secrets.yaml"

[steps.value]
password = "<<cryl:file:db/password>>"
state = "<<cryl:file:state.toml>>"
```

With a `listing` instead, the content is the files as a tree: a string is the
content of a file and an object is a directory, so `db/password` is `password`
in `db`. The keys of a `map` listing are paths in the tree. That is how a whole
folder of secrets goes into the `yaml` that `sops` encrypts:

```toml
[[steps]]
step = "yaml"
name = "sops-private"
listing = { type = "flat" }
```

A `flat` or `deep` listing takes every file but the step's own, so keep the
files that do not belong in it, like the private age key, in another folder, or
name the files with a `list` or a `map`.

#### export

Writes the value with the content of the files in place of the placeholders. It
is made from the files, so it is made again when they change, and a file that
has the state file in it has the state as it ends, see
[Renewal](./renewal.md#the-state-file-as-a-source).

- `lifetime` (`string`, optional): How long the file lasts before it is made
  again.

#### import

Reads the file with `value` as its template: what is in the file where `value`
has a placeholder is written to the file of the placeholder, readable only by
its owner, and nothing else in the file is used. With a `listing`, the files it
names in the tree are written, under their paths or, for a `map` listing, under
the keys, with the values as the paths in the tree. Anything in the file that is
not a string or an object is no file. Like `copy`, it writes down the files it
writes in the `state` as parts of the file, when the state keeps track of it.

- `allow_fail` (`boolean`, `= false`): Succeed without writing when the file is
  missing, or where it has no string for a placeholder or a listed file. Useful
  on the first run.

### env

Writes the listed files as a `.env` file, with one `NAME="content"` line for
each. Backslashes, newlines, carriage returns and double quotes in the content
are escaped, and nothing is trimmed.

- `name` (`path`): The `.env` file to write.
- `variables` (`DirectoryListing`): The files whose content become the
  variables. Names are upper cased.

### mustache

Renders a [Mustache] template with the listed files as its variables. The
variable names are made as in `env`, and with `.` replaced by `_`, so
`db/user.txt` is `DB_USER_TXT`. Nothing is trimmed.

- `name` (`path`): The rendered file.
- `template` (`string`): The template.
- `listing` (`DirectoryListing`): The files whose content become the variables.

### script

Saves a Nushell script and runs it with `nu` in the working directory. A script
that is kept is neither overwritten nor run again.

- `name` (`path`): Where to save the script.
- `text` (`string`): The script.

A specification can only use this step with the `--allow-script` argument.

## Random values

These write a random value to a file.

### id

Generates an alphanumeric id.

- `name` (`path`): The file to write.
- `characters` (`int`, `= 16`): The number of characters.

### key

Generates an alphanumeric key.

- `name` (`path`): The file to write.
- `characters` (`int`, `= 32`): The number of characters.

### hex

Generates random bytes and writes them as lower case hexadecimal, two characters
for each byte, made with `openssl rand -hex`.

- `name` (`path`): The file to write.
- `bytes` (`int`, `= 32`): The number of random bytes, so the file has twice as
  many characters.

### pin

Generates a numeric PIN.

- `name` (`path`): The file to write.
- `characters` (`int`, `= 8`): The number of characters, which are all digits.

### password

Generates an alphanumeric password and its argon2id hash, made with 19 MiB of
memory, 2 iterations and 1 thread.

- `private` (`path`): The password.
- `public` (`path`): The hash.
- `characters` (`int`, `= 16`): The number of characters in the password.

### password-crypt-3

Generates an alphanumeric password and its yescrypt hash in the crypt(3) format
that `/etc/shadow` uses, made with `mkpasswd`. Modern Linux distributions accept
it.

- `private` (`path`): The password.
- `public` (`path`): The hash.
- `characters` (`int`, `= 16`): The number of characters in the password.

## Algorithms

The steps that make keys follow the NSA's guidance for national security
systems: CNSA 2.0, the post-quantum suite, and CNSA 1.0, the classical suite it
still accepts while systems move. The default of a step is the best algorithm
that the bundled tools can make. Hashes are SHA-512, except the digests of TLS
signatures, which follow the algorithm of the key.

No algorithm is ever removed, because servers take years to move. One that
neither suite approves still works, and the step logs a warning with `tracing`,
which shows at the default log level. The warning comes from the step every time
it runs, also when it keeps an existing key. Pick the older algorithm only for
what can not use the default.

| Step            | Default           | Others                  | Warns            |
| --------------- | ----------------- | ----------------------- | ---------------- |
| `tls-*`         | `ml-dsa-87`       | `ec-p384`, `rsa` (4096) | `ec` (P-256)     |
| `ssh-key`       | `ecdsa-p384`      |                         | `ed25519`        |
| `ceph-key`      | `aes256k`         |                         | `aes` (128 bit)  |
| `wireguard-key` | Curve25519        |                         | always, no other |
| `age-key`       | ML-KEM-768 hybrid |                         |                  |

The digest of a TLS signature follows the `algorithm` of the key, unless the
step sets `digest`:

| `algorithm` | Digest   | Why                                            |
| ----------- | -------- | ---------------------------------------------- |
| `ml-dsa-87` | none     | ML-DSA signs without a separate digest         |
| `ec-p384`   | `sha384` | CNSA 1.0 asks for SHA-384 with P-384           |
| `rsa`       | `sha384` | CNSA 1.0 asks for SHA-384 with RSA             |
| `ec`        | `sha256` | In neither suite, so the most widely supported |

OpenSSH has no key type from the post-quantum suite of the NSA yet, so `ssh-key`
defaults to the classical one that CNSA 1.0 approves. WireGuard only has
Curve25519 keys. Its author has said that a post-quantum version is being
planned. Until it exists, give every peer a preshared key.

## Key pairs

Each of these writes the private key to `private` and the public key to
`public`.

### age-key

Generates an [age] key pair with `age-keygen`. The public key is the recipient
that the `sops` step encrypts for, and the private key is what it decrypts with.

- `private` (`path`), `public` (`path`)

### ssh-key

Generates an SSH key pair with `ssh-keygen`.

- `private` (`path`), `public` (`path`)
- `algorithm` (`"ecdsa-p384"` or `"ed25519"`, `= "ecdsa-p384"`): The key
  algorithm. `ed25519` is not approved by the NSA and warns.
- `comment` (`string`): The comment of the key, for example an email or a host
  name.
- `password` (`path`, optional): A file whose content is the passphrase that
  encrypts the private key. Without it, the key is not encrypted.

### wireguard-key

Generates a [WireGuard] key pair. It warns every time, because WireGuard keys
are not post-quantum.

- `private` (`path`), `public` (`path`)

### ceph-key

Generates a CephFS key.

- `name` (`path`): The file to write.
- `key_type` (`"aes256k"` or `"aes"`, `= "aes256k"`): The type of the key.
  `aes256k` is a 256 bit key, and Linux kernels before 7.0 refuse it, so the
  kernel client can not mount with it. `aes` is a 128 bit key, which the NSA
  does not approve and warns.

## Secret sharing

### share

Splits a key into [Shamir] shares and rebuilds it from them, in the `direction`
it says. As in `sops`, some arguments are for one direction only, and it is an
error to give the other one.

Arguments of both directions:

- `direction` (`"export"` or `"import"`): `export` splits the key, and `import`
  rebuilds it.
- `key` (`path`): The key to split on `export`, and the rebuilt key, readable
  only by its owner, on `import`.
- `threshold` (`int`): The number of shares that rebuild the key.
- `state` (`StateFile`, optional), `lifetime` (`string`, optional): As in the
  other steps that make secrets.

#### export

Saves the shares as `<prefix>-0`, `<prefix>-1` and so on. Any `threshold` of
them rebuild the key. The key is trimmed before it is split. Shares of different
splits do not combine, so the shares are kept only when all of them exist, and
some missing is an error. They are tracked by the first one, `<prefix>-0`: mark
it as leaked to split again.

- `prefix` (`path`): The path prefix of the shares.
- `count` (`int`): The number of shares.

#### import

Rebuilds the key from the shares. The key ends with a newline, so SSH keys keep
working.

- `shares` (`list<path>`): The share files, at least `threshold` of them. On the
  command line they are separated by commas.

## SOPS

### sops

Moves a plain file, in `json`, `yaml` or `toml`, to and from a file encrypted
with [SOPS], in the `direction` it says. It does not collect secrets itself: the
plain file is made by another step, usually a `json`, `yaml` or `toml` step with
the secrets in it as placeholders, see
[json, yaml and toml](#json-yaml-and-toml).

Arguments of both directions:

- `direction` (`"export"` or `"import"`): `export` encrypts, and `import`
  decrypts.
- `keys` (list of `path`): The files with the age keys. On `export` they are the
  public keys to encrypt for, the recipients, and on `import` they are the
  private keys to decrypt with. Usually they are the `public` and the `private`
  files of `age-key` steps. Every line of a file that is not empty or a comment
  is a key.
- `public` (`path`): The encrypted file.
- `public_format` (`"json"` or `"yaml"`, optional): The format of the encrypted
  file. Without it, the extension of `public` decides. SOPS can not write
  `toml`.
- `private` (`path`): The plain file, readable only by its owner: what is
  encrypted on `export`, and what is written on `import`.
- `private_format` (`"json"`, `"yaml"` or `"toml"`, optional): The format of the
  plain file. Without it, the extension of `private` decides. A `toml` file is
  encrypted whole, because SOPS does not know `toml`.
- `state` (`StateFile`, optional): The state file the step is kept track of in.
  Without it, the `state` of the specification.

As in `copy`, some arguments are for one direction only, and it is an error to
give them to the other one.

#### export

Encrypts the plain file for all the recipients, so any one of their private keys
decrypts it. It is made from the plain file, so it is made again when that
changes. It makes a secret, so it needs a `state`.

Encrypting gives a different file every time, so it is made again only when what
is in the plain file is not what it was. A plain file that has the state in it
is only known at the end of the run, see
[Renewal](./renewal.md#the-state-file-as-a-source), and the encrypted file is
made again then, and only if the state changed, so a Git diff of it only shows
real changes.

The encrypted file says which recipients it was encrypted for, and the step
compares them with the keys in `keys` every run. When they are not the same, it
is made again for the keys it has now. So adding a key lets its owner decrypt
the file, and removing one stops it from decrypting what is encrypted from then
on. A removed key can still decrypt the older versions of the file, so a key
that leaked is replaced, and not only removed.

- `lifetime` (`string`, optional): How long the encrypted file lasts before it
  is made again.

The plain file contains the secrets in plain text, so handle it with care.

#### import

The inverse of `export`: decrypts the file and writes the plain file to
`private`, in the working directory and nowhere else. All the keys are tried,
and it is an error only when none of them decrypts the file. The plain file is
the input of what reads it, usually a `json`, `yaml` or `toml` step with
`direction = "import"`, which writes the secrets in it to their files.

This direction makes no secret. Like `copy`, it writes down in the `state` the
plain file as part of the encrypted file, when the state keeps track of that
file, so what is made from it follows it. See [Renewal](./renewal.md#copies).
Without a `state`, it writes nothing down.

- `allow_fail` (`boolean`, `= false`): Succeed without writing when the
  encrypted file is missing. Useful on the first run, when nothing exists yet. A
  file that none of the keys decrypts is an error all the same.

The state of a run can be kept in a SOPS file by putting it in the plain file
with a placeholder, and getting it back the same way:

```toml
[[steps]]
step = "sops"
direction = "import"
keys = ["age"]
public = "secrets.enc.yaml"
private = "secrets.yaml"
allow_fail = true

[[steps]]
step = "yaml"
direction = "import"
name = "secrets.yaml"
value = { STATE = "<<cryl:file:state.toml>>", KEY = "<<cryl:file:key>>" }
allow_fail = true

# the steps that make the secrets

[[steps]]
step = "yaml"
name = "secrets.yaml"
value = { STATE = "<<cryl:file:state.toml>>", KEY = "<<cryl:file:key>>" }

[[steps]]
step = "sops"
direction = "export"
keys = ["age.pub"]
public = "secrets.enc.yaml"
private = "secrets.yaml"
```

## TLS

The TLS steps make a chain of certificates. All of them write the private key to
`private` and the certificate to `public`, and all of them write the OpenSSL
configuration they used to `config`. A certificate that is made again, because
it expired or the CA that signed it changed, is signed again with the same
private key. A key that leaked is replaced.

Arguments that all of them have:

- `common_name` (`string`): The common name, for example `example.com`.
- `organization` (`string`): The organization.
- `config` (`path`): The OpenSSL configuration of the certificate.
- `private` (`path`), `public` (`path`)
- `algorithm` (`"ml-dsa-87"`, `"ec-p384"`, `"ec"` or `"rsa"`, `= "ml-dsa-87"`):
  The key algorithm. `ml-dsa-87` is post-quantum, but many TLS clients and
  servers do not know it yet. `ec-p384` is the P-384 curve, `rsa` is 4096 bits,
  and `ec` is the prime256v1 curve, which the NSA does not approve and warns.
- `digest` (`"sha256"`, `"sha384"` or `"sha512"`, optional): The digest of the
  signatures of the certificate and its request. Without it, the one the
  `algorithm` is paired with, see [Algorithms](#algorithms). `ml-dsa-87` signs
  without a digest and ignores it. The CA signs the certificate with this digest
  too, and not with one that belongs to its own algorithm.
- `days` (`int`, `= 3650`): The days the certificate is valid.

### tls-root

Generates a root CA, with a certificate it signs itself.

- `pathlen` (`int`, `= 1`): How many CAs may be below it, any number when
  negative.

### tls-intermediary

Generates an intermediary CA, signed by another CA.

- `request` (`path`): The certificate request.
- `request_config` (`path`): The OpenSSL configuration of the request.
- `ca_public` (`path`), `ca_private` (`path`): The certificate and the private
  key of the CA that signs this one.
- `serial` (`path`): The serial number file of that CA.
- `pathlen` (`int`, `= 0`): How many CAs may be below it, any number when
  negative.

### tls-leaf

Generates a certificate that is not a CA, for servers and clients, signed by a
CA.

- `request`, `request_config`, `ca_public`, `ca_private` and `serial`: As in
  `tls-intermediary`.
- `sans` (`list<string>`, `= []`): The subject alternative names: IP addresses,
  and DNS names for the rest.

[schema.json]:
  https://github.com/haras-unicorn/cryl/blob/main/assets/schema.json
[`medusa`]: https://github.com/jonasvinther/medusa
[OpenBao]: https://openbao.org/
[age]: https://github.com/FiloSottile/age
[WireGuard]: https://www.wireguard.com/
[Shamir]: https://en.wikipedia.org/wiki/Shamir%27s_secret_sharing
[SOPS]: https://github.com/getsops/sops
[Mustache]: https://mustache.github.io/
