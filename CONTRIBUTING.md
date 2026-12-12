# Contributing

Enter the dev shell:

```sh
nix develop
# or
direnv allow
```

`cryl` is written in [Rust] and the repository is a Cargo workspace with the
crates in `src`. The Nix flake module, the test module and the packaging are in
`src/nix`, and the documentation is in `docs`.

Run `dev format` and `dev check` before opening a PR. `dev check` runs clippy,
the tests, the schema check and the static linking check, and `dev check-links`
checks the Markdown links because it needs the network. See
[AGENTS.md](AGENTS.md) for the repository conventions.

[Rust]: https://rust-lang.org
