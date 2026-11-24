use std::sync::Arc;

use uimremote_bridge::common;
use uimremote_bridge::qmi::QmiTransport;

fn main() {
    let transport = Arc::new(QmiTransport::new());
    if let Err(err) = common::run(transport) {
        eprintln!("bridge failed: {err}");
        std::process::exit(1);
    }
}
