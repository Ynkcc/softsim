use std::sync::Arc;

use uimremote_bridge::common;
use uimremote_bridge::net::NetTransport;

fn main() {
    let transport = Arc::new(NetTransport::new());
    if let Err(err) = common::run(transport) {
        eprintln!("bridge-net failed: {err}");
        std::process::exit(1);
    }
}
