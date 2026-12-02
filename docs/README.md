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
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="screenshots/home-dark.png">
    <img src="screenshots/home-light.png" alt="KMAruda PhoneBook: employee profile, contact details, QR vCard and contact list" width="100%">
  </picture>
  <br>
  <sub>Search, employee profile and QR vCard in a single window.</sub>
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
- favorites that stay in sync between My contacts and search, holding-wide
  global mode and organization groups;
- **Find and remove** duplicate cleanup with a preview of duplicate groups and
  extra accounts, without modifying Active Directory;
- AES-256-GCM encryption at rest for the SQLite cache, `config.json` and the
  application log; AD passwords and encryption keys stay in the OS keyring;
  the WebView profile is removed at startup and on exit, and the legacy
  window-state file is deleted;
- English and Russian interface, including English name transliteration in QR
  vCards, light/dark/system themes and animation settings;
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

Requirements: Windows 10/11 x64, Node.js 22+ (the CI version), Rust stable
(MSRV 1.89), MSVC Build Tools and the Windows SDK, and the
[Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).

```powershell
npm install
npm run tauri dev
```

Browser demo mode:

```powershell
npm run dev
```

## Checks

```powershell
npm run format:check
npm run typecheck
npm run lint
npm test
npm run test:e2e
npm run check:locales
npm run check:version
npm run check:tauri
npm run check:contracts
npm run check:contracts:generated
npm run check:bundle
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml --locked
$env:KMPB_EMBED_CONFIG = "$PWD/src-tauri/tests/fixtures/embedded-config.json"
cargo test --manifest-path src-tauri/Cargo.toml --features embedded-config --locked
```

The Playwright suite needs its Chromium binary: `npx playwright install chromium`.
`npm run vendor:verify` checks the generated offline store after
`npm run vendor:fetch`; the binary store itself is not committed.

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
| `docs/screenshots` | Current light/dark screenshots used by this README |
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
