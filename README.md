# KMAruda PhoneBook

A Windows-first corporate phone book backed by Active Directory: fast search,
employee profiles, contact photos, QR vCards and vCard export. Built with Tauri
2, React/TypeScript and an encrypted local SQLite cache.

- [Documentation](docs/README.md) — features, stack, setup and checks
- [Deployment](docs/DEPLOYMENT.md) — embedded managed configuration
- [Localization](docs/LOCALIZATION.md) - 35 application interface languages
- [Installer languages](docs/INSTALLER_LOCALES.md) - Windows release packages
- [Latest release](https://github.com/KirillGrachev/PhoneBook/releases/latest)
- [Changelog](docs/CHANGELOG.md)

## Quick start

Requirements: Windows 10/11 x64, Node.js 22.13+ in the 22 LTS series or Node 24
LTS, Rust stable (locked dependencies require at least 1.94), MSVC C++ Build
Tools, Windows SDK and WebView2. CI uses Node 22 and Rust stable, not a minimum
Rust version test matrix. Use `npm.cmd` in PowerShell so the script execution
policy does not block the npm launcher.

```powershell
npm.cmd ci
npm.cmd run tauri dev
```

Browser demo mode, without Tauri or Active Directory:

```powershell
npm.cmd run dev
```

MIT licensed — see [LICENSE](LICENSE).
