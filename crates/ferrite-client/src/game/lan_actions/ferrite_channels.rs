//! The plugin channels Ferrite handles itself, before the mods.

/// Whether a guest's plugin channel message is for one of Ferrite's own handlers in
/// `lan_guest_packet` (its `CustomPayload` arms), not for the mods.
pub(super) fn ferrite_channel(channel: &str) -> bool {
    [
        ferrite_protocol::quiet::CHANNEL,
        ferrite_protocol::mod_net::CHANNEL,
        ferrite_client::lod_net::CHANNEL,
        ferrite_client::lan::recipes::TRANSFER_CHANNEL,
    ]
    .contains(&channel)
}
