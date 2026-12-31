//! System commands: tray, opening external links, devtools, dev log.

use tauri::{AppHandle, State};
use tracing::{debug, error, info, warn};

use super::run_blocking;
use crate::error::AppError;
use crate::services::{config::ConfigStore, db::Db};
use crate::state::AppState;

/// URL schemes allowed to be opened in an external program.
/// Everything else (file:, javascript:, arbitrary exe schemes) is rejected.
const ALLOWED_SCHEMES: [&str; 6] = ["http", "https", "mailto", "tel", "callto", "trueconf"];

/// Updates tray menu items with the current i18n strings from the frontend.
#[tauri::command]
pub fn update_tray_menu(
    app: AppHandle,
    open_text: String,
    quit_text: String,
) -> Result<(), AppError> {
    #[cfg(desktop)]
    {
        use tauri::menu::{Menu, MenuItem};

        if let Some(tray) = app.tray_by_id(crate::TRAY_ID) {
            let show_item = MenuItem::with_id(&app, "show", open_text, true, None::<&str>)
                .map_err(|e| AppError::Internal(e.to_string()))?;
            let quit_item = MenuItem::with_id(&app, "quit", quit_text, true, None::<&str>)
                .map_err(|e| AppError::Internal(e.to_string()))?;
            let menu = Menu::with_items(&app, &[&show_item, &quit_item])
                .map_err(|e| AppError::Internal(e.to_string()))?;
            tray.set_menu(Some(menu))
                .map_err(|e| AppError::Internal(e.to_string()))?;
        }
    }
    #[cfg(not(desktop))]
    {
        let _ = (&app, open_text, quit_text);
    }
    Ok(())
}

/// Opens a URL in an external program (mail, TrueConf, browser).
///
/// Implemented by launching the OS helper directly **without a command shell**,
/// so shell injections via URL content are impossible; the scheme and characters
/// additionally validated against an allow-list. Spawn failures are reported to
/// the user as a generic message; the raw io::Error (which may contain paths or
/// handler details) stays in the tracing log only.
#[tauri::command]
pub fn open_external(url: String) -> Result<(), AppError> {
    validate_external_url(&url)?;
    launch_validated_external(&url)
}

fn open_contact_external_at_epoch(
    dir: &std::path::Path,
    db: &Db,
    epoch: u64,
    url: &str,
    dispatch: impl FnOnce(&str) -> Result<(), AppError>,
) -> Result<(), AppError> {
    // Keep PII-bearing contact URLs and malformed scheme text out of errors.
    validate_external_url(url)
        .map_err(|_| AppError::Validation("Invalid contact external link".into()))?;
    ConfigStore::with_current_directory_view(dir, db, epoch, || dispatch(url))
}

/// A contact link may only launch for the current directory epoch.
/// No lock is held for an external application's lifetime or network I/O.
#[tauri::command]
pub async fn open_contact_external(
    url: String,
    visibility_epoch: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let epoch = super::contacts::parse_visibility_epoch(&visibility_epoch)?;
    let dir = state.config_dir.clone();
    let db = state.db.clone();
    run_blocking(move || {
        open_contact_external_at_epoch(&dir, &db, epoch, &url, launch_validated_external)
    })
    .await
}

fn launch_validated_external(url: &str) -> Result<(), AppError> {
    #[cfg(target_os = "windows")]
    let (program, prefix): (&str, Option<&str>) = ("rundll32", Some("url.dll,FileProtocolHandler"));
    #[cfg(target_os = "macos")]
    let (program, prefix): (&str, Option<&str>) = ("open", None);
    #[cfg(all(unix, not(target_os = "macos")))]
    let (program, prefix): (&str, Option<&str>) = ("xdg-open", None);

    spawn_external(program, prefix, url)
}

fn spawn_external(program: &str, prefix: Option<&str>, url: &str) -> Result<(), AppError> {
    let mut command = std::process::Command::new(program);
    if let Some(prefix) = prefix {
        command.arg(prefix);
    }
    command.arg(url);

    command.spawn().map_err(|e| {
        // The URL may carry PII (e.g. a mailto address), so it is not logged;
        // program name and raw error are safe for the log, not for IPC details.
        error!(target: "system", program, error = %e, "external link handler failed to start");
        AppError::Internal("не удалось открыть ссылку".into())
    })?;
    Ok(())
}

fn validate_external_url(url: &str) -> Result<(), AppError> {
    const MAX_LEN: usize = 2048;

    if url.len() > MAX_LEN {
        return Err(AppError::Validation("Ссылка слишком длинная".into()));
    }
    if url
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '"' || c == '\'')
    {
        return Err(AppError::Validation(
            "Ссылка содержит недопустимые символы".into(),
        ));
    }
    let scheme = url
        .split_once("://")
        .map(|(scheme, _)| scheme)
        .or_else(|| url.split_once(':').map(|(scheme, _)| scheme))
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| AppError::Validation("Ссылка без схемы".into()))?;

    // Validate scheme syntax: must start with ASCII letter, contain only
    // ASCII letters, digits, '+', '-' or '.'.
    if !scheme.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return Err(AppError::Validation(format!(
            "Схема «{scheme}» имеет недопустимый синтаксис"
        )));
    }
    if !scheme
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.')
    {
        return Err(AppError::Validation(format!(
            "Схема «{scheme}» имеет недопустимый синтаксис"
        )));
    }

    if !ALLOWED_SCHEMES.contains(&scheme.as_str()) {
        return Err(AppError::Validation(format!(
            "Схема «{scheme}» не разрешена к открытию"
        )));
    }
    Ok(())
}

/// Opens DevTools. Works only in a debug build: in release the command
/// registered but is a no-op (the tauri devtools feature is not enabled).
#[tauri::command]
pub fn open_devtools(window: tauri::WebviewWindow) {
    #[cfg(debug_assertions)]
    window.open_devtools();
    #[cfg(not(debug_assertions))]
    let _ = window;
}

/// Prints a frontend dev logger record in the terminal.
///
/// In dev mode (`npm run tauri dev`) the frontend duplicates its `devLog`
/// into the process stdout - the same console Vite and tracing already write to -
/// via this Rust command. In release the command is not called: the frontend strips
/// `devLog` calls at the build stage (`import.meta.env.DEV`), while the GUI process
/// has no console (`windows_subsystem = "windows"`) and writes nowhere.
#[tauri::command]
pub fn dev_log(scope: String, message: String) {
    let scope: String = scope.chars().take(64).collect();
    let message: String = message.chars().take(4096).collect();
    info!(target: "frontend", "[phonebook:{scope}] {message}");
}

/// Writing a frontend error to the release build's file log. Called from
/// ErrorBoundary and window handlers, where `console.*` is unavailable to the user.
#[tauri::command]
pub fn frontend_log(level: String, scope: String, message: String) {
    let scope: String = scope.chars().take(64).collect();
    let message: String = message.chars().take(4096).collect();
    match level.as_str() {
        "error" => error!(target: "frontend", "[phonebook:{scope}] {message}"),
        "warn" => warn!(target: "frontend", "[phonebook:{scope}] {message}"),
        "debug" => debug!(target: "frontend", "[phonebook:{scope}] {message}"),
        _ => info!(target: "frontend", "[phonebook:{scope}] {message}"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn contact_external_dispatch_checks_url_and_confirmed_epoch_without_launching() {
        use super::{open_contact_external_at_epoch, Db};
        use std::cell::Cell;
        let db = Db::open_in_memory().unwrap();
        let mut random = [0; 16];
        getrandom::getrandom(&mut random).unwrap();
        let dir = std::env::temp_dir().join(format!(
            "phonebook-contact-action-{:032x}",
            u128::from_le_bytes(random)
        ));
        assert!(!dir.exists());
        let before = db.visibility_epoch().unwrap();
        db.hide_directory_sources(&["synthetic"]).unwrap();
        let current = db.visibility_epoch().unwrap();
        let calls = Cell::new(0);
        let fake = |_url: &str| {
            calls.set(calls.get() + 1);
            Ok(())
        };
        assert!(open_contact_external_at_epoch(
            &dir,
            &db,
            before,
            "mailto:synthetic@example.invalid",
            fake
        )
        .is_err());
        assert!(open_contact_external_at_epoch(&dir, &db, current, "file:///test", fake).is_err());
        assert_eq!(calls.get(), 0);
        assert!(open_contact_external_at_epoch(
            &dir,
            &db,
            current,
            "mailto:synthetic@example.invalid",
            fake
        )
        .is_ok());
        assert_eq!(calls.get(), 1);
        assert!(!dir.exists());
    }

    use super::*;

    #[test]
    fn allows_expected_schemes() {
        for url in [
            "https://github.com/KirillGrachev",
            "http://intranet.local/page",
            "mailto:ivanov@kmaruda.ru",
            "tel:+74951234567",
            "trueconf:chat:ivanov",
        ] {
            assert!(
                validate_external_url(url).is_ok(),
                "{url} должен быть разрешён"
            );
        }
    }

    #[test]
    fn rejects_dangerous_urls() {
        for url in [
            "file:///C:/Windows/system32",
            "javascript:alert(1)",
            "ftp://host/file",
            "https://ok.ru\" & calc.exe",
            "https://ok.ru\nX-Injected: 1",
            "no-scheme-at-all",
            &format!("https://{}", "a".repeat(3000)),
        ] {
            assert!(
                validate_external_url(url).is_err(),
                "{url} должен быть отклонён"
            );
        }
    }

    #[test]
    fn spawn_error_does_not_leak_details() {
        let url = "https://example.com/page?token=super-secret";
        let err = spawn_external("phonebook-no-such-handler-xyz", None, url)
            .expect_err("запуск несуществующей программы должен завершаться ошибкой");

        match err {
            AppError::Internal(message) => {
                assert_eq!(message, "не удалось открыть ссылку");
                assert!(!message.contains("super-secret"));
                assert!(!message.contains(url));
                assert!(!message.contains("phonebook-no-such-handler-xyz"));
            }
            other => panic!("ожидался AppError::Internal, получен: {other}"),
        }
    }

    #[test]
    fn rejects_malformed_scheme() {
        for url in [
            "1http://example.com",
            "-scheme://host",
            ".bad://host",
            "+plus://host",
            "héllo://host",
            "ht tp://host",
            "sc!eme://host",
        ] {
            assert!(
                validate_external_url(url).is_err(),
                "{url} должен быть отклонён (недопустимая схема)"
            );
        }
    }
}
