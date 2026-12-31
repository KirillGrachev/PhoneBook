# Third-party notices

KMAruda PhoneBook is MIT licensed. The following third-party components are
included or required at runtime.

## Application framework

- **Tauri** and its plugins (`window-state`, `global-shortcut`,
  `single-instance`, `dialog`) are distributed under the Apache-2.0 / MIT
  licenses.
- **React**, **React DOM**, **TanStack Query/Virtual**, **Zustand**,
  **i18next**, **Radix UI**, **focus-trap**, **motion**, **sonner** and
  **react-qr-code** are distributed under the MIT license.
- **Vite**, **TypeScript**, **Vitest**, **ESLint** and **Prettier** are
  development dependencies with their own licenses.

## Rust runtime components

- **rusqlite** with the bundled **SQLite** engine (public domain / MIT).
- **ldap3** — native LDAP client (Apache-2.0 / MIT).
- **aes-gcm** — AES-256-GCM encryption of the local cache at rest
  (Apache-2.0 / MIT).
- **zeroize** — wiping intermediate key material (Apache-2.0 / MIT).
- **keyring** — OS secret storage (Windows Credential Manager, macOS
  Keychain, Linux keyutils) (Apache-2.0 / MIT).
- **quick-xml** via the `phonebook-xml` crate — streaming parser for the
  external Yealink XML phonebook (MIT).
- Full dependency lists with versions and licenses: `src-tauri/Cargo.lock`.

## Microsoft runtime

The app uses the **Microsoft Edge WebView2 Runtime**. Use of the WebView2
Runtime is governed by Microsoft's terms:
https://developer.microsoft.com/microsoft-edge/webview2/

The app links the Microsoft Visual C++ runtime statically through the MSVC
toolchain. No Microsoft binaries are committed to this repository.

## Assets

The KMAruda logo and UI icons are project assets. Do not redistribute them
as part of another product without permission.

## Installer localization sources

The localized installer source tables in src-tauri/installer/nsis and the
11 supplemental WiX localization files originate from the companion
KMAruda LAPS repository; the generic files retain existing translator
credits, and product labels are adapted for PhoneBook. The original LAPS
MIT copyright notice is retained in
[src-tauri/installer/localization-source-license.txt](../src-tauri/installer/localization-source-license.txt).
NSIS is distributed under its upstream zlib/libpng terms, and the stock
WiX UI translations are supplied by the WiX Toolset used at build time.
## Vendored Tauri single-instance backport

The checked-in `tauri-plugin-single-instance` 2.5.5 source retains its
Apache-2.0 and MIT license texts. The temporary Linux D-Bus port to zbus
6.11.1 is attributed and pinned in
[BACKPORT.md](../src-tauri/vendor/tauri-plugin-single-instance/BACKPORT.md).
Its original upstream component identity is included in OSV scanning via
`upstream.cdx.json`. The release's npm CycloneDX SBOM describes npm
components; Rust dependency provenance is recorded in Cargo.lock and the
vendored notice. It is not a complete native binary SBOM.
