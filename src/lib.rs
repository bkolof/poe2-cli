pub mod diff;
pub mod market;
pub mod mobalytics;
pub mod ninja;
pub mod pob;
pub mod snapshot;
pub mod source;
pub mod trade;

/// The User-Agent of every request. poe.ninja's API docs ask clients to name
/// themselves and a contact; the repository is the contact.
pub const USER_AGENT: &str = concat!(
    "poe2-cli/",
    env!("CARGO_PKG_VERSION"),
    " (+",
    env!("CARGO_PKG_REPOSITORY"),
    ")"
);
