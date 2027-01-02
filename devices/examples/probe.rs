//! Prints the devices found, without their ids, and how long two looks take:
//! `cargo run -p notchneik-devices --example probe`.

#[cfg(windows)]
fn main() {
    use notchneik_devices::{Extra, Poller};
    use std::collections::HashSet;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::time::Instant;

    // `all` also reads what Brimsy has its own readers for.
    let all = std::env::args().any(|a| a == "all");
    let extra = Extra {
        standard_hid: all,
        bluetooth: all,
    };
    let mut poller = Poller::new(Arc::new(AtomicBool::new(false)), extra);
    for look in 1..=2 {
        let start = Instant::now();
        let found = poller.poll(&HashSet::new());
        println!(
            "look {look}: {} devices in {:?}",
            found.len(),
            start.elapsed()
        );
        for d in found {
            println!(
                "  {:?} over {:?}: {:?} %, charging {:?}, sleeping {}, left {:?}, right {:?}, case {:?}, maker {}",
                d.kind,
                d.connection,
                d.percent,
                d.charging,
                d.sleeping,
                d.left.map(|p| p.percent),
                d.right.map(|p| p.percent),
                d.case.map(|p| p.percent),
                d.usb.map_or("-".into(), |(v, _)| format!("{v:04X}")),
            );
        }
    }
}

#[cfg(not(windows))]
fn main() {}
