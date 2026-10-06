# marinade-litesvm

litesvm fixtures for Marinade tests: write a stake account, set the clock
epoch, and populate the `StakeHistory` sysvar, a read-only account the runtime
itself writes. Take it as a dev-dependency
only — nothing here belongs in a shipped binary.

`write_stake_account` writes a `StakeStateV2` straight into the chain in the
Stake Program's own byte layout, so a test reaches `Authorize`, `Split` and
`Withdraw` without going through `Delegate`/`Deactivate` and waiting out real
epochs first. `set_clock_epoch` moves the clock to an epoch directly instead
of warping slots to reach it. `populate_stake_history` replaces the whole
`StakeHistory` sysvar with the schedule you hand it.

Call `set_clock_epoch` before `populate_stake_history`, and keep the epochs
you give it a gap-free run — the function asserts both. litesvm sizes the
`StakeHistory` account to exactly the entries you write, while a program
reads it by offset as if it were a real cluster's dense 512-entry history. Get
the clock ahead of the run wrong and an epoch a program looks up reads as
absent on-chain; leave a gap in the run and an epoch lands at the wrong
offset. Neither fails loudly on its own — both show up as quietly wrong
on-chain data, which is why the asserts catch them here instead.

It carries a Rust floor of **1.93**, above the rest of the workspace: litesvm
0.16 reaches `solana-syscalls` 4.2.2, which needs 1.93 and names no
`rust-version` of its own. Taking this crate raises the toolchain your test
build compiles on.

```toml
[dev-dependencies]
marinade-litesvm = { git = "ssh://git@github.com/marinade-finance/rust-common.git", rev = "<commit>" }
litesvm = "0.16"
```

```rust
use litesvm::LiteSVM;
use marinade_litesvm::{StakeFixture, populate_stake_history, set_clock_epoch, write_stake_account};
use solana_stake_history::StakeHistoryEntry;

let mut svm = LiteSVM::new();
set_clock_epoch(&mut svm, 10);
populate_stake_history(&mut svm, [(9, StakeHistoryEntry::default())]);
let address = write_stake_account(&mut svm, StakeFixture::default());
```
