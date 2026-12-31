# Release 0.2.40

## Install on Windows x64

- Most users: `KMAruda.PhoneBook_0.2.40_x64-setup.exe` (35-language NSIS setup).
- Enterprise deployment: choose a localized MSI from the 35 installer
  languages, including `KMAruda.PhoneBook_0.2.40_x64_ru-RU.msi`, or use the
  unified English MSI for a standard package. The unified MSI is identical
  to the English (en-US) MSI.
- Portable: `KMAruda.PhoneBook_0.2.40_windows-x64_portable.zip`.

See the [installer locale list](INSTALLER_LOCALES.md). The application
interface itself still supports Russian and English; the expanded language
selection applies to the installation dialogs. Installers include the
Microsoft WebView2 bootstrapper; the portable app requires WebView2 Runtime.

## Changes

- Bounded imports reject files over 10 MiB before frontend allocation, and
  reject invalid UTF-8 without disclosing file contents.
- Configuration exchange and embedded-profile builds now share input
  validation. Invalid or duplicate group identities and malformed profiles
  are rejected; valid configurations with more than 1000 groups are not
  arbitrarily blocked. Stored data remains subject to existing size limits.
- Embedded profiles contain normalized typed configuration rather than raw
  input JSON. Unknown fields are omitted, safe metadata is retained and
  oversized normalized profiles are rejected during build.
- Migrated the Linux single-instance backend to zbus 6.11.1 using a pinned,
  documented temporary Tauri source backport; native Windows/macOS source
  behavior is preserved. Removed obsolete advisory suppressions and added
  native lifecycle checks for Linux and Windows in CI.
- Expanded Windows release packaging to 35 localized MSI files, one unified
  English MSI and one setup supporting all 35 installer languages. Release
  verification checks package versions, locale IDs, staged assets and
  uploaded checksums. The existing production installer identity is retained.

See [CHANGELOG.md](CHANGELOG.md) for the complete history.

**Full Changelog:** https://github.com/KirillGrachev/PhoneBook/compare/v0.2.39...v0.2.40

**Signing:** unless Authenticode signing is separately configured and verified,
Windows may display a SmartScreen warning. Verify the SHA-256 checksums.
Signed Git commits are not signed installers. The release includes an npm
CycloneDX SBOM; native dependencies and vendored source provenance are
recorded in Cargo.lock and the [third-party notices](THIRD_PARTY_NOTICES.md).
