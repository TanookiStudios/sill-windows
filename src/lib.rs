//! Sill for Windows: the host side of Sill's protocol, for Windows PCs. `main.rs` is the program;
//! the modules are a library so tests/conformance.rs can check them against Sill's Swift code.

#[cfg(feature = "sound")]
pub mod audio;
pub mod catalog;
pub mod clipboard;
pub mod cursor;
pub mod identity;
pub mod input;
pub mod log;
pub mod mdns;
pub mod menus;
pub mod net;
pub mod notice;
pub mod pair_window;
pub mod pairing;
pub mod prefs;
pub mod protocol;
pub mod server;
pub mod support;
pub mod tls;
pub mod update;
pub mod video;
pub mod i18n;
pub mod tray;
pub mod settings;
pub mod secure;
