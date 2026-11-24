//! Rust AIDL bridge clients for the QTI UIM remote service.
//!
//! The AIDL definitions are shared with the C++ frontends and compiled by
//! `rsbinder-aidl` in `build.rs`, so the wire layout stays identical to the
//! NDK/C++ generated bindings used by `bridge.cpp` and `bridge_net.cpp`.

rsbinder::include_aidl!("uimremote");

/// Generated client-side interfaces (`vendor.qti...uim_remote_client`).
pub mod client {
    pub use crate::vendor::qti::hardware::radio::uim_remote_client::IUimRemoteServiceClient::*;
    pub use crate::vendor::qti::hardware::radio::uim_remote_client::IUimRemoteServiceClientIndication::*;
    pub use crate::vendor::qti::hardware::radio::uim_remote_client::IUimRemoteServiceClientResponse::*;
    pub use crate::vendor::qti::hardware::radio::uim_remote_client::UimRemoteClientAppInfo::*;
    pub use crate::vendor::qti::hardware::radio::uim_remote_client::UimRemoteClientCardInitStatusType::*;
    pub use crate::vendor::qti::hardware::radio::uim_remote_client::UimRemoteEventReqType::*;
}

/// Generated server-side interfaces (`vendor.qti...uim_remote_server`).
pub mod server {
    pub use crate::vendor::qti::hardware::radio::uim_remote_server::IUimRemoteServiceServer::*;
    pub use crate::vendor::qti::hardware::radio::uim_remote_server::IUimRemoteServiceServerIndication::*;
    pub use crate::vendor::qti::hardware::radio::uim_remote_server::IUimRemoteServiceServerResponse::*;
}

pub mod common;
pub mod net;
pub mod qmi;
pub mod secure_channel;
