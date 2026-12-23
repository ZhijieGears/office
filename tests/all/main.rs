//! What the description promises, from outside.

mod broken;
mod common;
mod csv;
#[cfg(feature = "document")]
mod document;
#[cfg(feature = "edit")]
mod edit;
#[cfg(feature = "formats")]
mod formats;
mod kinds;
mod looks;
#[cfg(feature = "password")]
mod password;
mod read;
#[cfg(feature = "template")]
mod sheet;
#[cfg(feature = "template")]
mod word;
mod write;
