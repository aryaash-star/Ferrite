//! Gives the Windows executable Ferrite's icon and its stack, as ferrite-client's
//! (`packaging/windows/exe.rs`).
#[path = "../../packaging/windows/exe.rs"]
mod windows_exe;

fn main() {
    windows_exe::resources("ferrite-official");
}
