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

Run `dev format`, `dev check`, `dev lint` and `dev test` before opening a PR.
See [AGENTS.md](AGENTS.md) for the repository conventions.

[Rust]: https://rust-lang.org
