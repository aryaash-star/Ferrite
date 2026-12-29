//! Every built-in address of an outside service vanilla doesn't contact, in one place
//! (docs/layers.md#built-in-addresses). `tools/check_addresses.py` keeps new ones from going
//! anywhere else.
//!
//! This is a Ferrite-layer crate: the engine and the platform never depend on it. Platform code
//! that talks to a service gets the address passed in from a Ferrite crate.

/// Ferrite's official survival server (SMP), offered once at the top of the server list by the
/// game and the launcher (`links.json` may name another). Its SRV record leads to the
/// port.
pub const OFFICIAL_SERVER: &str = "play.playferrite.dev";

/// The official server's earlier addresses: the game and the launcher move a server list's
/// entries for them to [`OFFICIAL_SERVER`], once. A move appends the old address here (and to
/// `official_server_previous` in `links.json`).
pub const OFFICIAL_SERVER_PREVIOUS: &[&str] = &["ferrite.bunchy7s.dev"];

/// Afri-Network, a partner server the game added once below the official server (#9299) until
/// the partnership ended: kept so the game can take back out the entry it added.
pub const WITHDRAWN_PARTNER_SERVER: &str = "afri-network.co.za";

/// [`OFFICIAL_SERVER`] with the port its SRV record gives, for askers that don't look SRV up
/// (the telemetry server's status checks).
pub const OFFICIAL_SERVER_STATUS: &str = "play.playferrite.dev:24454";

/// The cosmetics service: cosmetics, emotes, "Show me as a Ferrite player"
/// (`FERRITE_COSMETICS_API` overrides it).
pub const COSMETICS_API: &str = "https://cosmetics.playferrite.dev";

/// The telemetry ingest server (`crates/ferrite-telemetry-server`): opt-in telemetry, the
/// "I'm playing" ping, benchmark uploads (`FERRITE_TELEMETRY_URL` overrides it).
pub const TELEMETRY: &str = "https://telemetry.playferrite.dev";

/// Public STUN servers for Play with Friends' NAT discovery: two independent operators, so one
/// outage doesn't break discovery (`FERRITE_STUN_SERVERS` overrides them).
pub const STUN_SERVERS: &[&str] = &["stun.cloudflare.com:3478", "stun.l.google.com:19302"];

/// Play with Friends' troubleshooting page, shown to hosts nobody can reach.
pub const FRIENDS_HELP: &str =
    "https://github.com/ferrite-rust/ferrite/blob/main/docs/play-with-friends.md#troubleshooting";
