---
name: changelog-writer
description: Turn a git log into a grouped, user-facing changelog with an Added/Changed/Fixed breakdown and migration notes.
version: 1.2.0
license: MIT
allowed-tools:
  - Read
  - Write
  - Bash(git log:*)
triggers:
  - changelog
  - release notes
---

# Changelog Writer

Use this skill when the user asks for release notes or a changelog for a range of commits.

1. Collect commits with `git log --oneline <base>..HEAD`.
2. Group entries into Added / Changed / Fixed / Removed.
3. Write short, user-facing lines (no internal noise).
4. Add a migration note for any breaking change.
