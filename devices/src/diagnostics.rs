//! Stands in for BatTray's diagnostics, which collect a report to attach to an issue.
//! Nothing is collected here: the calls stay in the readers so that later versions of
//! them can be merged. `interface_name` is BatTray's own (MIT, see lib.rs): the readers
//! recognise a collection by it.

#[derive(Clone, Copy)]
pub enum IoOutcome {
    Read,
    Write,
    Timeout,
    Error,
}

#[derive(Clone, Copy)]
pub struct ProbeKey;

pub fn opened(_path: &[u16], _success: bool) -> Option<ProbeKey> {
    None
}

pub fn io(_key: Option<ProbeKey>, _outcome: IoOutcome) {}

pub fn listener_result(_path: &[u16], _describe: impl FnOnce() -> String) {}

pub fn protocol_result(_path: &[u16], _describe: impl FnOnce() -> String) {}

pub fn interface_name(path: &str) -> String {
    let lower = path.to_ascii_lowercase();
    let device = lower.split('#').nth(1).unwrap_or(&lower);
    let mut parts: Vec<&str> = device
        .split('&')
        .filter(|component| {
            component
                .strip_prefix("mi_")
                .or_else(|| component.strip_prefix("col"))
                .is_some_and(|tail| {
                    tail.len() == 2 && tail.bytes().all(|byte| byte.is_ascii_hexdigit())
                })
        })
        .collect();
    if lower.starts_with(r"\\?\bth") || lower.contains("00001124") || lower.contains("00001812") {
        parts.push("bt");
    }
    if parts.is_empty() {
        "-".to_owned()
    } else {
        parts.join("&")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_collection_is_named_by_its_interface() {
        let usb = r"\\?\hid#vid_093a&pid_522c&mi_03&col02#7&123#0";
        assert_eq!(interface_name(usb), "mi_03&col02");
        let ble = r"\\?\hid#{00001812-0000-1000-8000-00805f9b34fb}_dev_vid&02046d_pid&b034\8&1";
        assert_eq!(interface_name(ble), "bt");
        assert_eq!(interface_name("x"), "-");
    }
}
