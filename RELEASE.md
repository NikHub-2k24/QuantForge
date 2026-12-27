# QuantForge 0.1.0 source release

## Private cloud deployment

Use a dedicated unprivileged Linux account in a private cloud workspace. Use a fresh checkout of the reviewed commit, Rust stable, Node 24 and Python 3.12. The repository caps Cargo at two jobs. Review `scripts/setup.sh --help` for compiler setup. Run from the repository root.

```bash
cargo build --release --locked
python3 scripts/verify_offline.py
(cd dashboard && npm ci && npm run build)
```

Run these processes separately under the same private network namespace. Set the working directory to the repository root. Start the API first.

```bash
QF_LIVE=0 target/release/quantforge-api
(cd dashboard && npm start)
```

Probe `curl -fsS http://127.0.0.1:3000/api/health` and run `node dashboard/smoke.mjs` against the bundled fixture. Place verified depth-10 recordings in data/recordings before startup or pass paths as arguments. Keep it read-only and retain its digest. Remove QF_LIVE=0 to enable public Kraken depth and trades. No keys are required. See [dashboard usage](docs/engineering.md#research-dashboard) for limits and optional SDK setup.

Both default listeners are loopback-only and unauthenticated. For an owner-only Codex HTTP Preview, bind only Next.js to 0.0.0.0 on the configured private preview port. Isolate them from untrusted users and workloads. Do not expose either port publicly. Use process-level memory and CPU limits appropriate to your own recordings. Monitor health, HTTP errors and memory. A null book indicates unavailable or stale public data. A 429 indicates both simulation slots are occupied. Retry after a run finishes.

Export results before restart. Stop the web process, then the API. Roll back by launching the previous verified build from its own directory with its original recording. Recheck health and replay digest before comparing results. No database migration is needed.

## Release checklist

1. Review the diff, version in both manifests, changelog, CI for the exact commit, and dependency advisories. Block distribution on unresolved vulnerabilities. Run formatting, strict Clippy, workspace tests, Python wheel tests and dashboard smoke checks. Reproduce benchmarks from [progress](PROGRESS.md#milestone-6-validation).
2. Run `scripts/package_source.sh` from a clean checkout on Linux. It exports only tracked files at HEAD and checks the embedded commit. Inspect the archive list for unexpected files. Verify the checksum from inside dist with `sha256sum -c quantforge-*.tar.gz.sha256`. Obtain checksums from a trusted channel. A checksum alone does not authenticate a publisher.
3. Extract into a new directory and repeat the locked build and smoke test before publishing. Retain the previous artifact for rollback. Packaging creates no tag, registry upload or GitHub release.

## Licensing and redistribution

QuantForge code is [MIT licensed](LICENSE), matching Cargo workspace metadata. The source package includes a synthetic fixture and project files. Public Kraken recordings are excluded. Check the applicable market data terms before redistributing recordings.

Third-party dependencies retain their own licenses. Review Rust declarations via `cargo metadata --locked --format-version 1`, npm package entries in dashboard/package-lock.json and installed Python distribution metadata. The dashboard dependency tree includes LGPL-licensed libvips packages and CC-BY-4.0 caniuse-lite. Preserve applicable notices, attribution, modification and corresponding source obligations if redistributing bundles. Review binary, wheel and container dependencies separately before distributing compiled artifacts.
