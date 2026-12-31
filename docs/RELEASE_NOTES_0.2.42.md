# Release 0.2.42

## Install on Windows x64

- Most users: `KMAruda.PhoneBook_0.2.42_x64-setup.exe` (35-language NSIS setup).
- Enterprise deployment: choose one of the 35 localized MSI packages, for
  example `KMAruda.PhoneBook_0.2.42_x64_ru-RU.msi`, or use the unified English
  MSI, `KMAruda.PhoneBook_0.2.42_x64_unified.msi`. The unified MSI is
  byte-identical to the English (en-US) MSI.
- Portable: `KMAruda.PhoneBook_0.2.42_windows-x64_portable.zip`.

All 35 application interface languages remain available. A fresh installation
starts in English; existing language preferences are retained. The installers
include the Microsoft WebView2 bootstrapper; the portable app requires WebView2
Runtime.

## Upgrade notes

This version binds contact data and local annotations to verified ownership.
Previously saved favorites and manually edited contact fields are retained in
encrypted storage but are not automatically attached to current contacts using
an old GUID alone. You may need to add these favorites or fields again. Cached
contacts can remain hidden until their source ownership is verified or a
complete synchronization succeeds. Same-owner offline access remains available
when its evidence can be verified. Do not downgrade to bypass verification:
older application versions do not enforce the new ownership boundary. See
[security notes](SECURITY.md) for scope and limitations.

## Changes

### Directory ownership and privacy

- Cached LDAP and external XML data, search results and contact actions are
  scoped to current verified ownership. Old asynchronous replies, previews,
  local fields and favorites cannot be applied to a newly selected owner.
- Owner-bound annotations use a separate authenticated encrypted store.
  Source changes and observed credential changes retire obsolete ownership;
  cache and sidecar migration rejects conflicts and preserves encrypted data.
  Cross-source GUID collisions are rejected transactionally. External file
  provenance is not proof of a person's identity, and unverified origin and
  authentication contexts use a process-scoped fallback.
  ([PR #204](https://github.com/KirillGrachev/PhoneBook/pull/204))

### Synchronization correctness

- In-flight LDAP work is retired when effective connection or authentication
  changes, even when settings subsequently return to the same values. Unrelated
  preferences do not invalidate synchronization.
  ([PR #200](https://github.com/KirillGrachev/PhoneBook/pull/200))
- Full refresh compares stored contact fields, photos and search-index inputs
  rather than trusting equal numeric USNs, preserving accurate data across
  controllers and avoiding redundant writes for unchanged records.
  ([PR #201](https://github.com/KirillGrachev/PhoneBook/pull/201))
- Manual bounded LDAP page validation rejects malformed controls, incomplete
  terminal results and unresolved referrals before a cache commit.
  ([PR #202](https://github.com/KirillGrachev/PhoneBook/pull/202))
- Strict decimal USN parsing and legacy cursor invalidation prevent unsafe
  incremental reuse. Watermarks are reused only during the current process
  for the verified same-session controller, invocation and bound principal;
  otherwise a full refresh runs at the normal due cadence. Valid empty sources
  no longer trigger repeated scheduler refreshes.
  ([PR #203](https://github.com/KirillGrachev/PhoneBook/pull/203))

### Performance and verification

- Indexed visibility and normalized organization-label provenance preserve
  exact result ordering and improve representative large-directory queries
  compared with the initial ownership implementation. Synthetic 5,000- and
  50,000-record benchmarks are not live-directory performance claims.
- Expanded native, frontend and headless browser regressions for ownership,
  migration, failures, collisions, delayed results and stale duplicate cleanup;
  the browser fixture reflects the native visibility protocol.
  ([PR #204](https://github.com/KirillGrachev/PhoneBook/pull/204))

## Release integrity

The Windows release format is 35 localized MSI files, one unified MSI, one
multilingual NSIS setup, the portable ZIP, a symbols ZIP, the npm CycloneDX SBOM
and `SHA256SUMS-windows-x64.txt` (41 artifacts). Release gates verify staged
versions, locale metadata and exact uploaded asset digests. Verify the SHA-256
checksums before installation.

Unless Authenticode signing is separately configured and verified, Windows may
display a SmartScreen warning. Signed Git commits are not signed installers.
Native dependency provenance is recorded in Cargo.lock and the
[third-party notices](THIRD_PARTY_NOTICES.md).

See [CHANGELOG.md](CHANGELOG.md) for the complete history.

**Full Changelog:** https://github.com/KirillGrachev/PhoneBook/compare/v0.2.41...v0.2.42
