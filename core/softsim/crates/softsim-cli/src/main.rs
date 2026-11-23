use std::io::{self, Read};
use std::process::ExitCode;

use softsim_core::{RejectAuthenticator, SoftSim};

fn decode_hex(text: &str) -> Option<Vec<u8>> {
    let text: String = text.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks(2) {
        let high = (pair[0] as char).to_digit(16)?;
        let low = (pair[1] as char).to_digit(16)?;
        out.push(((high << 4) | low) as u8);
    }
    Some(out)
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let inputs = if arguments.is_empty() {
        let mut text = String::new();
        if let Err(error) = io::stdin().read_to_string(&mut text) {
            eprintln!("read stdin: {error}");
            return ExitCode::from(1);
        }
        text.lines().map(str::to_owned).collect()
    } else {
        arguments
    };

    let mut sim = SoftSim::new(Box::new(RejectAuthenticator));
    for input in inputs {
        let command = match decode_hex(&input) {
            Some(command) if !command.is_empty() => command,
            _ => {
                eprintln!("APDU must be a non-empty hex string");
                return ExitCode::from(1);
            }
        };
        let response = sim.transmit(&command);
        let encoded: String = response.iter().map(|byte| format!("{byte:02X}")).collect();
        println!("{encoded}");
    }
    ExitCode::SUCCESS
}
