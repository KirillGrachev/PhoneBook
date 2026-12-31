# Release 0.2.41

## Install on Windows x64

- Most users: `KMAruda.PhoneBook_0.2.41_x64-setup.exe` (35-language NSIS setup).
- Enterprise deployment: choose one of the 35 localized MSI packages, for
  example `KMAruda.PhoneBook_0.2.41_x64_ru-RU.msi`, or use the unified English
  MSI, `KMAruda.PhoneBook_0.2.41_x64_unified.msi`. The unified MSI is
  byte-identical to the English (en-US) MSI.
- Portable: `KMAruda.PhoneBook_0.2.41_windows-x64_portable.zip`.

The installers include the Microsoft WebView2 bootstrapper; the portable app
requires WebView2 Runtime. A fresh installation starts the application in
English, independently of the installer language. Select an interface
language in Settings. Existing preferences are not overwritten.

## Changes

### Application localization

- The application now supports all 35 interface languages on the
  [installer locale roster](INSTALLER_LOCALES.md), with 33 new translations
  alongside the original English and Russian dictionaries.
- Language preferences are preserved across restarts and configuration
  export/import. Administrative profiles do not override the local UI language.
- Dictionaries are bundled with the application and loaded locally as needed;
  no external translation service or network connection is required. Failed
  dictionary loads retain the last working interface language. The native
  language picker and locale-aware dates work with the expanded roster.
- Technical checks cover dictionary completeness, plural categories,
  interpolation, rapid language changes and representative interface layout.
  The translations are not independently certified by native speakers; see
  [localization notes](LOCALIZATION.md) for verification scope.

### Synchronization correctness

- Incomplete LDAP search responses with a non-success terminal result cannot
  commit previously accumulated rows. Bounded diagnostic sampling remains
  available.
- Before cache commit, the effective saved connection is revalidated under
  the configuration lock. Obsolete completion and error events are discarded.
- A completed full synchronization with no rows clears the old incremental
  cursor. These fixes address specific completion paths; they do not claim
  persistent per-controller cursor ownership or all possible race scenarios.
  ([PR #197](https://github.com/KirillGrachev/PhoneBook/pull/197))

## Release integrity

The Windows release contains 35 localized MSI files, one unified MSI, one
multilingual NSIS setup, the portable ZIP, a required symbols ZIP, the npm
CycloneDX SBOM and `SHA256SUMS-windows-x64.txt` (41 uploaded artifacts).
Release gates verify staged versions, locale metadata and exact uploaded
asset digests. Verify the SHA-256 checksums before installation.

Unless Authenticode signing is separately configured and verified, Windows
may display a SmartScreen warning. Signed Git commits are not signed
installers. Native dependencies and vendored source provenance are recorded
in Cargo.lock and the [third-party notices](THIRD_PARTY_NOTICES.md).

See [CHANGELOG.md](CHANGELOG.md) for the complete history.

**Full Changelog:** https://github.com/KirillGrachev/PhoneBook/compare/v0.2.40...v0.2.41
