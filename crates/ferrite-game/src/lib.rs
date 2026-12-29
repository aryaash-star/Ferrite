//! The game as the platform runs it, for an executable to start (docs/layers.md, "How a Ferrite
//! crate plugs in"). The official executable (`ferrite-official`, Ferrite layer) registers its
//! hooks (`ferrite_platform::hooks`) and then calls [`main`]; it never names an engine crate.
//!
//! An executable built on it:
//!
//! ```ignore
//! #[global_allocator]
//! static ALLOCATOR: ferrite_game::Allocator = ferrite_game::ALLOCATOR;
//! static MOD_API_LEVEL: [u8; ferrite_game::MOD_API_LEVEL.len()] = ferrite_game::MOD_API_LEVEL;
//!
//! fn main() {
//!     std::hint::black_box(&MOD_API_LEVEL);
//!     my_crate::register();
//!     ferrite_game::main();
//! }
//! ```
//!
//! The platform's own parts register here, in [`main`], as they leave the engine (layer plan M6).
#![forbid(unsafe_code)]

/// The game's allocator (mimalloc, with its thread tags), for the executable's
/// `#[global_allocator]`.
pub use ferrite_threads::{ALLOCATOR, Allocator};

/// The mod API level this game serves. The executable keeps it in the program, where the
/// launcher reads it without running it (`ferrite_mods::api_level::MARK`): a `static` its
/// `main` reads, so the linker keeps it.
pub const MOD_API_LEVEL: [u8; ferrite_mods::api_level::MARK.len()] = ferrite_mods::api_level::MARK;

/// Runs the game with the hooks registered so far, and returns when it ends. Register hooks
/// (`ferrite_platform::hooks::register`) before calling it.
pub fn main() {
    ferrite_client::entry::main();
}
