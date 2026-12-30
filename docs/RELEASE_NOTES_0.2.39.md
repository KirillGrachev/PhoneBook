# Release 0.2.39

## Install

- Most Windows users: `KMAruda.PhoneBook_0.2.39_x64-setup.exe` (NSIS).
- Enterprise deployment: `KMAruda.PhoneBook_0.2.39_x64_ru-RU.msi`.
- Portable: `KMAruda.PhoneBook_0.2.39_windows-x64_portable.zip`.

The installers include the Microsoft WebView2 bootstrapper. The portable app
requires WebView2 Runtime on the target machine. These are the intended release
asset names; the exact published names and SHA-256 checksums must be verified
before distribution.

**Important after updating:** LDAP passwords saved by older versions were not
bound to the full connection identity. Enter the service-account password again
for each configured connection that uses a saved password. Windows-session
authentication is unaffected. Managed service-account profiles permit password
re-entry without unlocking their connection settings.

## What changed

### Security

- **Credential isolation:** saved LDAP credentials are tied to the exact
  connection identity. Uninstall removes only PhoneBook-owned generic
  credentials. Oversized encrypted configurations cannot replace the existing
  file, and contact diagnostics no longer include identifiers or raw error
  details. vCard exports reject malformed identifiers and escape line breaks.
  ([f2a0c13](https://github.com/KirillGrachev/PhoneBook/commit/f2a0c135bef5b68458bdfe9cbfac5036de2c5ee7))
- **Authenticated key recovery:** intermediate key and credential buffers are
  cleared where possible; recovery validates existing encrypted data before
  changing key carriers, and migration preserves ambiguous or truncated
  containers instead of overwriting them. This reduces exposure and data-loss
  risk, but it does not prevent all access to a running process's memory.
  ([029ddf5](https://github.com/KirillGrachev/PhoneBook/commit/029ddf5e2bcc3dcfa858f5443c2d0d32dd249993))
- **Dependency and release checks:** patched reported npm/Rust dependency
  advisories and required exact-commit CI and OSV success before a new release;
  existing releases cannot be overwritten.
  ([f2a0c13](https://github.com/KirillGrachev/PhoneBook/commit/f2a0c135bef5b68458bdfe9cbfac5036de2c5ee7))

### Fixed and improved

- **Saved contacts:** stable database pages with exact totals, support for
  valid large selections, consistent ordering and generation checks that
  reject mixed snapshots. Common fuzzy favorite searches reuse a bounded set;
  larger selections are processed in smaller pages.
  ([e53a7d6](https://github.com/KirillGrachev/PhoneBook/commit/e53a7d63ff3623c603cd920d0e1716500e1a0310))
- **Concurrent search:** older searches cannot receive a newer query's cached
  page. Independent sidebar, colleague and manager searches are no longer tied
  to a global counter that survives WebView reloads. A canceled frontend
  observer does not consume its late reply; already-started native SQL can
  still finish.
  ([87a3c1f](https://github.com/KirillGrachev/PhoneBook/commit/87a3c1f70b763862633b2817dbc93d1caa9dc774))
- **Encrypted cache consistency:** serialized writes preserve the newest
  committed database, and duplicate cleanup invalidates stale cached pages.
  ([f2a0c13](https://github.com/KirillGrachev/PhoneBook/commit/f2a0c135bef5b68458bdfe9cbfac5036de2c5ee7))

### Internal

- Added application screenshots and a demonstration GIF to the README.
  ([7cd3a1a](https://github.com/KirillGrachev/PhoneBook/commit/7cd3a1aedfe3e2f11d35be7762782b9dec211021))
- Documented reproducible Windows builds, including locked npm dependencies,
  correct Rust and Node.js prerequisites and the WiX temporary-path workaround.
  ([8612045](https://github.com/KirillGrachev/PhoneBook/commit/8612045c3bbb5bdf2b21e44d1d2a66b6b479d3e7))

The complete change history is in [CHANGELOG.md](CHANGELOG.md).

**Full Changelog:** https://github.com/KirillGrachev/PhoneBook/compare/v0.2.38...v0.2.39

**Signing:** the existing builds are not Authenticode-signed. Windows SmartScreen
may warn; verify the publisher-provided checksums. Code signatures on commits
are not Authenticode signatures on installers. Do not treat unsigned preview
artifacts as approved production packages.
