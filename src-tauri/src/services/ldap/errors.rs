//! LDAP error classification: AD authentication failure, anonymous search,
//! network failures. Message texts are user hints, not raw codes.

use ldap3::LdapError;
use tracing::debug;

use crate::error::AppError;

/// Classification of a search operation result code.
///
/// The most common case in live domains: `rc=1` (operationsError) with the text
/// "a successful bind must be completed" - the server forbids anonymous search.
/// Turn this into a clear instruction to fill in the account.
pub(super) fn classify_search_result(url: &str, result: &ldap3::LdapResult) -> AppError {
    let text = result.text.trim();
    debug!(target: "ldap", rc = result.rc, text_len = text.len(), "LDAP search result");

    let mentions_bind = text.contains("bind") || text.contains("DSID");
    if result.rc == 1 && mentions_bind {
        return AppError::LdapAuth(format!(
            "сервер {url} отклонил анонимный поиск: домен требует аутентификацию. \
             Заполните поля «Учётная запись» и «Пароль» в настройках Active Directory \
             и сохраните пароль."
        ));
    }
    AppError::LdapProtocol(format!(
        "поиск завершился с кодом {}, сервер: {url}",
        result.rc
    ))
}

pub(super) fn classify_error(url: &str, error: &LdapError) -> AppError {
    match error {
        LdapError::Timeout { .. } => AppError::LdapTimeout,
        LdapError::Io { source } => classify_io_error(url, source),
        LdapError::UnknownScheme(_) | LdapError::UrlParsing { .. } => {
            AppError::Validation(format!("Некорректный адрес LDAP-сервера: {url}"))
        }
        LdapError::FilterParsing => AppError::Validation("Некорректный фильтр поиска LDAP".into()),
        other => {
            let raw = other.to_string();
            debug!(target: "ldap", error_len = raw.len(), "LDAP error");
            let lower = raw.to_lowercase();
            if lower.contains("tls") || lower.contains("certificate") || lower.contains("ssl") {
                AppError::LdapTls(format!("Ошибка TLS/SSL при подключении к {url}"))
            } else {
                AppError::LdapProtocol(format!("Ошибка протокола LDAP: сервер {url}"))
            }
        }
    }
}

fn classify_io_error(url: &str, io: &std::io::Error) -> AppError {
    let raw = io.to_string();
    debug!(target: "ldap", kind = ?io.kind(), error_len = raw.len(), "LDAP I/O error");
    let lower = raw.to_lowercase();
    if lower.contains("certificate") || lower.contains("ssl") || lower.contains("tls") {
        return AppError::LdapTls(format!("Ошибка TLS/SSL при подключении к {url}"));
    }
    use std::io::ErrorKind;
    match io.kind() {
        ErrorKind::TimedOut => AppError::LdapTimeout,
        ErrorKind::ConnectionRefused => AppError::LdapUnreachable(format!(
            "{url} — подключение отклонено (проверьте адрес и порт)"
        )),
        ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::BrokenPipe => {
            AppError::LdapUnreachable(format!("{url} — соединение разорвано сервером"))
        }
        _ => AppError::LdapUnreachable(format!("{url} — ошибка соединения")),
    }
}

/// Human-readable explanation of an AD authentication failure.
///
/// AD returns a hexadecimal reason code in the error text
/// (`... data 52e, v4f7c`), which we translate into an understandable message.
pub fn auth_error_text(rc: u32, text: &str) -> String {
    debug!(target: "ldap", rc = rc, text_len = text.trim().len(), "LDAP auth error");

    if rc != 49 {
        return format!("Ошибка аутентификации LDAP (код {rc})");
    }
    match extract_ad_data_code(text).as_deref() {
        Some("525") => "пользователь не найден".to_string(),
        Some("52e") => "неверный логин или пароль".to_string(),
        Some("530") => "вход с текущей станции запрещён политикой".to_string(),
        Some("531") => "вход в это время запрещён политикой".to_string(),
        Some("532") => "срок действия пароля истёк".to_string(),
        Some("533") => "учётная запись отключена".to_string(),
        Some("701") => "срок действия учётной записи истёк".to_string(),
        Some("773") => "требуется смена пароля".to_string(),
        Some("775") => "учётная запись заблокирована (превышено число попыток входа)".to_string(),
        _ => format!("Ошибка аутентификации LDAP (код {rc})"),
    }
}

fn extract_ad_data_code(text: &str) -> Option<String> {
    let index = text.find("data ")?;
    let rest = &text[index + "data ".len()..];
    let code: String = rest.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    if code.is_empty() {
        None
    } else {
        Some(code.to_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_ad_auth_failures() {
        let text = "80090308: LdapErrText: AcceptSecurityContext error, data 52e, v4f7c";
        assert_eq!(auth_error_text(49, text), "неверный логин или пароль");

        let locked = "...data 775...";
        assert!(auth_error_text(49, locked).contains("заблокирована"));

        // Non-49 codes pass through the common format.
        assert!(auth_error_text(50, "insufficient access").contains("50"));
    }

    #[test]
    fn extracts_hex_data_code() {
        assert_eq!(
            extract_ad_data_code("data 52e, v4f7c").as_deref(),
            Some("52e")
        );
        assert_eq!(extract_ad_data_code("no code here"), None);
    }

    #[test]
    fn classifies_anonymous_search_rejection() {
        let result = ldap3::LdapResult {
            rc: 1,
            matched: String::new(),
            text: "000004DC: LdapErr: DSID-0C090D21, comment: In order to perform this operation, a successful bind must be completed on the connection., data 0, v4f7c".into(),
            refs: vec![],
            ctrls: vec![],
        };
        let err = classify_search_result("ldap://dc1", &result);
        match err {
            AppError::LdapAuth(message) => {
                assert!(message.contains("аутентификацию"), "{message}");
                assert!(message.contains("Пароль"), "{message}");
            }
            other => panic!("ожидался LdapAuth, получен {other:?}"),
        }
    }

    #[test]
    fn raw_server_text_not_leaked_into_user_messages() {
        // classify_search_result must not echo DSID or raw server text.
        let result = ldap3::LdapResult {
            rc: 1,
            matched: String::new(),
            text: "000004DC: LdapErr: DSID-0C090D21, comment: In order to perform this operation, a successful bind must be completed on the connection., data 0, v4f7c".into(),
            refs: vec![],
            ctrls: vec![],
        };
        let err = classify_search_result("ldap://dc1", &result);
        let msg = match &err {
            AppError::LdapAuth(m) => m.clone(),
            other => panic!("ожидался LdapAuth, получен {other:?}"),
        };
        assert!(
            !msg.contains("DSID"),
            "raw DSID leaked into user message: {msg}"
        );
        assert!(!msg.contains("0C090D21"), "raw server hex leaked: {msg}");

        // classify_search_result with non-bind rc=1 must not echo raw text.
        let result2 = ldap3::LdapResult {
            rc: 32,
            matched: String::new(),
            text: "SECRET-INTERNAL-DIAGNOSTIC noSuchObject".into(),
            refs: vec![],
            ctrls: vec![],
        };
        let err2 = classify_search_result("ldap://dc1", &result2);
        let msg2 = match &err2 {
            AppError::LdapProtocol(m) => m.clone(),
            other => panic!("ожидался LdapProtocol, получен {other:?}"),
        };
        assert!(
            !msg2.contains("SECRET-INTERNAL-DIAGNOSTIC"),
            "raw text leaked: {msg2}"
        );
        assert!(!msg2.contains("noSuchObject"), "raw text leaked: {msg2}");

        // auth_error_text for rc != 49 must not echo raw text.
        let auth_msg = auth_error_text(52, "SECRET-AUTH-DATA insufficient-access");
        assert!(
            !auth_msg.contains("SECRET-AUTH-DATA"),
            "raw auth text leaked: {auth_msg}"
        );
        assert!(
            !auth_msg.contains("insufficient-access"),
            "raw auth text leaked: {auth_msg}"
        );

        // auth_error_text for rc=49 with unknown data code must not echo raw text.
        let auth_msg2 = auth_error_text(49, "data abc, SECRET-UNKNOWN-CODE");
        assert!(
            !auth_msg2.contains("SECRET-UNKNOWN-CODE"),
            "raw auth text leaked: {auth_msg2}"
        );
    }
}
