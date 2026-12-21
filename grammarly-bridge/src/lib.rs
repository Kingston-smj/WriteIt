mod commands;
mod config;
mod platform;
mod shortcut;

pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            commands::grab_selection,
            commands::read_primary,
            commands::read_clipboard,
            commands::copy_to_clipboard,
            commands::show_editor,
            commands::hide_editor,
            commands::reload_editor,
            commands::open_editor_in_browser,
            commands::set_shortcut,
            commands::status,
        ])
        .setup(|app| {
            // The hotkey is a convenience, not a requirement: if the portal
            // cannot bind it the toolbar still works with its own buttons.
            let handle = app.handle().clone();
            let app_id = app.config().identifier.clone();
            tauri::async_runtime::spawn(async move {
                let result = shortcut::run(&app_id, move |_event| {
                    let handle = handle.clone();
                    tauri::async_runtime::spawn(async move {
                        match commands::grab_and_show(&handle).await {
                            Ok(text) => {
                                println!(
                                    "[grammarly-bridge] grabbed {} characters",
                                    text.chars().count()
                                );
                            }
                            Err(error) => {
                                eprintln!("[grammarly-bridge] grab failed: {error}");
                            }
                        }
                    });
                })
                .await;

                match result {
                    Ok(()) => commands::mark_shortcut_registered(),
                    Err(error) => eprintln!("[grammarly-bridge] hotkey unavailable: {error:#}"),
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running grammarly-bridge");
}
