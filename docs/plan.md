# Plan of the overhaul

The order of the work on `feat/overhaul`, and where it stands. `design.md` has
the reasons.

| Issue | What                                              | State       |
| ----- | ------------------------------------------------- | ----------- |
| #67   | The sandbox runs in CI                            | done        |
| #65   | Dead flags out, tracing, `config`, one settings   | done        |
| #57   | Steps go through `Context`                        | done        |
| #53   | Post-quantum defaults, warnings for the rest      | done        |
| #57   | Nothing written to disk in the sandbox            | next        |
| #52   | Renewal from a state file with lifetimes          | after that  |

## Next

1. `tmpfs` for the working and scratch directories in the sandbox, see
   "Secrets in memory" in `design.md`. It needs the open questions answered
   first.
2. Renewal. Write the format of the state file first, then lifetimes, then the
   dependency graph, then the leaked mark. Each is its own change.

## Before the branch merges

- `dev format` and `dev check`, which also run the Nix checks and the OpenBao
  tests that the quick test runs skip.
- Check the release notes for the breaking changes: the `renew` flag when #52
  lands, the new algorithm defaults, SHA-512 in the manifest, and `CRYL__`
  environment names.
