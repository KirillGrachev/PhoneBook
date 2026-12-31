<p align="center">
  <img src="../public/logo.png" width="96" height="96" alt="KMAruda PhoneBook logo">
</p>

<h1 align="center">KMAruda PhoneBook</h1>

<p align="center">
  <b>A corporate phone book backed by Active Directory.</b><br>
  Fast search by full name, department, job title, office, phone and e-mail,
  employee profiles, QR vCards and vCard export.
</p>

<p align="center">
  <a href="https://github.com/KirillGrachev/PhoneBook/releases/latest">Download the latest release</a>
</p>

<p align="center">
  <img src="screenshots/product-demo.gif" alt="KMAruda PhoneBook: contact search and employee profile" width="100%">
  <br>
  <sub>Search and contact details using fictional demo data. <a href="screenshots/product-demo-still.png">View still screenshot.</a></sub>
</p>

The application is a **Windows-first desktop app** built with Tauri 2: a
React/TypeScript interface, a Rust backend and AES-256-GCM encrypted local
cache, configuration and logs.
A browser demo mode with mock data is available for UI work.

## Features

- prefix and substring search (FTS5 + trigrams), including keyboard-layout
  and phone-format normalization;
- e-mail and phone-tail search;
- synchronization across multiple AD connections and multiple external Yealink
  XML phone books, per-file auto-refresh intervals and a cached fallback when a
  file is unavailable;
- LDAP connection/operation timeouts, retries with backoff and domain-controller
  failover;
- employee profile with manager and colleagues by department, job title or
  office, plus optional AD contact photos (`thumbnailPhoto`) and a **Show
  avatars** interface setting with letter fallback;
- owner-bound favorites and locally entered contact fields, with My contacts
  and search sharing the current verified selection; holding-wide global mode
  and organization groups;
- **Find and remove** duplicate cleanup with a preview of duplicate groups and
  extra accounts, without modifying Active Directory;
- AES-256-GCM encryption at rest for the SQLite cache, `config.json`,
  local contact annotations and the application log; AD passwords and encryption keys stay in the OS keyring;
  the WebView profile is removed at startup and on exit, and the legacy
  window-state file is deleted;
- 35 interface languages, including English name transliteration in QR vCards,
  light/dark/system themes and animation settings. The initial language is
  English, independently of the installer selection; see
  [localization](LOCALIZATION.md) and [installer languages](INSTALLER_LOCALES.md);
- Montserrat typography and a currentColor icon set.

## Stack

- **Frontend:** React 19, TypeScript, Vite 8, TanStack Query/Virtual,
  Zustand, Tailwind CSS 4, Motion.
- **Backend:** Rust, Tauri 2, rusqlite (FTS5, trigram), ldap3, AES-GCM,
  keyring.
- **Tests/CI:** Vitest, Rust unit/integration tests, Playwright browser and
  native smoke tests, cargo-fuzz, Rust coverage floors, DTO parity/codegen
  checks, GitHub Actions (clippy, fmt, cargo audit, CodeQL, dependency review,
  OSV, release dry run).

## Getting started

Requirements: Windows 10/11 x64, Node.js 22.13+ in the 22 LTS series or Node 24
LTS, Rust stable (locked dependencies require at least 1.94), MSVC C++ Build
Tools, Windows SDK, WebView2 and the
[Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).
The minimum versions are derived from the lockfiles; CI uses Node 22 and Rust
stable, not a minimum-version test matrix. PowerShell commands use `npm.cmd`
to avoid an execution-policy block on `npm.ps1`.

```powershell
npm.cmd ci
npm.cmd run tauri dev
```

Browser demo mode:

```powershell
npm.cmd run dev
```

## Checks

From the project root, run `npm.cmd ci` first. The frontend build generates
`dist/`, which Tauri needs even for a clean direct Cargo test or Clippy run.

```powershell
npm.cmd run format:check
npm.cmd run typecheck
npm.cmd run lint
npm.cmd test
npm.cmd run test:e2e
npm.cmd run check:locales
npm.cmd run check:version
npm.cmd run check:tauri
npm.cmd run check:contracts
npm.cmd run check:contracts:generated
npm.cmd run build
npm.cmd run check:bundle
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo clippy --locked --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml --locked
$env:KMPB_EMBED_CONFIG = "$PWD/src-tauri/tests/fixtures/embedded-config.json"
cargo test --manifest-path src-tauri/Cargo.toml --features embedded-config --locked
```

The Playwright suite needs its Chromium binary: `npx.cmd playwright install chromium`.
`npm.cmd run vendor:verify` checks the generated offline store after
`npm.cmd run vendor:fetch`; the binary store itself is not committed.

For a local installer-only smoke test (not a release publication), install the
Tauri bundling prerequisites first, then run:

```powershell
npm.cmd run tauri build -- --bundles msi,nsis -- --locked
```

This produces the default `src-tauri/target/release/bundle/msi` and `nsis`
artifacts. A custom Cargo target directory changes these paths. The first bundle
may require network access to obtain WiX, NSIS or the embedded WebView2
bootstrapper. A successful Cargo check is not a successful installer build;
verify both artifacts separately without installing on a production machine.

If WiX `light.exe` fails with `LGHT0001` / `0x8007007B` in its cabinet
builder, use a short, ASCII-only temporary path. A local Windows x64 build
of 0.2.38 reproduced this error with a redirected temporary directory;
the same MSI build succeeded with only `TEMP` and `TMP` changed for the
build process. From an ASCII-only project path:

```powershell
$oldTemp = $env:TEMP
$oldTmp = $env:TMP
$buildTemp = Join-Path $PWD 'wix-temp'
New-Item -ItemType Directory -Force -Path $buildTemp | Out-Null
try {
    $env:TEMP = $buildTemp
    $env:TMP = $buildTemp
    npm.cmd run tauri build -- --bundles msi,nsis -- --locked
} finally {
    $env:TEMP = $oldTemp
    $env:TMP = $oldTmp
}
```

This changes only the current process environment, not Windows settings.
The tested MSI retry used the existing release executable and Tauri's
`bundle --ci --bundles msi` command. Preserve the pristine EXE before
bundling separately: Tauri patches a bundle marker into the executable,
so reusing an EXE from a failed or different bundle can produce a marker
warning. Rebuild or restore the pristine release EXE before a separate retry.
The MSI embed-bootstrapper mode makes a fresh Microsoft WebView2 download
in its WiX output directory; a cached NSIS bootstrapper alone does not
make the MSI step fully offline.

Search load benchmark (not part of the regular `cargo test`):

```powershell
cargo test --release --manifest-path src-tauri/Cargo.toml search_load_benchmark -- --ignored --nocapture
```

## Layout

| Path | Purpose |
| --- | --- |
| `src/features/contacts` | Directory screen, search and employee profile |
| `src/features/settings` | AD, interface, avatars, groups and import/export settings |
| `src/components/ui/FocusLock.tsx` | Scroll-safe focus trap used by dialogs |
| `src/services` | Contact-source contract, Tauri and demo implementations |
| `e2e` | Playwright browser tests (search, duplicates, favorites, avatars) |
| `vendor` | Patched picomatch, manifest and offline-fetch/verify tooling |
| `src-tauri/src/commands` | Typed IPC boundary |
| `src-tauri/src/services/ldap` | LDAP/AD client and record parsing |
| `src-tauri/src/services/db` | SQLite cache, FTS/trigrams and encryption |
| `src-tauri/xml` | Standalone Yealink XML parser shared with the fuzzer |
| `src-tauri/fuzz` | cargo-fuzz target and seed corpus |
| `docs/screenshots` | Product demo and reference screenshots |
| `docs` | Contributing, deployment, release template, security, conduct and signing notes |

## Documentation

- [Contributing](CONTRIBUTING.md)
- [Release notes template](RELEASE_NOTES_TEMPLATE.md)
- [Embedded configuration deployment](DEPLOYMENT.md)
- [Security policy](SECURITY.md)
- [Code of Conduct](CODE_OF_CONDUCT.md)
- [Code signing and updates](CODE_SIGNING.md)
- [Third-party notices](THIRD_PARTY_NOTICES.md)
- [Changelog](CHANGELOG.md)

## License

MIT — see [LICENSE](../LICENSE).
