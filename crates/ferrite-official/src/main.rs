//! The official game executable (docs/layers.md, "How a Ferrite crate plugs in").
#![forbid(unsafe_code)]

#[global_allocator]
static ALLOCATOR: ferrite_game::Allocator = ferrite_game::ALLOCATOR;

/// The mod API level this game serves, for the launcher to read without running it; `main`
/// reads it, so the linker keeps it.
static MOD_API_LEVEL: [u8; ferrite_game::MOD_API_LEVEL.len()] = ferrite_game::MOD_API_LEVEL;

fn main() {
    std::hint::black_box(&MOD_API_LEVEL);
    ferrite_official::register();
    ferrite_game::main();
}
