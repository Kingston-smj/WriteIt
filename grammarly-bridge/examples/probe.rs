//! One-off probe: does this compositor expose the protocols we rely on?
//! Run with `cargo run --example probe`.

fn main() {
    match wl_clipboard_rs::utils::is_primary_selection_supported() {
        Ok(true) => println!("primary-selection support: yes"),
        Ok(false) => println!("primary-selection support: NO"),
        Err(error) => println!("primary-selection check failed: {error:?}"),
    }

    match wl_clipboard_rs::paste::get_contents(
        wl_clipboard_rs::paste::ClipboardType::Regular,
        wl_clipboard_rs::paste::Seat::Unspecified,
        wl_clipboard_rs::paste::MimeType::Text,
    ) {
        Ok((_, mime_type)) => println!("clipboard readable (mime: {mime_type})"),
        Err(error) => println!("clipboard read failed: {error}"),
    }

    match wl_clipboard_rs::paste::get_contents(
        wl_clipboard_rs::paste::ClipboardType::Primary,
        wl_clipboard_rs::paste::Seat::Unspecified,
        wl_clipboard_rs::paste::MimeType::Text,
    ) {
        Ok((_, mime_type)) => println!("primary selection readable (mime: {mime_type})"),
        Err(error) => println!("primary selection read failed: {error}"),
    }
}
