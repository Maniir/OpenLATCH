//! OpenLATCH: SKY130 hard macros and ASAP7 standard-cell netlists.
//!
//! The generator places every cell and draws every wire itself
//! ([`array`], [`router`], [`layout`]). Magic, Netgen and OpenROAD then turn
//! the layout into a GDS, check it and time it ([`job`], [`verify`]).
//!
//! The `openlatch` binary reads an OpenRAM-style config file ([`config`],
//! [`options`]) and writes the macro's views ([`compiler`]). Tools that embed
//! the generator use [`Spec`], [`build`] and [`job::files`] directly:
//!
//! ```
//! let spec = openlatch::Spec::new("tags", 8, 16);
//! let macro_ = openlatch::build(&spec, openlatch::ROUTE_TIMEOUT).unwrap();
//! assert!(macro_.layout.lef(&macro_.edge_free).contains("MACRO tags"));
//! ```

pub mod array;
pub mod asap7;
pub mod cells;
pub mod compiler;
pub mod config;
pub mod datasheet;
pub mod job;
pub mod layout;
pub mod liberty;
pub mod log;
pub mod options;
pub mod router;
pub mod verify;
pub mod verilog;

pub use array::{Built, Spec, build, shape};

/// How long the router may take on one macro by default, so a congested
/// shape fails instead of hanging.
pub const ROUTE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(600);

/// Address bits for `n` words (at least one).
pub fn index_bits(n: u32) -> u32 {
    (32 - (n.max(1) - 1).leading_zeros()).max(1)
}
