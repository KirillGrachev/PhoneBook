//! Local authentication evidence. Current-process continuity and durable
//! offline proof are separate: only a complete verified online selection
//! can establish durable ownership, and it must still match local evidence.

use std::sync::Arc;

use hmac::{Hmac, Mac};
#[cfg(any(windows, test))]
use sha2::Digest;
use sha2::Sha256;
use zeroize::Zeroizing;

use super::model::LdapOrgConfig;
use super::ownership::{Identity, LocalProof, PasswordProof};
use crate::error::AppError;

pub(super) trait EvidenceProvider {
    fn password(&self, connection: &LdapOrgConfig) -> Result<Option<Zeroizing<String>>, AppError>;
    fn integrated_session(&self) -> Option<[u8; 32]>;
}

pub(super) struct SystemEvidence;

impl EvidenceProvider for SystemEvidence {
    fn password(&self, connection: &LdapOrgConfig) -> Result<Option<Zeroizing<String>>, AppError> {
        #[cfg(not(test))]
        return super::store::ConfigStore::read_password(connection);
        #[cfg(test)]
        {
            let _ = connection;
            Ok(None)
        }
    }

    fn integrated_session(&self) -> Option<[u8; 32]> {
        // Unit tests use explicit injected providers, never the real token.
        #[cfg(all(windows, not(test)))]
        return windows_session::current();
        #[cfg(any(not(windows), test))]
        None
    }
}

pub(super) enum LocalObservation {
    Password(Zeroizing<String>),
    Integrated(Option<[u8; 32]>),
    Anonymous,
}

impl LocalObservation {
    pub(super) fn read(
        provider: &impl EvidenceProvider,
        connection: &LdapOrgConfig,
    ) -> Result<Self, AppError> {
        if connection.use_integrated_auth {
            return Ok(Self::Integrated(provider.integrated_session()));
        }
        if connection
            .bind_dn
            .as_ref()
            .is_some_and(|dn| !dn.trim().is_empty())
        {
            return provider
                .password(connection)?
                .filter(|password| !password.trim().is_empty())
                .map(Self::Password)
                .ok_or_else(|| AppError::Config("Saved LDAP credential unavailable".into()));
        }
        Ok(Self::Anonymous)
    }

    pub(super) fn durable_proof(&self, key: &[u8; 32], source: Identity) -> Option<LocalProof> {
        match self {
            Self::Password(password) => PasswordProof::new(key, source, password)
                .ok()
                .map(LocalProof::Password),
            Self::Integrated(Some(session)) => Some(LocalProof::IntegratedSession(*session)),
            Self::Integrated(None) | Self::Anonymous => None,
        }
    }

    pub(super) fn matches_durable(
        &self,
        key: &[u8; 32],
        source: Identity,
        proof: &LocalProof,
    ) -> bool {
        match (self, proof) {
            (Self::Password(password), LocalProof::Password(expected)) => {
                expected.matches(key, source, password)
            }
            (Self::Integrated(Some(session)), LocalProof::IntegratedSession(expected)) => {
                session == expected
            }
            _ => false,
        }
    }

    pub(super) fn reusable_auth(&self) -> bool {
        matches!(self, Self::Password(_) | Self::Integrated(Some(_)))
    }

    pub(super) fn into_password(self) -> Option<Zeroizing<String>> {
        match self {
            Self::Password(password) => Some(password),
            _ => None,
        }
    }
}

/// A transient keyed verifier keeps no password alive during DB commit.
/// The random key and tag are zeroized when their last owner is dropped.
/// Unlike the durable proof cap, streaming HMAC does not allocate a copy
/// proportional to a long credential; it is never serialized.
#[derive(Clone)]
pub(super) enum SessionEvidence {
    Password {
        key: Arc<Zeroizing<[u8; 32]>>,
        tag: Arc<Zeroizing<[u8; 32]>>,
    },
    Integrated(Option<[u8; 32]>),
    Anonymous,
}

fn password_mac(key: &[u8; 32], source: Identity, password: &str) -> Option<Hmac<Sha256>> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).ok()?;
    mac.update(b"phonebook/directory-session/password/v1\0");
    mac.update(source.bytes());
    mac.update(password.as_bytes());
    Some(mac)
}

impl SessionEvidence {
    pub(super) fn capture(
        source: Identity,
        observation: &LocalObservation,
    ) -> Result<Self, AppError> {
        Ok(match observation {
            LocalObservation::Password(password) => {
                let mut key = Zeroizing::new([0; 32]);
                getrandom::getrandom(&mut *key).map_err(|_| unavailable())?;
                let tag: [u8; 32] = password_mac(&key, source, password)
                    .ok_or_else(unavailable)?
                    .finalize()
                    .into_bytes()
                    .into();
                Self::Password {
                    key: Arc::new(key),
                    tag: Arc::new(Zeroizing::new(tag)),
                }
            }
            LocalObservation::Integrated(session) => Self::Integrated(*session),
            LocalObservation::Anonymous => Self::Anonymous,
        })
    }

    pub(super) fn matches(&self, source: Identity, observation: &LocalObservation) -> bool {
        match (self, observation) {
            (Self::Password { key, tag }, LocalObservation::Password(password)) => {
                password_mac(key, source, password)
                    .is_some_and(|mac| mac.verify_slice(&***tag).is_ok())
            }
            (Self::Integrated(expected), LocalObservation::Integrated(actual)) => {
                expected == actual
            }
            (Self::Anonymous, LocalObservation::Anonymous) => true,
            _ => false,
        }
    }
}

fn unavailable() -> AppError {
    AppError::Config("Directory ownership unavailable".into())
}

/// Cheap check performed on every poll of the actual SSPI bind future. The
/// async task may move threads; a single pre-bind check is insufficient.
#[cfg(windows)]
pub(crate) fn normal_integrated_bind_context() -> bool {
    #[cfg(all(windows, not(test)))]
    return windows_session::normal_thread_context();
    #[cfg(any(not(windows), test))]
    false
}

#[cfg(all(windows, not(test)))]
mod windows_session {
    use super::*;
    use std::{mem::size_of, ptr, slice};
    use windows::Win32::{
        Foundation::{CloseHandle, ERROR_NO_TOKEN, HANDLE},
        Security::Authentication::Identity::{
            LsaFreeReturnBuffer, LsaGetLogonSessionData, SECURITY_LOGON_SESSION_DATA,
        },
        Security::{
            GetLengthSid, GetTokenInformation, IsValidSid, TokenStatistics, TOKEN_QUERY,
            TOKEN_STATISTICS,
        },
        System::Threading::{
            GetCurrentProcess, GetCurrentThread, OpenProcessToken, OpenThreadToken,
        },
    };

    struct Token(HANDLE);
    impl Drop for Token {
        fn drop(&mut self) {
            // SAFETY: this wrapper owns only a successful opened token handle.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
    struct LogonData(*mut SECURITY_LOGON_SESSION_DATA);
    impl Drop for LogonData {
        fn drop(&mut self) {
            // SAFETY: the LSA buffer belongs to this wrapper.
            let _ = unsafe { LsaFreeReturnBuffer(self.0.cast()) };
        }
    }

    pub(super) fn normal_thread_context() -> bool {
        let mut thread = HANDLE::default();
        // SAFETY: pseudo handle is current thread, output is valid.
        match unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, true, &mut thread) } {
            Ok(()) => {
                drop(Token(thread));
                false
            }
            Err(error) => error.code() == ERROR_NO_TOKEN.to_hresult(),
        }
    }

    pub(super) fn current() -> Option<[u8; 32]> {
        // SSPI normally uses the process context. Never assume a username
        // when impersonation or the effective thread context is ambiguous.
        if !normal_thread_context() {
            return None;
        }
        let mut raw = HANDLE::default();
        // SAFETY: process pseudo handle and writable output live through call.
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) }.ok()?;
        let token = Token(raw);
        let mut stats = TOKEN_STATISTICS::default();
        let mut returned = 0;
        // SAFETY: correctly aligned fixed-size TOKEN_STATISTICS output.
        unsafe {
            GetTokenInformation(
                token.0,
                TokenStatistics,
                Some(ptr::from_mut(&mut stats).cast()),
                size_of::<TOKEN_STATISTICS>() as u32,
                &mut returned,
            )
        }
        .ok()?;
        if returned as usize != size_of::<TOKEN_STATISTICS>() {
            return None;
        }
        let mut session = ptr::null_mut();
        // SAFETY: the LUID is initialized; LSA owns/returns a buffer.
        let status = unsafe { LsaGetLogonSessionData(&stats.AuthenticationId, &mut session) };
        if status.0 != 0 || session.is_null() {
            return None;
        }
        let data = LogonData(session);
        // SAFETY: LSA provides at least its documented size field on success.
        let actual_size = unsafe { ptr::read_unaligned(ptr::addr_of!((*data.0).Size)) } as usize;
        if actual_size < size_of::<SECURITY_LOGON_SESSION_DATA>() {
            return None;
        }
        // SAFETY: size and non-null were verified, buffer alive until Drop.
        let session = unsafe { &*data.0 };
        if session.LogonId.LowPart != stats.AuthenticationId.LowPart
            || session.LogonId.HighPart != stats.AuthenticationId.HighPart
            || session.LogonTime <= 0
            || session.Sid.0.is_null()
        {
            return None;
        }
        // SAFETY: SID is returned by LSA in its live buffer.
        if !unsafe { IsValidSid(session.Sid) }.as_bool() {
            return None;
        }
        let sid_len = unsafe { GetLengthSid(session.Sid) } as usize;
        if !(8..=68).contains(&sid_len) {
            return None;
        }
        // SAFETY: validated SID length and LSA-owned pointer.
        let sid = unsafe { slice::from_raw_parts(session.Sid.0.cast::<u8>(), sid_len) };
        Some(session_digest(
            sid,
            session.LogonId.LowPart,
            session.LogonId.HighPart,
            session.LogonTime,
        ))
    }
}

/// No username, SID, token, or timestamp is persisted in clear text. A new
/// logon session (including runas/netonly or reboot) does not match.
#[cfg(any(windows, test))]
fn session_digest(sid: &[u8], low: u32, high: i32, logon_time: i64) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"phonebook/windows-logon-session/v1\0");
    hash.update((sid.len() as u64).to_le_bytes());
    hash.update(sid);
    hash.update(low.to_le_bytes());
    hash.update(high.to_le_bytes());
    hash.update(logon_time.to_le_bytes());
    hash.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transient_simple_evidence_matches_exact_secret_and_source() {
        let source = Identity::of(b"synthetic A");
        let before = LocalObservation::Password(Zeroizing::new(" fictional password ".into()));
        let proof = SessionEvidence::capture(source, &before).unwrap();
        assert!(proof.matches(source, &before));
        assert!(!proof.matches(Identity::of(b"synthetic B"), &before));
        assert!(!proof.matches(
            source,
            &LocalObservation::Password(Zeroizing::new("fictional password".into()))
        ));
        assert!(!proof.matches(source, &LocalObservation::Anonymous));
    }

    #[test]
    fn local_session_distinguishes_same_sid_new_session_or_boot() {
        let sid = b"synthetic-sid";
        let a = session_digest(sid, 1, 2, 100);
        assert_eq!(a, session_digest(sid, 1, 2, 100));
        assert_ne!(a, session_digest(sid, 2, 2, 100));
        assert_ne!(a, session_digest(sid, 1, 2, 101));
        let source = Identity::of(b"synthetic");
        let local = LocalObservation::Integrated(Some(a));
        let proof = SessionEvidence::capture(source, &local).unwrap();
        assert!(proof.matches(source, &local));
        assert!(!proof.matches(source, &LocalObservation::Integrated(None)));
        assert!(!proof.matches(source, &LocalObservation::Integrated(Some([8; 32]))));
        assert!(LocalObservation::Integrated(None)
            .durable_proof(&[1; 32], source)
            .is_none());
    }
}
