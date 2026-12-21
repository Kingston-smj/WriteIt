//! Probe: can a background Wayland client observe — or set — the primary
//! selection on this compositor?
//!
//! GNOME does not implement `ext-data-control`/`wlr-data-control` (see
//! `examples/probe.rs`), so this checks the older `zwp_primary_selection_v1`
//! protocol instead, plus whether the core clipboard is broadcast.
//!
//! ```text
//! cargo run --example selection_probe -- listen   # print any selection events
//! cargo run --example selection_probe -- set      # try to own the selection
//! ```

use std::time::Duration;

use wayland_client::protocol::{
    wl_data_device, wl_data_device_manager, wl_data_offer, wl_registry, wl_seat,
};
use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle};
use wayland_protocols::wp::primary_selection::zv1::client::{
    zwp_primary_selection_device_manager_v1, zwp_primary_selection_device_v1,
    zwp_primary_selection_offer_v1, zwp_primary_selection_source_v1,
};

type PrimaryManager = zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1;
type PrimaryDevice = zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1;
type PrimarySource = zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1;
type PrimaryOffer = zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1;

#[derive(Default)]
struct State {
    seat: Option<wl_seat::WlSeat>,
    primary_manager: Option<PrimaryManager>,
    clipboard_manager: Option<wl_data_device_manager::WlDataDeviceManager>,
    /// MIME types seen on primary-selection offers.
    primary_offers: Vec<String>,
    /// MIME types seen on clipboard offers.
    clipboard_offers: Vec<String>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        else {
            return;
        };
        match interface.as_str() {
            "wl_seat" => state.seat = Some(registry.bind(name, version.min(7), qh, ())),
            "zwp_primary_selection_device_manager_v1" => {
                state.primary_manager = Some(registry.bind(name, 1, qh, ()));
            }
            "wl_data_device_manager" => {
                state.clipboard_manager = Some(registry.bind(name, version.min(3), qh, ()));
            }
            other => println!("  [global] {other} (v{version})"),
        }
    }
}

impl Dispatch<PrimaryDevice, ()> for State {
    fn event(
        _: &mut Self,
        _: &PrimaryDevice,
        event: zwp_primary_selection_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_primary_selection_device_v1::Event::DataOffer { offer } => {
                println!("  [primary] data_offer {offer:?}");
            }
            zwp_primary_selection_device_v1::Event::Selection { id } => match id {
                Some(offer) => println!("  [primary] SELECTION OFFER received: {offer:?}"),
                None => println!("  [primary] selection cleared"),
            },
            _ => {}
        }
    }
}

impl Dispatch<PrimaryOffer, ()> for State {
    fn event(
        state: &mut Self,
        _: &PrimaryOffer,
        event: zwp_primary_selection_offer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_primary_selection_offer_v1::Event::Offer { mime_type } = event {
            println!("  [primary] offer mime: {mime_type}");
            state.primary_offers.push(mime_type);
        }
    }
}

impl Dispatch<PrimarySource, ()> for State {
    fn event(
        _: &mut Self,
        _: &PrimarySource,
        event: zwp_primary_selection_source_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            // Someone pasted from us: write the payload into the offered fd.
            zwp_primary_selection_source_v1::Event::Send { mime_type, fd } => {
                println!("  [primary] PASTE REQUEST for {mime_type}");
                use std::io::Write;
                let mut file = std::fs::File::from(fd);
                let _ = file.write_all(b"hello from selection_probe");
            }
            zwp_primary_selection_source_v1::Event::Cancelled => {
                println!("  [primary] our source was CANCELLED (someone else took over)");
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for State {
    fn event(
        _: &mut Self,
        _: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::Selection { id } => match id {
                Some(offer) => println!("  [clipboard] SELECTION OFFER received: {offer:?}"),
                None => println!("  [clipboard] selection cleared"),
            },
            wl_data_device::Event::DataOffer { id } => {
                println!("  [clipboard] data_offer {id:?}");
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_data_offer::WlDataOffer, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_data_offer::WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            println!("  [clipboard] offer mime: {mime_type}");
            state.clipboard_offers.push(mime_type);
        }
    }
}

delegate_noop!(State: ignore wl_seat::WlSeat);
delegate_noop!(State: ignore wl_data_device_manager::WlDataDeviceManager);
delegate_noop!(State: ignore PrimaryManager);

fn connect() -> (Connection, wayland_client::EventQueue<State>, State) {
    let conn = Connection::connect_to_env().expect("could not connect to the Wayland compositor");
    let queue = conn.new_event_queue();
    let state = State::default();
    (conn, queue, state)
}

fn listen() {
    let (conn, mut queue, mut state) = connect();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    queue.roundtrip(&mut state).expect("registry roundtrip");

    println!(
        "advertised: primary_manager={} clipboard_manager={}",
        state.primary_manager.is_some(),
        state.clipboard_manager.is_some(),
    );

    let seat = state.seat.clone().expect("no wl_seat advertised");
    if let Some(manager) = &state.primary_manager {
        manager.get_device(&seat, &qh, ());
    }
    if let Some(manager) = &state.clipboard_manager {
        manager.get_data_device(&seat, &qh, ());
    }
    queue.roundtrip(&mut state).expect("device roundtrip");

    println!("listening for selection events (Ctrl+C to stop)…");
    loop {
        if let Err(error) = queue.blocking_dispatch(&mut state) {
            eprintln!("dispatch error: {error:?}");
            break;
        }
    }
    let _ = state;
}

fn set() {
    let (conn, mut queue, mut state) = connect();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    queue.roundtrip(&mut state).expect("registry roundtrip");

    let seat = state.seat.clone().expect("no wl_seat advertised");
    let manager = state
        .primary_manager
        .clone()
        .expect("no zwp_primary_selection_device_manager_v1 advertised");

    let device = manager.get_device(&seat, &qh, ());
    let source = manager.create_source(&qh, ());
    queue.roundtrip(&mut state).expect("object roundtrip");

    source.offer("text/plain;charset=utf-8".to_string());
    // Serial 0: compositors that validate input serials may reject this.
    device.set_selection(Some(&source), 0);

    if let Err(error) = queue.roundtrip(&mut state) {
        eprintln!("set_selection rejected: {error:?}");
        return;
    }
    println!("set_selection accepted; waiting 5s for paste requests/cancellations…");

    std::thread::sleep(Duration::from_secs(5));
    conn.flush().ok();
    // Dispatch whatever arrived in the meantime (a cancellation would print).
    if let Err(error) = queue.roundtrip(&mut state) {
        eprintln!("dispatch after wait failed: {error:?}");
        return;
    }
    println!("done — see above for CANCELLED / PASTE REQUEST lines.");
    let _ = device;
    let _ = source;
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("listen") => listen(),
        Some("set") => set(),
        _ => {
            eprintln!("usage: selection_probe <listen|set>");
            std::process::exit(2);
        }
    }
}
