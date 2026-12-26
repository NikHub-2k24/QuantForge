# Milestone 1 recovery

Base 6ae1279 contains 11 crates, Linux and Windows CI, synthetic JSONL and two Criterion cases. Local validation in Codex Cloud is pending. Resume on feat/milestone-1-core-engine with cargo fmt --check, strict workspace Clippy, workspace tests and release build. Next verify Kraken availability, strict offline checks, replay determinism and benchmarks. Known gaps include whole-file input and unpaced replay.

Cloud baseline passed formatting, strict Clippy and 26 tests (previous estimate 25). Added core-only setup for unprivileged hosts, fatal sink errors, frame-level receipt times and reconnect on malformed frames. Trade snapshots are excluded from execution. New loopback tests pending.
