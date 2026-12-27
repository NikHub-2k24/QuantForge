# Security policy

Security fixes target the latest development revision. There is no maintained public hosting or multi-user release.

## Private reporting

Use [GitHub private vulnerability reporting](https://github.com/NikHub-2k24/QuantForge-1/security/advisories/new) if enabled. Otherwise contact [the maintainer](https://github.com/NikHub-2k24) through a private channel listed on their profile. If none is available, request a private contact in a generic issue without disclosing the vulnerability. Conduct concerns may use the same private contact.

Include the affected revision, platform, impact and a minimal example using synthetic data. Remove secrets, paths, personal data and private strategy code. Never post a vulnerability in a public issue or PR. Coordinate disclosure after a fix is available. Revoke exposed credentials immediately.

## Operating boundary

- Use loopback on a trusted single-user machine. No login or tenant isolation is provided. Never forward either listener to the public internet. Keep exchange credentials and unrelated secrets outside the process environment.
- Leave QF_LAB off unless you control the Linux host and have verified rootless Docker, seccomp and the pinned image. Re-run the isolation tests after runtime changes. Never run downloaded Python through the trusted SDK.
- Guest resource limits and denied network, storage and process access reduce risk. Containers share the host kernel. A compromised daemon, kernel defect or failed cleanup can break assumptions. Check for remaining qf-lab containers after abrupt shutdown.
- Keep the data directory private. Verify digests against trusted originals. Browser storage, exported experiments and user-written console messages can contain source code. Review them before sharing.
