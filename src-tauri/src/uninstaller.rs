#![cfg(windows)]

//! Native uninstaller for the MSI entry.
//!
//! `UninstallString` points at the application executable itself:
//! `kmaruda-phonebook.exe --uninstall`. The flag is handled before Tauri starts,
//! so no PowerShell/scripts are involved and the dialog is a normal Win32
//! TaskDialog. When the data checkbox is set, user data and Credential Manager
//! entries are removed before `msiexec /x` is launched elevated.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::core::{w, BOOL, HSTRING};
use windows::Win32::UI::Controls::{
    TaskDialogIndirect, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TASKDIALOG_BUTTON,
    TDF_ALLOW_DIALOG_CANCELLATION, TDF_SIZE_TO_CONTENT, TD_INFORMATION_ICON,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK, SW_SHOWNORMAL};
use winreg::enums::HKEY_LOCAL_MACHINE;
use winreg::RegKey;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const PRODUCT_NAME: &str = "KMAruda PhoneBook";
const CREDENTIAL_TARGET_SUFFIX: &str = ".kmaruda-phonebook";
const MAX_CREDENTIAL_TARGET_LEN: usize = 256;

/// True when the executable was started by the MSI `UninstallString`.
pub fn is_requested() -> bool {
    std::env::args_os().any(|arg| arg == OsStr::new("--uninstall"))
}

/// Show the native uninstall dialog and launch `msiexec /x` when confirmed.
pub fn run() -> ! {
    let Some(product_code) = product_code_arg().or_else(find_product_code) else {
        show_error("Не удалось найти установленный KMAruda PhoneBook.");
        std::process::exit(1);
    };

    let delete_data = match confirm() {
        Ok(Some(checked)) => checked,
        Ok(None) => std::process::exit(0), // cancel/close
        Err(error) => {
            show_error(&format!("Не удалось показать окно удаления: {error}"));
            std::process::exit(1);
        }
    };

    if delete_data {
        if let Err(error) = delete_app_data() {
            // Raw paths and OS error details stay in the log; the dialog shows a
            // generic message only.
            eprintln!("uninstaller: app data deletion failed: {error}");
            show_error("Не удалось удалить данные приложения.\nУдаление отменено.");
            std::process::exit(1);
        }
    }

    if let Err(error) = launch_msiexec(&product_code) {
        show_error(&format!("Не удалось запустить удаление:\n{error}"));
        std::process::exit(1);
    }

    // msiexec removes the executable; this process must release it first.
    std::process::exit(0);
}

/// Validates that `s` is a well-formed MSI product code (GUID).
///
/// A valid GUID string is exactly 38 characters:
///   `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`
/// where X is a hex digit [0-9a-fA-F] and hyphens appear at positions
/// 9, 14, 19, and 24 (0-indexed).
fn is_valid_product_code(s: &str) -> bool {
    if s.len() != 38 {
        return false;
    }

    let bytes = s.as_bytes();

    if bytes[0] != b'{' || bytes[37] != b'}' {
        return false;
    }

    if bytes[9] != b'-' || bytes[14] != b'-' || bytes[19] != b'-' || bytes[24] != b'-' {
        return false;
    }

    for (i, &b) in bytes.iter().enumerate() {
        if i == 0 || i == 37 {
            continue;
        }
        let is_hyphen = i == 9 || i == 14 || i == 19 || i == 24;
        if is_hyphen {
            continue;
        }
        if !b.is_ascii_hexdigit() {
            return false;
        }
    }

    true
}

fn product_code_arg() -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    let index = args.iter().position(|arg| arg == "--uninstall")?;
    let candidate = args.get(index + 1)?;
    if is_valid_product_code(candidate) {
        Some(candidate.clone())
    } else {
        None
    }
}

fn find_product_code() -> Option<String> {
    let uninstall = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall")
        .ok()?;

    for name in uninstall.enum_keys().flatten() {
        if !is_valid_product_code(&name) {
            continue;
        }
        let Ok(key) = uninstall.open_subkey(&name) else {
            continue;
        };
        if key.get_value::<String, _>("DisplayName").ok().as_deref() == Some(PRODUCT_NAME) {
            return Some(name);
        }
    }
    None
}

fn confirm() -> Result<Option<bool>, String> {
    let mut button = 0i32;
    let mut verification = BOOL(0);
    let buttons = [
        TASKDIALOG_BUTTON {
            nButtonID: 1,
            pszButtonText: w!("Удалить"),
        },
        TASKDIALOG_BUTTON {
            nButtonID: 2,
            pszButtonText: w!("Отмена"),
        },
    ];

    // TASKDIALOGCONFIG is packed and has no Default impl.
    let mut config: TASKDIALOGCONFIG = unsafe { std::mem::zeroed() };
    config.cbSize = std::mem::size_of::<TASKDIALOGCONFIG>() as u32;
    config.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_SIZE_TO_CONTENT;
    config.pszWindowTitle = w!("KMAruda PhoneBook");
    config.Anonymous1 = TASKDIALOGCONFIG_0 {
        pszMainIcon: TD_INFORMATION_ICON,
    };
    config.pszMainInstruction = w!("Удалить KMAruda PhoneBook?");
    config.pszContent = w!("Программа будет удалена с этого компьютера.");
    config.cButtons = 2;
    config.pButtons = buttons.as_ptr();
    config.nDefaultButton = 1;
    config.pszVerificationText = w!("Удалить данные приложения (настройки, кэш и пароли LDAP)");

    unsafe {
        TaskDialogIndirect(&config, Some(&mut button), None, Some(&mut verification))
            .map_err(|error| error.to_string())?;
    }

    match button {
        1 => Ok(Some(verification.as_bool())),
        2 => Ok(None),
        _ => Ok(None),
    }
}

fn launch_msiexec(product_code: &str) -> Result<(), String> {
    let parameters = HSTRING::from(format!("/x {product_code}"));
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            w!("msiexec.exe"),
            &parameters,
            None,
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        return Err(format!(
            "ShellExecute завершился с кодом {}",
            result.0 as isize
        ));
    }
    Ok(())
}

fn delete_app_data() -> Result<(), String> {
    let mut errors = Vec::new();

    stop_other_instances();

    for path in app_data_paths() {
        remove_dir_with_retries(&path, &mut errors);
    }

    delete_credentials();

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

/// Close another running copy of the app before deleting its database/cache.
/// The current process is excluded, otherwise this uninstaller kills itself.
fn stop_other_instances() {
    let current_pid = std::process::id();
    let filter = format!("PID ne {current_pid}");
    let _ = Command::new("taskkill")
        .args(["/F", "/IM", "kmaruda-phonebook.exe", "/FI", &filter])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    std::thread::sleep(std::time::Duration::from_millis(700));
}

fn app_data_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for variable in ["APPDATA", "LOCALAPPDATA"] {
        if let Some(root) = std::env::var_os(variable) {
            let root = PathBuf::from(root);
            paths.push(root.join("KMAruda PhoneBook"));
            // Older builds stored data under the reverse-DNS identifier.
            paths.push(root.join("com.kmaruda.phonebook"));
        }
    }
    paths
}

/// Remove `path` with retries for transient locks. A missing directory is not an
/// error: `remove_dir_all` reports `NotFound`, which means cleanup already
/// succeeded. Skipping a preliminary `exists()` check avoids the TOCTOU race.
fn remove_dir_with_retries(path: &Path, errors: &mut Vec<String>) {
    let mut last_error = None;
    for attempt in 0..3 {
        match std::fs::remove_dir_all(path) {
            Ok(()) => return,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(error) => {
                last_error = Some(error);
                if attempt + 1 < 3 {
                    std::thread::sleep(std::time::Duration::from_millis(700));
                }
            }
        }
    }
    if let Some(error) = last_error {
        errors.push(format!("не удалось удалить {}: {error}", path.display()));
    }
}

/// Credential targets are passed to `cmdkey /delete:{target}` as a single
/// argument (no shell involved), but cmdkey still parses the argument string
/// itself. Restricting names to a conservative charset and rejecting
/// option-like prefixes prevents a crafted credential entry from being
/// interpreted as extra options or arguments.
fn is_valid_credential_target(target: &str) -> bool {
    !target.is_empty()
        && target.len() <= MAX_CREDENTIAL_TARGET_LEN
        && target.ends_with(CREDENTIAL_TARGET_SUFFIX)
        && !target.starts_with('-')
        && target
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// Extract credential targets from `cmdkey /list` output.
///
/// Each line that contains the internal prefix `target=` is parsed by locating
/// that prefix and taking everything after it as the target name. Only names
/// passing `is_valid_credential_target` are kept, so crafted entries cannot
/// inject option-like or whitespace-containing strings into `cmdkey /delete`.
fn parse_cmdkey_targets(output: &str) -> BTreeSet<String> {
    let mut targets = BTreeSet::new();
    for line in output.lines() {
        if let Some(pos) = line.find("target=") {
            let target = &line[pos + 7..];
            if is_valid_credential_target(target) {
                targets.insert(target.to_string());
            }
        }
    }
    targets
}

fn delete_credentials() {
    let mut targets: BTreeSet<String> = BTreeSet::new();
    targets.insert("db-key.kmaruda-phonebook".into());
    targets.insert("db-key-backup.kmaruda-phonebook".into());

    if let Ok(output) = Command::new("cmdkey")
        .arg("/list")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        for target in parse_cmdkey_targets(&String::from_utf8_lossy(&output.stdout)) {
            targets.insert(target);
        }
    }

    for target in targets {
        let _ = Command::new("cmdkey")
            .arg(format!("/delete:{target}"))
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
}

fn show_error(message: &str) {
    let text = HSTRING::from(message);
    unsafe {
        MessageBoxW(None, &text, w!("KMAruda PhoneBook"), MB_OK | MB_ICONERROR);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_product_code_lowercase() {
        assert!(is_valid_product_code(
            "{01234567-89ab-cdef-0123-456789abcdef}"
        ));
    }

    #[test]
    fn valid_product_code_uppercase() {
        assert!(is_valid_product_code(
            "{01234567-89AB-CDEF-0123-456789ABCDEF}"
        ));
    }

    #[test]
    fn valid_product_code_mixed_case() {
        assert!(is_valid_product_code(
            "{aBcDeF12-3456-7890-abCd-ef1234567890}"
        ));
    }

    #[test]
    fn valid_product_code_all_zeros() {
        assert!(is_valid_product_code(
            "{00000000-0000-0000-0000-000000000000}"
        ));
    }

    #[test]
    fn valid_product_code_all_f() {
        assert!(is_valid_product_code(
            "{ffffffff-ffff-ffff-ffff-ffffffffffff}"
        ));
    }

    #[test]
    fn invalid_too_short() {
        assert!(!is_valid_product_code(
            "{1234567-1234-1234-1234-123456789012}"
        ));
    }

    #[test]
    fn invalid_too_long() {
        assert!(!is_valid_product_code(
            "{12345678-1234-1234-1234-1234567890123}"
        ));
    }

    #[test]
    fn invalid_missing_open_brace() {
        assert!(!is_valid_product_code(
            "12345678-1234-1234-1234-123456789012}"
        ));
    }

    #[test]
    fn invalid_missing_close_brace() {
        assert!(!is_valid_product_code(
            "{12345678-1234-1234-1234-123456789012"
        ));
    }

    #[test]
    fn invalid_non_hex_characters() {
        assert!(!is_valid_product_code(
            "{gggggggg-1234-1234-1234-123456789012}"
        ));
    }

    #[test]
    fn invalid_wrong_hyphen_positions() {
        // Hyphens at wrong positions.
        assert!(!is_valid_product_code("{123456-7812-34-1234-123456789012}"));
    }

    #[test]
    fn invalid_no_hyphens() {
        assert!(!is_valid_product_code("{12345678123412341234123456789012}"));
    }

    #[test]
    fn invalid_empty_string() {
        assert!(!is_valid_product_code(""));
    }

    #[test]
    fn invalid_plain_text() {
        assert!(!is_valid_product_code("hello world"));
    }

    #[test]
    fn invalid_command_injection_semicolon() {
        // Attempt to inject via semicolon inside braces.
        assert!(!is_valid_product_code(
            "{12345678-1234-1234-1234;rm -rf /}-1234567890}"
        ));
    }

    #[test]
    fn invalid_command_injection_ampersand() {
        assert!(!is_valid_product_code(
            "{1234567&calc.exe-1234-1234-1234-12345678901}"
        ));
    }

    #[test]
    fn invalid_command_injection_pipe() {
        assert!(!is_valid_product_code(
            "{1234567|calc.exe-1234-1234-1234-1234567890}"
        ));
    }

    #[test]
    fn invalid_command_injection_backtick() {
        assert!(!is_valid_product_code(
            "{`calc.exe`-1234-1234-1234-12345678901}"
        ));
    }

    #[test]
    fn invalid_command_injection_dollar() {
        assert!(!is_valid_product_code(
            "{$(calc.exe)-1234-1234-1234-1234567890}"
        ));
    }

    #[test]
    fn invalid_nested_braces() {
        assert!(!is_valid_product_code(
            "{{12345678-1234-1234-1234-12345678901}}"
        ));
    }

    #[test]
    fn invalid_spaces_in_guid() {
        assert!(!is_valid_product_code(
            "{1234567 8-1234-1234-1234-12345678901}"
        ));
    }

    #[test]
    fn invalid_extra_trailing_chars() {
        assert!(!is_valid_product_code(
            "{12345678-1234-1234-1234-12345678901}extra"
        ));
    }

    #[test]
    fn invalid_leading_spaces() {
        assert!(!is_valid_product_code(
            "  {12345678-1234-1234-1234-12345678901}"
        ));
    }

    #[test]
    fn invalid_trailing_spaces() {
        assert!(!is_valid_product_code(
            "{12345678-1234-1234-1234-12345678901}  "
        ));
    }

    #[test]
    fn invalid_newline_injection() {
        assert!(!is_valid_product_code(
            "{12345678-1234-1234-1234-1234567\n890}"
        ));
    }

    #[test]
    fn invalid_null_byte_injection() {
        assert!(!is_valid_product_code(
            "{12345678-1234-1234-1234-1234567\089}"
        ));
    }

    #[test]
    fn invalid_double_dash_at_wrong_position() {
        assert!(!is_valid_product_code(
            "{12345678--1234-1234-1234-12345678901}"
        ));
    }

    #[test]
    fn invalid_braces_only() {
        assert!(!is_valid_product_code("{}"));
    }

    #[test]
    fn invalid_single_char() {
        assert!(!is_valid_product_code("{"));
    }

    #[test]
    fn parse_cmdkey_targets_normal_target() {
        let output = "Target: LegacyGeneric: target=db-key.kmaruda-phonebook\n\
                      Type: Generic\n";
        let targets = parse_cmdkey_targets(output);
        assert_eq!(targets.len(), 1);
        assert!(targets.contains("db-key.kmaruda-phonebook"));
    }

    #[test]
    fn parse_cmdkey_targets_rejects_whitespace() {
        let output = "Target: LegacyGeneric: target=my credential.kmaruda-phonebook\n";
        let targets = parse_cmdkey_targets(output);
        assert!(targets.is_empty());
    }

    #[test]
    fn parse_cmdkey_targets_rejects_equals_and_shell_chars() {
        let output = "Target: LegacyGeneric: target=foo=bar.kmaruda-phonebook\n\
                      Target: LegacyGeneric: target=a|b.kmaruda-phonebook\n\
                      Target: LegacyGeneric: target=a&b.kmaruda-phonebook\n";
        let targets = parse_cmdkey_targets(output);
        assert!(targets.is_empty());
    }

    #[test]
    fn parse_cmdkey_targets_rejects_option_like_names() {
        let output = "Target: LegacyGeneric: target=-x.kmaruda-phonebook\n\
                      Target: LegacyGeneric: target=/x.kmaruda-phonebook\n";
        let targets = parse_cmdkey_targets(output);
        assert!(targets.is_empty());
    }

    #[test]
    fn parse_cmdkey_targets_accepts_safe_names() {
        let output = "Target: LegacyGeneric: target=db-key-backup_2.kmaruda-phonebook\n";
        let targets = parse_cmdkey_targets(output);
        assert_eq!(targets.len(), 1);
        assert!(targets.contains("db-key-backup_2.kmaruda-phonebook"));
    }

    #[test]
    fn parse_cmdkey_targets_non_matching_target() {
        let output = "Target: LegacyGeneric: target=unrelated-credential\n\
                      Target: WindowsCredential: target=other-app-key.otherapp\n";
        let targets = parse_cmdkey_targets(output);
        assert!(targets.is_empty());
    }

    #[test]
    fn valid_credential_target_names() {
        assert!(is_valid_credential_target("db-key.kmaruda-phonebook"));
        assert!(is_valid_credential_target(
            "db-key-backup.kmaruda-phonebook"
        ));
        assert!(is_valid_credential_target("a_b.c-d.kmaruda-phonebook"));
    }

    #[test]
    fn invalid_credential_target_wrong_suffix() {
        assert!(!is_valid_credential_target("db-key.other-app"));
    }

    #[test]
    fn invalid_credential_target_empty() {
        assert!(!is_valid_credential_target(""));
    }

    #[test]
    fn invalid_credential_target_whitespace_and_control() {
        assert!(!is_valid_credential_target(
            "my credential.kmaruda-phonebook"
        ));
        assert!(!is_valid_credential_target("bad\nname.kmaruda-phonebook"));
        assert!(!is_valid_credential_target("bad\0name.kmaruda-phonebook"));
        assert!(!is_valid_credential_target("bad\tname.kmaruda-phonebook"));
    }

    #[test]
    fn invalid_credential_target_shell_chars() {
        assert!(!is_valid_credential_target("a&b.kmaruda-phonebook"));
        assert!(!is_valid_credential_target("a|b.kmaruda-phonebook"));
        assert!(!is_valid_credential_target("a>b.kmaruda-phonebook"));
        assert!(!is_valid_credential_target("a`b.kmaruda-phonebook"));
        assert!(!is_valid_credential_target("a$b.kmaruda-phonebook"));
    }

    #[test]
    fn invalid_credential_target_option_like() {
        assert!(!is_valid_credential_target("-x.kmaruda-phonebook"));
    }

    #[test]
    fn invalid_credential_target_too_long() {
        let name = "a".repeat(300);
        assert!(!is_valid_credential_target(&format!(
            "{name}.kmaruda-phonebook"
        )));
    }

    #[test]
    fn remove_dir_with_retries_removes_existing_directory() {
        let dir = std::env::temp_dir().join(format!("kmpb-uninstall-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("file.txt"), b"data").unwrap();

        let mut errors = Vec::new();
        remove_dir_with_retries(&dir, &mut errors);

        assert!(errors.is_empty());
        assert!(!dir.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_dir_with_retries_missing_path_is_silent() {
        let dir = std::env::temp_dir().join(format!(
            "kmpb-uninstall-test-missing-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);

        let mut errors = Vec::new();
        remove_dir_with_retries(&dir, &mut errors);

        assert!(errors.is_empty());
    }
}
