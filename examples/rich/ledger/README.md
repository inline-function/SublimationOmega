# Ledger

A bank-ledger core with contracts and a transaction ADT.

- `Account` has a struct invariant: `balance >= 0`.
- `credit`, `debit` and `interest` use pre/postconditions with `$`, `$1`, `$2`.
- `applyTx` validates `Deposit`, `Withdraw` and `Fee`, and the compiler uses the
  branch facts (`amount >= 1`, `amount <= balance`) to prove the preconditions
  of `credit` / `debit`.
- `process` folds a `List[Tx]` and short-circuits on the first error.
- Call sites prove arithmetic facts such as `afterWithdraw + 40 = afterDeposit`
  and `acct = Account("ada", 125)`.

Run:

```powershell
cargo run -q -p subl-frontend -- check examples/rich/ledger
cargo run -q -p subl-frontend -- emit examples/rich/ledger -o target/demo.sir
cargo run -q -p subl-backend-js -- build target/demo.sir -o target/dist
node target/dist/main.mjs
```