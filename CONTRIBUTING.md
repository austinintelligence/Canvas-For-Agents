# Contributing

Thanks for helping. Canvas for Agents acts on real student accounts, so the bar for changes to reads and writes is high. Read [AGENTS.md](AGENTS.md) first; it has the commands, the layout, and the invariants.

## Before you open a pull request

```bash
cargo fmt --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked
cargo test --locked --features hosted
cargo run --quiet --locked -- maintain --root .
```

## Rules for read and write paths

- **Never test against a real account with a write.** Use the mock Canvas in `src/test_support.rs`. Live read-only checks are fine; say in the pull request what you ran.
- **Absence is not evidence.** Missing data is reported as unknown or partial, never as "nothing due" or "not submitted".
- **Add a test for every new error code or result field.** Error codes are part of the agent contract; see [SPEC.md](SPEC.md#agent-contract).
- **Keep results small.** Agents pay for every field. Prefer references over copies of whole Canvas objects.

## Documentation

If you change a command, flag, tool argument, or error code, update the matching page in `docs/` and the table in `SPEC.md` in the same pull request.

## Commit messages

Use an imperative summary, then a short list of user-visible effects. Explain *why* when the reason is not obvious from the diff.
