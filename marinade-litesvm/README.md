# marinade-litesvm

litesvm fixtures for Marinade tests: write a stake account
(`write_stake_account`), set the clock epoch (`set_clock_epoch`), and populate the
`StakeHistory` sysvar (`populate_stake_history`). The stake bytes are the Stake
Program's own, so a fixture that gets the state wrong fails loudly. Take it as a
dev-dependency only.

```toml
[dev-dependencies]
marinade-litesvm = { git = "ssh://git@github.com/marinade-finance/rust-common.git", rev = "<commit>" }
litesvm = "0.16"
```

```rust
use litesvm::LiteSVM;
use marinade_litesvm::{StakeFixture, write_stake_account};

let mut svm = LiteSVM::new();
let address = write_stake_account(&mut svm, StakeFixture::default());
```
