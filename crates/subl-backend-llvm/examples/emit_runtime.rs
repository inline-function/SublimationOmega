//! Debug helper: print the hand-written runtime as a standalone LLVM module
//! (with a dummy `main`) so it can be checked with clang/llc directly.
fn main() {
    println!("{}", subl_backend_llvm::runtime_for_debug());
}
