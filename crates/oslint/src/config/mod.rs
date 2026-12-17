// mod.rs
//! Configuration: locating and parsing config files, and resolving the effective
//! settings for each linted file.
mod load;
mod model;
mod overrides;
mod presets;
mod raw;
mod store;
mod yaml;

pub use model::{Config, ConfigError};
pub use store::{ConfigStore, ResolvedConfig};
