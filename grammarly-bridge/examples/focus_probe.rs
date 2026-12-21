//! Probe: does a *focused* Wayland client receive the primary selection and
//! the clipboard (i.e. does Mutter follow the "sent on keyboard focus" rule)?
//!
//! Maps a real window and logs keyboard focus plus every selection offer.
//!
//! ```text
//! cargo run --example focus_probe      # window opens, then watch the log
//! ```
//! Sequence to try: select text in another app, Ctrl+C something there, then
//! click the probe window. Offers arriving on focus mean the app can grab a
//! selection by taking focus.

use std::fs::File;
use std::io::Read;
use std::os::fd::AsFd;
use std::time::Duration;

use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer, wl_keyboard,
    wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::wp::primary_selection::zv1::client::{
    zwp_primary_selection_device_manager_v1, zwp_primary_selection_device_v1,
    zwp_primary_selection_offer_v1, zwp_primary_selection_source_v1,
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

type PrimaryManager = zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1;
type PrimaryDevice = zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1;
type PrimaryOffer = zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1;
type PrimarySource = zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1;

const WIDTH: i32 = 380;
const HEIGHT: i32 = 150;

#[derive(Default)]
struct State {
    running: bool,
    configured: bool,
    surface: Option<wl_surface::WlSurface>,
    buffer: Option<wl_buffer::WlBuffer>,
    wm_base: Option<xdg_wm_base::XdgWmBase>,
    xdg_surface: Option<xdg_surface::XdgSurface>,
    toplevel: Option<xdg_toplevel::XdgToplevel>,
    seat: Option<wl_seat::WlSeat>,
    primary_manager: Option<PrimaryManager>,
    clipboard_manager: Option<wl_data_device_manager::WlDataDeviceManager>,
    primary_mimes: Vec<String>,
    clipboard_mimes: Vec<String>,
    focused: bool,
}

/// Anything that can accept a paste request for an offer we received.
trait Receive {
    fn receive_mime(&self, mime: String, fd: std::os::fd::BorrowedFd<'_>);
}

impl Receive for PrimaryOffer {
    fn receive_mime(&self, mime: String, fd: std::os::fd::BorrowedFd<'_>) {
        self.receive(mime, fd);
    }
}

impl Receive for wl_data_offer::WlDataOffer {
    fn receive_mime(&self, mime: String, fd: std::os::fd::BorrowedFd<'_>) {
        self.receive(mime, fd);
    }
}

/// Read a selection offer's contents on a worker thread and print them.
fn read_offer(what: &'static str, mimes: &[String], offer: impl Receive) {
    let mime = mimes
        .iter()
        .find(|m| m.contains("text/plain") || m.contains("utf"))
        .or_else(|| mimes.first())
        .cloned();
    let Some(mime) = mime else {
        println!("  [{what}] offer had no MIME types");
        return;
    };

    let (reader, writer) = match std::io::pipe() {
        Ok(pair) => pair,
        Err(error) => {
            println!("  [{what}] pipe failed: {error}");
            return;
        }
    };
    offer.receive_mime(mime.clone(), writer.as_fd());
    drop(writer); // compositor holds the only remaining write end

    std::thread::spawn(move || {
        let mut reader = reader;
        let mut text = String::new();
        match reader.read_to_string(&mut text) {
            Ok(_) => {
                let shown: String = text.chars().take(120).collect();
                println!("  [{what}] READ via {mime}: {shown:?} ({} bytes)", text.len());
            }
            Err(error) => println!("  [{what}] read failed: {error}"),
        }
    });
}

impl State {
    fn init_window(&mut self, qh: &QueueHandle<State>) {
        let (Some(surface), Some(wm_base)) = (self.surface.clone(), self.wm_base.clone()) else {
            return;
        };
        if self.xdg_surface.is_some() {
            return;
        }
        let xdg_surface = wm_base.get_xdg_surface(&surface, qh, ());
        let toplevel = xdg_surface.get_toplevel(qh, ());
        toplevel.set_title("focus-probe (click me after selecting text)".into());
        toplevel.set_app_id("focus-probe".into());
        surface.commit();
        self.xdg_surface = Some(xdg_surface);
        self.toplevel = Some(toplevel);
    }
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
            "wl_compositor" => {
                let compositor: wl_compositor::WlCompositor =
                    registry.bind(name, version.min(4), qh, ());
                state.surface = Some(compositor.create_surface(qh, ()));
                state.init_window(qh);
            }
            "wl_shm" => {
                let shm: wl_shm::WlShm = registry.bind(name, 1, qh, ());
                let size = (WIDTH * HEIGHT * 4) as usize;
                let mut file = File::create("/tmp/opencode/focus_probe.buffer")
                    .expect("could not create buffer file");
                // Solid dark-teal fill (ARGB little-endian).
                let pixel: [u8; 4] = [0xE6, 0x1F, 0x3D, 0xFF]; // B G R A
                let row: Vec<u8> = pixel.repeat(WIDTH as usize);
                for _ in 0..HEIGHT {
                    std::io::Write::write_all(&mut file, &row).expect("buffer write");
                }
                drop(file);
                let file = File::open("/tmp/opencode/focus_probe.buffer").expect("reopen buffer");
                let pool = shm.create_pool(file.as_fd(), size as i32, qh, ());
                let buffer = pool.create_buffer(
                    0,
                    WIDTH,
                    HEIGHT,
                    WIDTH * 4,
                    wl_shm::Format::Argb8888,
                    qh,
                    (),
                );
                state.buffer = Some(buffer);
                if state.configured {
                    if let Some(surface) = &state.surface {
                        if let Some(buffer) = &state.buffer {
                            surface.attach(Some(buffer), 0, 0);
                            surface.commit();
                        }
                    }
                }
            }
            "xdg_wm_base" => {
                let wm_base: xdg_wm_base::XdgWmBase = registry.bind(name, version.min(6), qh, ());
                state.wm_base = Some(wm_base);
                state.init_window(qh);
            }
            "wl_seat" => {
                state.seat = Some(registry.bind(name, version.min(7), qh, ()));
            }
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

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for State {
    fn event(
        _: &mut Self,
        wm_base: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for State {
    fn event(
        state: &mut Self,
        xdg_surface: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial, .. } = event {
            xdg_surface.ack_configure(serial);
            state.configured = true;
            if let Some(surface) = &state.surface {
                if let Some(buffer) = &state.buffer {
                    surface.attach(Some(buffer), 0, 0);
                    surface.commit();
                }
            }
            println!("  [window] mapped/configured");
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for State {
    fn event(
        state: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel::Event::Close => state.running = false,
            xdg_toplevel::Event::Configure { width, height, .. } if width > 0 && height > 0 => {
                println!("  [window] resized to {width}x{height} (buffer stays fixed)");
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(
        _: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
        {
            if caps.contains(wl_seat::Capability::Keyboard) {
                seat.get_keyboard(qh, ());
            }
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Enter { surface, .. } => {
                state.focused = true;
                println!("  [focus] KEYBOARD ENTER (probe window focused) surface={surface:?}");
            }
            wl_keyboard::Event::Leave { .. } => {
                state.focused = false;
                println!("  [focus] keyboard left the probe window");
            }
            wl_keyboard::Event::Key { key, .. } if key == 1 => state.running = false,
            _ => {}
        }
    }
}

impl Dispatch<PrimaryDevice, ()> for State {
    fn event(
        state: &mut Self,
        _: &PrimaryDevice,
        event: zwp_primary_selection_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_primary_selection_device_v1::Event::DataOffer { .. } => {
                state.primary_mimes.clear();
            }
            zwp_primary_selection_device_v1::Event::Selection { id } => match id {
                Some(offer) => {
                    println!(
                        "  [primary] SELECTION OFFER (mimes: {:?})",
                        state.primary_mimes
                    );
                    let mimes = state.primary_mimes.clone();
                    read_offer("primary", &mimes, offer);
                }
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
            println!("  [primary] mime: {mime_type}");
            state.primary_mimes.push(mime_type);
        }
    }
}

impl Dispatch<PrimarySource, ()> for State {
    fn event(
        _: &mut Self,
        _: &PrimarySource,
        _: zwp_primary_selection_source_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::DataOffer { .. } => state.clipboard_mimes.clear(),
            wl_data_device::Event::Selection { id } => match id {
                Some(offer) => {
                    println!(
                        "  [clipboard] SELECTION OFFER (mimes: {:?})",
                        state.clipboard_mimes
                    );
                    let mimes = state.clipboard_mimes.clone();
                    read_offer("clipboard", &mimes, offer);
                }
                None => println!("  [clipboard] selection cleared"),
            },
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
            println!("  [clipboard] mime: {mime_type}");
            state.clipboard_mimes.push(mime_type);
        }
    }
}

delegate_noop!(State: ignore wl_compositor::WlCompositor);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_buffer::WlBuffer);
delegate_noop!(State: ignore wl_data_device_manager::WlDataDeviceManager);
delegate_noop!(State: ignore PrimaryManager);

fn main() {
    let conn = Connection::connect_to_env().expect("no Wayland connection");
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();

    let mut state = State {
        running: true,
        ..Default::default()
    };

    conn.display().get_registry(&qh, ());
    queue.roundtrip(&mut state).expect("registry roundtrip");

    let seat = state.seat.clone().expect("no wl_seat");
    if let Some(manager) = &state.primary_manager {
        manager.get_device(&seat, &qh, ());
    }
    if let Some(manager) = &state.clipboard_manager {
        manager.get_data_device(&seat, &qh, ());
    }
    queue.roundtrip(&mut state).expect("device roundtrip");

    println!(
        "focus probe running — primary={}, clipboard={}. Select text elsewhere, Ctrl+C it, then CLICK THIS WINDOW.",
        state.primary_manager.is_some(),
        state.clipboard_manager.is_some(),
    );

    let deadline = std::time::Instant::now() + Duration::from_secs(150);
    while state.running && std::time::Instant::now() < deadline {
        if let Err(error) = queue.blocking_dispatch(&mut state) {
            eprintln!("dispatch error: {error:?}");
            break;
        }
    }
    println!(
        "focus probe exiting (focused_at_end={}, got_primary={}, got_clipboard={})",
        state.focused,
        !state.primary_mimes.is_empty(),
        !state.clipboard_mimes.is_empty(),
    );
}
