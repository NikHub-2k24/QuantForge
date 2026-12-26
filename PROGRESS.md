# Milestone 1 recovery

Base 6ae1279 contains 11 crates, Linux and Windows CI, synthetic JSONL and two Criterion cases. Local validation in Codex Cloud is pending. Resume on feat/milestone-1-core-engine with cargo fmt --check, strict workspace Clippy, workspace tests and release build. Next verify Kraken availability, strict offline checks, replay determinism and benchmarks. Known gaps include whole-file input and unpaced replay.
