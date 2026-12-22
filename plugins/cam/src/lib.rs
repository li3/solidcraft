//! The ordered CAM document, edit commands and compiler are shared by the CLI and plugin.
pub mod cutting;
pub mod dialog;
pub mod edit;
pub mod floor;
pub mod job;
pub mod layers;
#[cfg(not(target_arch = "wasm32"))]
pub mod migrate;
pub mod planner;
#[cfg(target_arch = "wasm32")]
mod plugin;
pub mod posts;
pub mod review;
pub mod sketch;
pub mod viewport;
pub type Res<T> = Result<T, String>;
pub fn ensure(ok: bool, reason: &str) -> Res<()> {
    if ok { Ok(()) } else { Err(reason.into()) }
}
