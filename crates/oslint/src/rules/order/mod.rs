//! Built-in support for the `stylelint-order` plugin rules.
//!
//! The four rules keep the plugin's `order/` namespace and autofix semantics.

mod common;
pub mod custom_properties_alphabetical_order;
#[allow(clippy::module_inception)]
pub mod order;
pub mod properties_alphabetical_order;
pub mod properties_order;
mod shorthand_data;

pub use custom_properties_alphabetical_order::CustomPropertiesAlphabeticalOrder;
pub use order::Order;
pub use properties_alphabetical_order::PropertiesAlphabeticalOrder;
pub use properties_order::PropertiesOrder;

pub(crate) use order::is_valid_primary as is_valid_order_primary;
pub(crate) use properties_order::is_valid_primary as is_valid_properties_order_primary;
