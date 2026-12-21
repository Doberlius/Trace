---
id: log1.15
title: Link GitHub repo, add Apache-2.0 license
thread: log1
version: 0.3.0
base: 8abd796d6a0c
depends: [log1.14]
supersedes: []
related: []
files: [M Cargo.toml 1716efdcbe17, A LICENSE 261eeb9e9f8b, M README.md 706cf73c91f5]
tests: [cargo test]
---
## Why
The project now lives at https://github.com/Doberlius/Trace, whose first commit added an Apache-2.0 LICENSE.
## What
- LICENSE: copied unchanged from the GitHub repo's initial commit.
- README: real clone URL, issues link, License section.
- Cargo.toml: `license` and `repository` fields.
## Risk
Metadata only. Rollback: `trace rollback log1.15`.
