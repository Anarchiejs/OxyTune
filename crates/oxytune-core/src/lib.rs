//! UI-independent core for OxyTune.
//!
//! The crate contains the shared desktop and CLI runtime: Spotify OAuth with a
//! token cache ([`auth`]), paginated playlist loading ([`playlist`]),
//! continuous shuffled or ordered playback ([`queue`]), the generic playback
//! runtime ([`player`]), the controllable desktop engine ([`engine`]),
//! playlist snapshot monitoring ([`sync`]), rate-limit helpers
//! ([`rate_limit`]), and the official Spotify Soloist backend ([`soloist`]).

pub mod auth;
pub mod engine;
pub mod player;
pub mod playlist;
pub mod queue;
pub mod rate_limit;
pub mod soloist;
pub mod sync;

#[cfg(test)]
mod test_support;
