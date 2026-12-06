# Stack VM

A small stack machine with arithmetic, `dup`, `swap` and `dec` instructions.
It demonstrates:

- an instruction ADT (`Instr`) and an error ADT (`VmError`);
- exhaustive `when` matching on constructors;
- `Result` as an explicit error channel instead of exceptions;
- a recursive interpreter (`execute`);
- a postcondition on a program builder: `codeLength(addProgram(a, b)) = 3`.

Run:

```powershell
cargo run -q -p subl-frontend -- check examples/rich/stack-vm
cargo run -q -p subl-frontend -- emit examples/rich/stack-vm -o target/demo.sir
cargo run -q -p subl-backend-js -- build target/demo.sir -o target/dist
node target/dist/main.mjs
```