//! The only place the application knows the concrete providers. Registration is
//! by Rust trait object, identical on native and Wasm. The document stores data only.
use cam_post_altmill::AltMill;
use cam_postprocess::{PostProcessor, Registry, Result};
static OLD_DEFAULT: AltMill = AltMill;
static PROVIDERS: &[&dyn PostProcessor] = &[&OLD_DEFAULT];
pub fn registry() -> Result<Registry<'static>> {
    Registry::new(PROVIDERS)
}
pub fn legacy_id() -> String {
    OLD_DEFAULT.id().to_owned()
}
pub fn legacy_default(id: &str) -> bool {
    id == OLD_DEFAULT.id()
}
pub fn initial_settings() -> serde_json::Value {
    OLD_DEFAULT.defaults()
}
pub fn get(id: &str) -> Result<&'static dyn PostProcessor> {
    registry()?.find(id)
}
