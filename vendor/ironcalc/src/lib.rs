//! crates.io の ironcalc 0.9.1 の写し（PPEW.md）。

#![doc(
    html_logo_url = "https://raw.githubusercontent.com/ironcalc/ironcalc/main/assets/logo.png",
    html_favicon_url = "https://raw.githubusercontent.com/ironcalc/ironcalc/main/assets/favicon.ico"
)]

pub mod compare;
pub mod error;
pub mod export;
pub mod import;
pub mod util;
pub use ironcalc_base as base;

#[cfg(feature = "mock_time")]
pub mod mock_time;
