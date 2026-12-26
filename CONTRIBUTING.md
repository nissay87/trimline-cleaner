# Contributing

Thanks for helping. Trimline changes real systems, so the bar is: **safe first, then useful.**

## Before you open a pull request

```
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

All three must pass. CI runs the same commands.

## House rules

1. **Preview before action.** Anything that changes or deletes must be listed first and wait for a yes
   (`--yes` on the command line, a review window in the app).
2. **Reversible where possible.** Registry changes go through the journal. Anything risky should *move*,
   not delete.
3. **Never weaken security.** No Defender, SmartScreen, UAC or Windows Update switches. A test enforces it.
4. **No user input in shell strings.** Package names, GUIDs and aliases are validated before they reach
   PowerShell or `powercfg`.
5. **Test it on Linux.** Windows-only steps go behind a small function that can be faked (see `cpu::Runner`
   and `registry::RegistryBackend`), so tests run anywhere.

## Adding things

See **How to extend it** in the README for step-by-step recipes: a tweak, a cleaning rule, a developer
folder kind, a maintenance tool, a debloat package.

## Reporting a bug

Use the bug report form. For build problems, include the last 30 lines of the `cargo` output.
