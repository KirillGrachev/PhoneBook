//! Connection setup and authentication (StartTLS/LDAPS, GSSAPI/SSPI).

use ldap3::{LdapConnAsync, LdapConnSettings};
use tokio::task::JoinHandle;
use tracing::{debug, info};

use crate::error::AppError;

use super::errors::{auth_error_text, classify_error};
use super::model::DirectoryCredentials;
use super::parse::non_empty;

/// LDAP connection together with the driver task.
///
/// `ldap3::drive!` starts the driver as a separate task and loses its handle.
/// After `unbind`, such a task may still live until the server closes the socket and
/// later write `socket shutdown error` to the log. We keep the handle ourselves and
/// stop the driver when the session is destroyed.
pub(super) struct LdapSession {
    pub(super) ldap: ldap3::Ldap,
    /// URL of the controller that accepted the connection.
    pub(super) url: String,
    pub(super) normal_auth_context: bool,
    driver: JoinHandle<()>,
}

impl Drop for LdapSession {
    fn drop(&mut self) {
        self.driver.abort();
    }
}

/// Tries each candidate URL in order and returns the first successful result.
///
/// The loop continues to the next candidate only while `retry` accepts the
/// error; when `retry` rejects it (auth, TLS, validation), the loop stops
/// immediately and returns that error. Retrying terminal failures against the
/// other controllers cannot succeed and risks an AD account lockout. When every
/// candidate fails with retryable errors, the last classified error is returned.
///
/// Extracted from the connection loop so the failover policy itself is unit
/// testable without a live LDAP server.
pub(super) async fn first_success<T, O, F, Fut>(
    items: &[T],
    retry: impl Fn(&AppError) -> bool,
    mut attempt: F,
) -> Result<O, AppError>
where
    F: FnMut(&T) -> Fut,
    Fut: std::future::Future<Output = Result<O, AppError>>,
{
    let mut last_error = None;
    for item in items {
        match attempt(item).await {
            Ok(value) => return Ok(value),
            Err(error) => {
                if !retry(&error) {
                    return Err(error);
                }
                last_error = Some(error);
            }
        }
    }

    Err(last_error.unwrap_or_else(|| {
        AppError::LdapUnreachable("ни один контроллер домена не ответил".into())
    }))
}

/// Failover continues only for transient bind failures (unreachable controller,
/// timeout). Auth, TLS, protocol and validation errors are terminal: retrying
/// them against other controllers cannot succeed and risks an AD account lockout.
fn is_transient_bind_error(error: &AppError) -> bool {
    matches!(error, AppError::LdapUnreachable(_) | AppError::LdapTimeout)
}

/// Connects to the first reachable controller of the failover list and binds.
///
/// Previously only TCP connect iterated the list while bind ran once, so a
/// reachable-but-refusing controller (replication lag, bad SPN) failed the whole
/// sync. Here both steps are retried per candidate, but only while the failure is
/// transient (unreachable, timeout): a terminal bind failure (auth, TLS, protocol,
/// validation) stops the failover immediately so the other controllers are not
/// hit with the same rejected credentials. The last classified error is reported
/// when every candidate fails transiently.
pub(super) async fn connect_and_bind(
    credentials: &DirectoryCredentials<'_>,
) -> Result<(LdapSession, u64), AppError> {
    let urls = url_candidates(credentials.ldap_url);
    if urls.is_empty() {
        return Err(AppError::Validation(
            "Адрес сервера должен начинаться с ldap:// или ldaps://".into(),
        ));
    }
    validate_transport_security(credentials)?;

    first_success(&urls, is_transient_bind_error, |url| {
        // Deref before the block: the async block must not capture the
        // per-call argument reference, or the future type would embed a
        // varying lifetime and fail the single-Fut bound.
        let url = *url;
        async move {
            let mut session = connect_single(credentials, url).await?;
            match bind(&mut session.ldap, credentials, url).await {
                Ok((bind_ms, normal_auth_context)) => {
                    session.normal_auth_context = normal_auth_context;
                    Ok((session, bind_ms))
                }
                Err(error) => {
                    // Dropping `session` aborts the driver task and closes the
                    // socket of the rejected controller before we move on.
                    debug!(code = error.code(), "LDAP connection attempt failed");

                    Err(error)
                }
            }
        }
    })
    .await
}

/// Connects to a single controller URL without iterating the failover list.
async fn connect_single(
    credentials: &DirectoryCredentials<'_>,
    url: &str,
) -> Result<LdapSession, AppError> {
    let start_tls = credentials.use_start_tls && url.starts_with("ldap://");
    let mut settings = LdapConnSettings::new().set_conn_timeout(credentials.connect_timeout());
    if start_tls {
        settings = settings.set_starttls(true);
    }
    if credentials.allow_invalid_tls {
        settings = settings.set_no_tls_verify(true);
    }

    let (conn, ldap) = LdapConnAsync::with_settings(settings, url)
        .await
        .map_err(|error| {
            let classified = classify_error(url, &error);
            debug!(code = classified.code(), "LDAP connection attempt failed");
            classified
        })?;

    // The connection driver must live for the whole time we work with LDAP.
    // Unlike `ldap3::drive!`, we keep the handle to terminate
    // the task together with the session, rather than leaving the socket until the
    // domain controller times out.
    let driver = tokio::spawn(async move {
        if let Err(error) = conn.drive().await {
            // A normal connection close after unbind also arrives
            // here; this is not a sync error, hence debug.
            debug!(error = %error, "LDAP: драйвер соединения завершён");
        }
    });
    if start_tls {
        info!("StartTLS выполнен для {url}");
    }
    Ok(LdapSession {
        ldap,
        url: url.to_string(),
        normal_auth_context: false,
        driver,
    })
}

/// Accepts one URL or a comma/semicolon separated failover list.
fn url_candidates(raw: &str) -> Vec<&str> {
    raw.split([',', ';'])
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .filter(|url| url.starts_with("ldap://") || url.starts_with("ldaps://"))
        .collect()
}

/// Extracts the host FQDN from an LDAP URL (needed for the SPN `ldap/<fqdn>` in GSSAPI).
/// `url::Url` strips ports and `userinfo@`, but keeps IPv6 brackets on non-special
/// schemes, so they are removed here: the SPN principal must not carry them.
/// The raw URL is the fallback for anything that does not parse.
#[cfg(any(windows, test))]
fn extract_host_fqdn(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_owned))
        .map(|host| host.trim_matches(['[', ']']).to_owned())
        .unwrap_or_else(|| url.to_owned())
}

/// Authentication: SASL GSSAPI under the current Windows session (if enabled),
/// otherwise a simple bind with the account, otherwise anonymously. Returns the duration, ms.
/// The LDAP password is a secret that must not be sent over `ldap://` without
/// StartTLS. Anonymous bind and GSSAPI do not use a password, so their
/// restriction does not apply; for a password, `ldaps://` or StartTLS is required.
fn validate_transport_security(credentials: &DirectoryCredentials<'_>) -> Result<(), AppError> {
    let has_password = credentials
        .password
        .is_some_and(|password| !password.trim().is_empty());
    let has_account = credentials.bind_dn.is_some_and(|dn| !dn.trim().is_empty());
    if !credentials.use_integrated_auth && has_account != has_password {
        return Err(AppError::Validation(
            "LDAP simple bind requires both account and password".into(),
        ));
    }
    let all_secure = url_candidates(credentials.ldap_url)
        .iter()
        .all(|url| url.starts_with("ldaps://") || credentials.use_start_tls);
    if has_password && !credentials.use_integrated_auth && !all_secure {
        return Err(AppError::LdapTls(
            "Пароль LDAP нельзя отправлять по ldap:// без StartTLS. \
             Включите StartTLS или используйте ldaps://."
                .into(),
        ));
    }
    Ok(())
}

pub(super) async fn bind(
    ldap: &mut ldap3::Ldap,
    credentials: &DirectoryCredentials<'_>,
    url: &str,
) -> Result<(u64, bool), AppError> {
    let started = std::time::Instant::now();

    if credentials.use_integrated_auth {
        #[cfg(windows)]
        {
            // Kerberos/NTLM ticket of the current logged-in system user (SSPI).
            let fqdn = extract_host_fqdn(url);
            debug!("LDAP integrated bind");
            use std::future::{poll_fn, Future};
            let mut context_verified = true;
            let mut pending = Box::pin(
                ldap.with_timeout(credentials.operation_timeout())
                    .sasl_gssapi_bind(&fqdn),
            );
            let result = poll_fn(|cx| {
                context_verified &=
                    crate::services::config::evidence::normal_integrated_bind_context();
                pending.as_mut().poll(cx)
            })
            .await
            .map_err(|e| classify_error(url, &e))?;
            if result.rc != 0 {
                return Err(AppError::LdapAuth(auth_error_text(result.rc, &result.text)));
            }
            return Ok((started.elapsed().as_millis() as u64, context_verified));
        }
        #[cfg(not(windows))]
        {
            let _ = ldap;
            return Err(AppError::Validation(
                "Аутентификация под текущей сессией Windows поддерживается только в Windows-сборке. Отключите её и укажите учётную запись с паролем.".into(),
            ));
        }
    }

    let (Some(bind_dn), Some(password)) = (
        credentials.bind_dn.and_then(non_empty),
        credentials
            .password
            .filter(|value| !value.trim().is_empty()),
    ) else {
        debug!("LDAP: анонимный bind");
        return Ok((0, false));
    };

    let result = ldap
        .with_timeout(credentials.operation_timeout())
        .simple_bind(bind_dn, password)
        .await
        .map_err(|e| classify_error(url, &e))?;
    if result.rc != 0 {
        return Err(AppError::LdapAuth(auth_error_text(result.rc, &result.text)));
    }
    let elapsed = started.elapsed().as_millis() as u64;
    debug!(elapsed_ms = elapsed, "LDAP: bind выполнен");
    Ok((elapsed, true))
}
#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[test]
    fn extracts_host_fqdn_from_ldap_urls() {
        assert_eq!(extract_host_fqdn("ldap://dc1.kmaruda.ru"), "dc1.kmaruda.ru");
        assert_eq!(
            extract_host_fqdn("ldaps://dc1.kmaruda.ru:636"),
            "dc1.kmaruda.ru"
        );
        assert_eq!(extract_host_fqdn("ldap://10.0.0.5:389/"), "10.0.0.5");
    }

    #[test]
    fn extracts_host_from_ipv6_and_userinfo_urls() {
        assert_eq!(extract_host_fqdn("ldap://[fd00::1]:389"), "fd00::1");
        assert_eq!(
            extract_host_fqdn("ldaps://[2001:db8::abcd]:636"),
            "2001:db8::abcd"
        );
        assert_eq!(
            extract_host_fqdn("ldap://user:secret@dc1.example.ru"),
            "dc1.example.ru"
        );
        assert_eq!(extract_host_fqdn("ldap://DC1.EXAMPLE.RU"), "DC1.EXAMPLE.RU");
    }

    fn credentials<'a>(
        url: &'a str,
        password: Option<&'a str>,
        start_tls: bool,
    ) -> DirectoryCredentials<'a> {
        DirectoryCredentials {
            ldap_url: url,
            base_dn: "DC=example,DC=ru",
            bind_dn: Some("CN=svc,DC=example,DC=ru"),
            password,
            use_start_tls: start_tls,
            allow_invalid_tls: false,
            use_integrated_auth: false,
            connect_timeout_secs: 15,
            operation_timeout_secs: 30,
        }
    }

    #[test]
    fn rejects_password_over_plain_ldap() {
        let result = validate_transport_security(&credentials(
            "ldap://dc1.example.ru",
            Some("secret"),
            false,
        ));
        assert!(matches!(result, Err(AppError::LdapTls(_))));
    }

    #[test]
    fn allows_password_over_ldaps_or_starttls() {
        assert!(validate_transport_security(&credentials(
            "ldaps://dc1.example.ru:636",
            Some("secret"),
            false,
        ))
        .is_ok());
        assert!(validate_transport_security(&credentials(
            "ldap://dc1.example.ru",
            Some("secret"),
            true,
        ))
        .is_ok());
    }

    #[test]
    fn splits_controller_failover_list() {
        assert_eq!(
            url_candidates("ldap://dc1.example.ru, ldaps://dc2.example.ru:636;evil"),
            vec!["ldap://dc1.example.ru", "ldaps://dc2.example.ru:636"]
        );
        assert!(url_candidates(" https://example.ru ").is_empty());
    }

    #[test]
    fn rejects_mixed_plain_controller_with_password() {
        let result = validate_transport_security(&credentials(
            "ldaps://dc1.example.ru, ldap://dc2.example.ru",
            Some("secret"),
            false,
        ));
        assert!(matches!(result, Err(AppError::LdapTls(_))));
    }

    #[test]
    fn explicit_simple_bind_does_not_fall_back_to_anonymous() {
        let missing = credentials("ldaps://directory.invalid", None, false);
        assert!(matches!(
            validate_transport_security(&missing),
            Err(AppError::Validation(_))
        ));
        let blank = credentials("ldaps://directory.invalid", Some("   "), false);
        assert!(matches!(
            validate_transport_security(&blank),
            Err(AppError::Validation(_))
        ));
        let mut missing_account = credentials("ldaps://directory.invalid", Some("fixture"), false);
        missing_account.bind_dn = None;
        assert!(matches!(
            validate_transport_security(&missing_account),
            Err(AppError::Validation(_))
        ));
    }

    #[test]
    fn allows_anonymous_or_integrated_auth_without_tls() {
        let mut anonymous = credentials("ldap://dc1.example.ru", None, false);
        anonymous.bind_dn = None;
        assert!(validate_transport_security(&anonymous).is_ok());
        let mut integrated = credentials("ldap://dc1.example.ru", Some("ignored"), false);
        integrated.use_integrated_auth = true;
        assert!(validate_transport_security(&integrated).is_ok());
    }

    #[tokio::test]
    async fn first_success_returns_first_ok_and_skips_later_items() {
        let items = ["a", "b", "c"];
        let visited = Arc::new(Mutex::new(Vec::<&str>::new()));

        let result = first_success(&items, is_transient_bind_error, |url| {
            let url = *url;
            let visited = Arc::clone(&visited);
            async move {
                visited.lock().unwrap().push(url);
                if url == "b" {
                    Ok(url.to_string())
                } else {
                    Err(AppError::LdapTimeout)
                }
            }
        })
        .await;

        assert_eq!(result.unwrap(), "b");
        assert_eq!(*visited.lock().unwrap(), vec!["a", "b"]);
    }

    #[tokio::test]
    async fn first_success_propagates_last_error_when_all_fail() {
        let items = ["a", "b"];

        let result: Result<(), AppError> = first_success(&items, is_transient_bind_error, |url| {
            let url = *url;
            async move {
                Err(match url {
                    "a" => AppError::LdapTimeout,
                    _ => AppError::LdapUnreachable("контроллер недоступен".into()),
                })
            }
        })
        .await;

        assert!(matches!(result, Err(AppError::LdapUnreachable(_))));
    }

    #[tokio::test]
    async fn first_success_stops_on_terminal_error_without_trying_rest() {
        let items = ["a", "b", "c"];
        let visited = Arc::new(Mutex::new(Vec::<&str>::new()));

        let result: Result<(), AppError> = first_success(&items, is_transient_bind_error, |url| {
            let url = *url;
            let visited = Arc::clone(&visited);
            async move {
                visited.lock().unwrap().push(url);
                match url {
                    "a" => Err(AppError::LdapTimeout),
                    "b" => Err(AppError::LdapAuth("отказ авторизации".into())),
                    _ => Err(AppError::LdapUnreachable("не должен вызываться".into())),
                }
            }
        })
        .await;

        // "b" returned a terminal auth error, so failover stops there and "c"
        // is never attempted.
        assert!(matches!(result, Err(AppError::LdapAuth(_))));
        assert_eq!(*visited.lock().unwrap(), vec!["a", "b"]);
    }

    #[test]
    fn transient_bind_error_covers_only_network_failures() {
        assert!(is_transient_bind_error(&AppError::LdapUnreachable(
            "x".into()
        )));
        assert!(is_transient_bind_error(&AppError::LdapTimeout));
        assert!(!is_transient_bind_error(&AppError::LdapAuth("x".into())));
        assert!(!is_transient_bind_error(&AppError::LdapTls("x".into())));
        assert!(!is_transient_bind_error(&AppError::LdapProtocol(
            "x".into()
        )));
        assert!(!is_transient_bind_error(&AppError::Validation("x".into())));
    }

    #[tokio::test]
    async fn first_success_fails_with_unreachable_on_empty_list() {
        let items: [&str; 0] = [];

        let result = first_success(&items, is_transient_bind_error, |url| async move {
            let _ = url;
            Ok("не должен вызываться")
        })
        .await;

        assert!(matches!(result, Err(AppError::LdapUnreachable(_))));
    }
}
