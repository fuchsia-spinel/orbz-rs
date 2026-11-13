//! Networking for the Orbz Rust port: an HTTP/1.1 client that behaves like Torque's
//! `HTTPObject`, with TLS (rustls) on top.
//!
//! * [`target`] – parse `host[:port]` / `http(s)://host[:port]` addresses and decide on TLS
//! * [`http`] – request builder + incremental, size-limited response parser
//! * [`client`] – thread-per-request worker emitting [`client::NetEvent`]s
//! * `tls` (feature `tls`) – rustls configuration

pub mod client;
pub mod http;
pub mod link;
pub mod nat;
pub mod query;
pub mod secure;
pub mod ticket;
pub mod target;
#[cfg(feature = "tls")]
pub mod tls;

pub use client::{fetch, spawn_request, ClientConfig, Connector, DefaultConnector, NetEvent, NetMsg};
pub use http::{Method, RequestSpec};
pub use target::{Target, TlsPolicy};
