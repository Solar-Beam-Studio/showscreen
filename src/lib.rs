pub mod a11y;
pub mod ai_bridge;
pub mod capture;
pub mod codec;
pub mod host;
pub mod input;
pub mod protocol;
pub mod rendezvous;
pub mod theme;
pub mod transport;
pub mod ui;
pub mod viewer;

pub fn version() -> &'static str {
    env!("SHOWSCREEN_BUILD_VERSION")
}
