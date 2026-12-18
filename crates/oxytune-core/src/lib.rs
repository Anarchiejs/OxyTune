//! UI-independent core for OxyTune.
//!
//! The crate contains the command-line prototype's reusable pieces:
//! Spotify OAuth with a token cache ([`auth`]), paginated playlist loading
//! ([`playlist`]), continuous shuffled ordering ([`queue`]), the generic
//! playback runtime ([`player`]), playlist snapshot monitoring ([`sync`]), and
//! the official Spotify Soloist backend ([`soloist`]).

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
