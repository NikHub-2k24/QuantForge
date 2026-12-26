# Milestone 1 recovery

Base 6ae1279 contains 11 crates, Linux and Windows CI, synthetic JSONL and two Criterion cases. Local validation in Codex Cloud is pending. Resume on feat/milestone-1-core-engine with cargo fmt --check, strict workspace Clippy, workspace tests and release build. Next verify Kraken availability, strict offline checks, replay determinism and benchmarks. Known gaps include whole-file input and unpaced replay.

Cloud baseline passed formatting, strict Clippy and 26 tests (previous estimate 25). Added core-only setup for unprivileged hosts, fatal sink errors, frame-level receipt times and reconnect on malformed frames. Trade snapshots are excluded from execution. New loopback tests pending.

The release CLI made two 15-second public BTC/USD attempts. Both failed DNS resolution for ws.kraken.com. No live market data was obtained. Kraken documentation returned HTTP 403. Loopback reconnect and sink tests passed. JSONL inspection and backtests now stream input, check source metadata and support monotonic receipt time. Strict playback requires continuous sequence numbers and valid CRC32. Benchmark and offline release checks pending.

Added cancellation, gap handling, price protection after slippage and final trade marks. Accounting errors now abort reports. Added separate Criterion cases for book updates and JSONL decode plus digest verification. Full checks pending.

Both baseline strategies passed independent Decimal cash, quantity, equity and fee reconciliation on the 687-event fixture. Reports matched byte-for-byte at 0 and 1000x. Strict CLI inputs now require sidecars. Added loopback CRC resubscription and CI checks.
