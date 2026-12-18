//! Logging helpers that add the plugin prefix to every host log line.

use crate::abi::{Host, LogLevel};

const PREFIX: &str = "omezhka: ";

fn log(host: Host, level: LogLevel, message: &str) {
    let mut line = String::with_capacity(PREFIX.len() + message.len());
    line.push_str(PREFIX);
    line.push_str(message);
    host.log(level, &line);
}

pub(crate) fn info(host: Host, message: &str) {
    log(host, LogLevel::Info, message);
}

pub(crate) fn warn(host: Host, message: &str) {
    log(host, LogLevel::Warn, message);
}
