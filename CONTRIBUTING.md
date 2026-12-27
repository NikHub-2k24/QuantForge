# Contributing to QuantForge

Start with the [README](README.md) and [accounting conventions](ARCHITECTURE.md). Discuss changes to execution or data semantics in an issue first. Follow the [code of conduct](CODE_OF_CONDUCT.md) and [private reporting policy](SECURITY.md).

Create a topic branch and keep each change focused. Use small, deterministic synthetic fixtures. Include a regression test and explain how you checked timestamps, fill eligibility, fees and data provenance where applicable. Never commit credentials, recordings or private strategy exports.

Run from the repository root with the storage requirements installed in your active Python environment.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
python -m unittest discover -s scripts -p 'test_*.py'
(cd dashboard && npm ci && npm run build)
```

With the research wheel installed and CLI built, run `python -m unittest discover -s python/tests`. With the dashboard and API running, run `node dashboard/smoke.mjs`. Isolation tests require an explicitly enabled disposable environment. Report skipped checks, include screenshots for visual changes and document any dependency or license changes. Contributions are under the [MIT license](LICENSE).
