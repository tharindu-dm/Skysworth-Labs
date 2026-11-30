## Summary

<!-- Describe what this PR changes and why. -->

Closes #<!-- issue number, or remove this line -->

## Hardware & Environment Tested

<!-- Note which laptop/peripherals or simulated tests were used. -->

## Checklist

- [ ] `./check` passes locally (`cargo fmt`, `clippy`, workspace tests, Svelte check/test/build, Tauri checks, packaging tests)
- [ ] If IPC messages changed, `crates/common/src/lib.rs` and `app/src/lib/types.ts` are both updated
- [ ] No hardcoded personal device IDs, MAC addresses, usernames, or proprietary vendor files
- [ ] Safety boundaries (`ALLOWED_FEATURES`, mount checks, atomic writes, `rootd` allowlist) remain intact
