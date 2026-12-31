# Changelog

All notable changes to KMAruda PhoneBook are documented here. The project
follows [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.2.42]

### Directory ownership and privacy

- LDAP and external XML cache rows are shown only for the current verified
  directory or source owner. Connection, credential, source and visibility
  changes retire obsolete results, including delayed searches, contact cards,
  duplicate previews and saved-contact actions.
- Favorites and manually entered contact fields use a separate authenticated,
  encrypted owner-bound store. Legacy values are retained encrypted but are
  not automatically reassociated by GUID; users may need to add them again.
  Offline access requires verifiable same-owner evidence. Unverified external
  origins and authentication contexts are scoped to a complete current-process
  import. Older binaries do not enforce these ownership checks.
- Reject cross-source GUID collisions before writing and preserve existing data
  when ownership, migration or validation cannot be established. External XML
  cache ownership includes the opened source and exact row provenance, not
  merely a configured path or GUID.

### Synchronization correctness

- Retire in-progress synchronization after connection or credential changes,
  including A-to-B-to-A changes, without disrupting unrelated UI preferences.
- Compare actual persisted content and search indexes during full refreshes;
  equal numeric USNs on different controllers no longer hide changed records.
- Validate bounded LDAP paging controls, cookies and terminal results before
  committing complete results. Malformed or incomplete responses and unresolved
  referrals cannot replace a valid cache.
- Parse LDAP integer values as decimal; invalidate legacy cursors and reuse
  incremental watermarks only in the current process with verified same-session
  controller, invocation and authenticated-principal evidence. Otherwise use a
  complete refresh at the normal due cadence; empty successful sources do not
  trigger a repeated refresh every scheduler tick.

### Performance and verification

- Indexed visible-source queries preserve exact filtering, label provenance
  and ordering without per-contact owner scans. Stable full refreshes avoid
  unnecessary row and search-index writes. Synthetic 5,000- and 50,000-record
  comparisons validate representative query and refresh paths; they are not
  a benchmark of live directory performance.
- Added native, frontend and browser regressions for owner changes, recovery,
  collisions, stale contact actions and duplicate-dialog generation changes.
  Updated the owner decoder for the current strict Rust lint and modeled the
  visibility protocol in the browser fixture.

## [0.2.41]

### Localization

- Added 33 application interface languages, bringing the UI roster to 35.
  The existing 35 installer languages remain available; the initial UI is
  English independently of the installer language, and the user's preference
  is retained across restarts and configuration exchange. Managed profiles
  do not override the local language choice.
- Language dictionaries are bundled locally and loaded on demand, with
  coverage, plural and placeholder checks. Failed language loads retain the
  last working interface. Error messages use localized stable codes where
  available instead of raw technical details.
- Extended locale-aware date/time formatting, the accessible language picker
  and tests for rapid language changes and localization layout. The
  translations are technically reviewed, not independently certified by
  native speakers.

### Synchronization correctness

- Non-success terminal LDAP results are rejected before accumulated rows are
  committed; intentional bounded diagnostic sampling remains available.
- Revalidate the effective saved connection at cache commit time under the
  configuration lock, and discard obsolete completion or error events.
- A successful full synchronization with no rows clears the previous
  incremental cursor.

## [0.2.40]

### Security and correctness

- Exchange imports reject oversized files before allocation and malformed UTF-8 before parsing.
- Native configuration exchange and managed builds share the same validation contract, rejecting duplicate groups and invalid profiles without exposing raw input in errors.
- Managed builds embed only the validated, normalized typed configuration, omitting unknown fields and preserving safe metadata within the size limit.
- Migrated the Linux single-instance backend to zbus 6.11.1 through a pinned, documented Tauri source backport; removed obsolete advisory suppressions and scan the original vendored component identity. Native platform lifecycle checks run in CI.

### Packaging

- Windows releases provide 35 localized MSI installers, one unified English MSI, and one 35-language NSIS setup. The app interface remains Russian and English.
- Release staging verifies installer locale metadata, version, byte-identical unified MSI, portable archive, signatures and uploaded checksums.

## [0.2.39]

### Security

- LDAP passwords are bound to the exact connection identity. After updating, enter saved service-account passwords again; legacy name-only credentials are never reused automatically. Windows-session authentication is unaffected. Managed service-account profiles offer password-only re-entry without unlocking connection settings.
- Windows uninstall removes only owned generic PhoneBook credentials, using the native credential API instead of command output.
- Oversized encrypted configurations are rejected before replacing the current file.
- Updated vulnerable npm and Rust dependencies; PRs now run OSV checks before release.
- Release publishing requires a matching version tag on main, successful CI and OSV checks for that commit, and a new release version. Existing releases are never overwritten.
- Serialized encrypted cache writes preserve the newest committed data; deduplication invalidates stale search results.
- Credential and key buffers are cleared after use where possible. Debug output
  does not expose LDAP passwords or encryption key material.
- Key recovery authenticates the existing encrypted containers before accepting
  an alternative key. Failed reads, conflicting key carriers and truncated
  encrypted migration files are preserved rather than silently overwritten.
  Existing encrypted application data is migrated before a fresh key is created.

- vCard exports now escape all CR/LF variants, discard malformed UID values and omit directory-based fallback ids in desktop and demo modes.
- Contact diagnostic events retain only action flags/counts; employee identifiers, names, email addresses, phone numbers, target URLs, duplicate names and raw error text are no longer recorded.

- The encrypted cache write is now an atomic rename with a single retry; if the
  replacement still fails, the temporary container is removed, so a stale
  `.enctmp` file never survives a failed save.
- Unreadable cache containers (`phonebook.db.unreadable-<timestamp>`) are now
  capped at the five newest files; older quarantined containers are
  zero-overwritten.
- Intermediate copies of the cache key (the hex strings read from the secret
  store and produced by key generation) are wrapped in `Zeroizing` and wiped
  when they leave scope. The key itself stays in memory for the app's lifetime
  because the SQLite connection needs it; this is a known limitation.
- LDAP URLs are now validated strictly: embedded credentials, query and fragment
  are rejected, the host is parsed safely for IPv6, and validation errors never
  echo the raw URL where a password could appear.
- Raw LDAP server and OS error text is kept out of user-facing messages and
  logs; diagnostics record only result codes, I/O kinds and text lengths.
- LDAP user filters are now an opaque type constructed only from a numeric uSN,
  and both `fetch_users` and `test_connection` always unbind the session,
  including on failure paths.
- Imported configuration cannot silently enable disabled TLS validation or
  automatic external phonebook reading; external paths are imported disabled
  and the user must enable them after review. Exchange files are also capped at
  10 MiB and group ids/names reject control characters.
- LDAP diagnostics sample search is now bounded to prevent unbounded queries.
- Updated `zbus` to 5.19.2, `zvariant` to 5.15.2, `parse5` to 8.1.1,
  `semver` to 6.3.2 and `minimatch` to 11.0.25 to address reported dependency advisories.
- The configuration encryption key is now derived from the cache key with a
  domain-separated SHA-256 context; legacy configs are migrated on load.
- The MSI uninstaller validates product codes, no longer recursively removes
  the shared ProgramData directory, and parses credential targets safely.
- Configuration exchange exports write to a same-directory temporary file,
  set owner-only permissions on Unix, sync and atomically rename; content above
  10 MiB is rejected and disabled certificate validation is logged.
- Database key material is shared through `Arc<Zeroizing<...>>`; clones no longer
  copy the bytes and the key is wiped when the last handle is dropped.
- Configuration load/save wraps decrypted plaintext, serialized JSON and the
  derived config key in `Zeroizing`; external phonebook path lists are capped at
  100 entries and 4096 characters per path.

### Performance

- Saved contacts use exact database pagination, including selections larger
  than 1,000 or 5,000 IDs when their encoded size fits the 1 MiB limit.
  Common fuzzy favorite searches reuse a bounded set; large searches stream
  smaller pages, with consistent totals and deterministic ordering.
- Canceled frontend searches stop consuming results before conversion or caching.
  Already dispatched native SQLite work may still complete.
- External phonebook duplicate detection uses a normalized HashMap; file reads
  are bounded and configured paths are deduplicated.
- Search cache is invalidated after DB commits; `PRAGMA optimize` is moved
  outside transactions.
- LDAP full selections are capped at 200,000 users and 256 MiB of thumbnails
  to prevent unbounded memory growth.
- Blocking ConfigStore, SQLite and keyring work in the sync scheduler is moved
  off the async runtime.
- AD synchronization defers encrypted-container writes and flushes once after
  all organizations; direct writes and external refresh still persist
  immediately.
- Contact photo IPC payloads are capped at 2 MiB before base64 encoding.

### Fixed

- Independent directory searches can complete out of order without returning
  another query's results. Reloading the WebView no longer leaves the search
  counter out of sync. Sidebar, colleague and manager searches are independent.
- Saved-contact pages cannot combine snapshots after a directory change;
  a changed selection or generation is reloaded instead.
- LDAP bind failure now fails over to the next domain controller, retrying only
  transient errors; auth, TLS, protocol and validation failures are never retried.
- Sync single-flight claim is made atomic; completion is cleared and emitted via
  an RAII guard even on panic.
- Configuration hydration is protected: load failures are retried and reported,
  saves are serialized, and import versions and numeric bounds are validated.
- Config containers are capped at 1 MiB to prevent oversized files.
- Legacy application-data migration now copies nested directories recursively,
  uses unpredictable `create_new` temp files, fsync and permission preservation
  before atomic rename, and keeps the old directory when an unsupported entry
  prevents a complete transfer.

### Internal

- Updated the README with application screenshots and a demonstration GIF.
- Documented reproducible Windows builds, the declared Rust 1.94 minimum,
  Node.js prerequisites, locked npm installation and the process-local ASCII
  temporary directory workaround for WiX.
- Version consistency checks include the root package entries in both lockfiles.
- Added the `zeroize` dependency.
- Added the `sha2` dependency for config-key domain separation.
- Added unit tests for the atomic rename retry, the quarantine retention cap
  and the guard that never removes the newest quarantined file.
- Release workflow write permission is scoped to the publishing job; manual
  release dispatch is restricted to main or tags.

## [0.2.38] - 2026-12-08

### Security

- Updated `serde_json` from 1.0.154 to **1.0.157**, fixing
  **RUSTSEC-2026-0649** and **RUSTSEC-2026-0650**. This also restores the OSV
  Scanner and Rust dependency-audit jobs.

## [0.2.37] - 2026-12-03

### Fixed

- The startup splash screen now uses the saved interface language and is
  translated (title, loading label, accessibility label).
- The selected language is loaded from the encrypted configuration **before**
  React renders, so a saved Russian interface no longer starts with English.
- Language selection now survives restart again: the temporary
  `localStorage` marker was removed. The WebView profile cleanup introduced in
  0.2.36 deleted that marker, and the loader then forced `ru` back to `en` even
  though `config.json` contained the user's choice.
- Theme behavior is unchanged; it never depended on the deleted marker.

## [0.2.36] - 2026-12-02

### Security

- **Encrypted configuration and logs at rest.** `config.json` now uses the
  `KMPBCFG1` AES-256-GCM container and the application log uses `KMPBLOG1`;
  both use the protected application key from the OS secret store. Legacy
  readable configs are migrated on first load, and old daily log files are
  removed instead of being left in plaintext.
- Removed the window-state plugin, which wrote `.window-state.json` in clear;
  the leftover file is deleted on startup.
- The SQLite cache remains encrypted as before. No plaintext configuration,
  log or window state is written by the application.

### Internal

- Added config crypto and encrypted-log unit tests; encrypted config tests cover
  migration and absence of organization names in the file.
- Release 0.2.36.

## [0.2.35] - 2026-12-01

### Security

- Forced patched dev transitive versions via npm overrides: `cross-spawn`
  7.1.2 (CVE-2026-137199) and `minimatch` 11.0.10 (CVE-2026-140006/140007/140008).
- Removed the stale `RUSTSEC-2025-0098` ignore from the OSV configuration.

## [0.2.34] - 2026-12-01

### Fixed

- Locally filled contact fields are now editable: clicking a row marked **Local**
  reopens the prompt with the saved value.
- The prompt can restore the current Active Directory value or clear the local
  value; if AD later gains an attribute, the local value remains until explicitly
  reset and the badge makes the override visible.

## [0.2.33] - 2026-11-30

### Fixed

- Removed a redundant null check in the contact-field prompt that CodeQL flagged
  as a useless conditional.

## [0.2.32] - 2026-11-30

### Added

- Empty contact fields now use the same local-fill flow as email: mobile,
  internal/external IP phone, organization, department, job title, office and
  manager open an input dialog and are saved as local overrides.
- The generic field dialog validates emails/phone numbers and keeps the
  existing email write flow; overrides are stored in the persisted config map
  and survive restart/export.

### Changed

- Applied the grouped frontend dependency update (Vite 8.4, TanStack Query/
  Virtual, React Router and related dev tooling) with added tests to keep
  coverage above the existing floors.

## [0.2.31] - 2026-11-25

### Fixed

- Translated the final Cyrillic comment block in the NSIS installer hooks so the
  source comment audit is clean.

## [0.2.30] - 2026-11-25

### Fixed

- Completed the comment/documentation migration: every source comment and
  installer hook comment is now English, and the double-encoded UTF-8 text
  (mojibake) was decoded back to proper Cyrillic/typography across the
  application, tests and docs.
- Verified the full latest workspace at once: focus-safe dialogs, avatars,
  favorites sync, duplicate E2E, base64/photo handling and offline vendor
  tooling.

### Internal

- Zero Cyrillic comment lines and zero mojibake files in the audited source.
- Frontend **113** tests + **9** Playwright E2E; Rust **148** normal / **151**
  embedded; clippy, typecheck, format, locales and contracts pass.

## [0.2.29] - 2026-11-25

### Added

- Focus-safe dialogs via a custom `focus-trap` wrapper with `preventScroll`.
- Contact photo avatars with a persisted **Show avatars** toggle and letter
  fallback.
- Offline npm vendor tooling (`vendor/manifest.json`, fetch/verify scripts).

### Fixed

- Favorites stay in sync between My contacts and search tabs; removing a
  favorite keeps the card open and unsaved.

## [0.2.28] - 2026-11-24

### Changed

- Duplicate-cleanup confirmation now uses plain wording instead of "clusters":
  it shows **duplicate groups**, the number of **extra accounts to remove**,
  example names, and explains that one complete record is kept per group.

## [0.2.27] - 2026-11-24

### Changed

- Applied the remaining dependency updates: Tauri 2.12.7 / build/codegen/runtime
  updates and the grouped frontend minor/patch updates.
- Merged and grouped all Dependabot pull requests; updated the remaining GitHub
  Actions pins (dependency-review, install-action, cargo-deny, CodeQL) and
  grouped future Actions updates so CodeQL init/analyze stay in lockstep.

### Internal

- CodeQL alerts: **0 open**; Dependabot: **0 open PRs**; 13 checks green on
  `main`.
- Dependency-only release on top of 0.2.26.

## [0.2.26] - 2026-11-24

### Fixed

- Manager/dedup notifications now use stable toast IDs, so repeated clicks
  update one toast instead of stacking identical messages.
- Confirmation dialogs are rendered through a React portal at document level;
  opening "Find and remove" or an AD removal confirmation no longer scrolls the
  settings page to the top.
- Removing the currently open saved contact clears `selectedId` immediately, and
  AD duplicate/org removal clears it too, so the detail pane does not flash
  "Could not load contact" until a restart.

### Security

- Updated `cookie` 0.18.2 → 0.18.3 (RUSTSEC-2026-0594) and `url` 2.5.8 → 2.5.9
  (RUSTSEC-2026-0592), clearing both open CodeQL dependency alerts.

### Internal

- Added a regression test proving repeated external-file refresh replaces rows
  instead of accumulating them in `users`, `users_fts`, `users_substr` or
  `sync_meta`.
- Updated the stale empty-search E2E; frontend tests: **104**, Rust: **144**
  normal / **147** embedded.

## [0.2.25] - 2026-11-21

### Fixed

- The "Current Windows user credentials" section no longer repeats the
  password-free explanation twice; only the concise description remains.
- Settings `TextField`s (organization name, server address, Base DN, bind
  fields, password, timeouts) no longer show a blue focus border. Focus uses a
  neutral gray border; validation errors stay red.
- About no longer shows the "Managed by your organization" banner, the
  configuration-profile block or its revision; only the normal version block
  remains.
- Configuration transfer and the other administrative settings sections are
  hidden in a managed profile; only "Interface and search" and "About" remain,
  and direct links to hidden sections return to the settings root.
- Buttons inside the managed-profile locked sections no longer show hover
  colors; navigation rows keep their normal hover styling and local settings
  stay active.
- Select triggers now center their label and chevron vertically; the external
  phonebook description is split into readable paragraphs instead of one long
  block.
- Yealink entries are dropped when their full name and any contact/attribute
  (e-mail, phone, title, department, company or office) match an AD employee;
  external files are re-applied after AD sync so newly appeared duplicates are
  removed too. The new **Hide AD duplicates** switch (on by default) can keep
  duplicates when turned off.
- The directory starts with an empty result list and a "Start searching" hint;
  contacts are queried only after typing or selecting an organization/group.
  The "My contacts" tab still shows saved contacts immediately.

## [0.2.24] - 2026-11-19

### Added

- **Embedded managed profile (`embedded-config` Cargo feature):** a standard
  `kmaruda-config.json` export can be compiled into the executable with
  `KMPB_EMBED_CONFIG=...`. AD connections, organization groups, the KMAruda
  group, synchronization timings, external phone books and managed switches come
  from the profile on every load and save.
- Profile metadata (`profile`, `revision`) is shown in Settings and About.
- Administrative settings sections are blocked in the UI when a managed profile
  is active; theme, language, animations, favorites and email overrides remain
  local.
- A manual **Embedded configuration build** workflow builds MSI/NSIS artifacts
  from a base64 profile stored in the `KMPB_EMBED_CONFIG_B64` repository secret.
- Deployment documentation: `docs/DEPLOYMENT.md`.

### Security

- Passwords are never embedded: the profile parser resets `hasPassword`, and
  bind secrets remain in Windows Credential Manager.
- Rust enforces managed fields on both load and save, so direct IPC calls cannot
  override the embedded profile.

## [0.2.23] - 2026-11-18

### Fixed

- Test mode now honors the starred organization group too: local groups are
  preserved in the test-mode directory scope, and the demo KMAruda tab filters
  by the selected group's organizations. With no star it returns an empty list
  instead of always showing the KMAruda demo contacts.
- Selecting or clearing the star in test mode refreshes the list immediately
  through the `enterpriseGroupId` React Query key; no restart is needed.

## [0.2.22] - 2026-11-18

### Changed

- The MSI uninstaller is now a normal application flow: `UninstallString`
  launches `kmaruda-phonebook.exe --uninstall`, which shows a native Win32
  TaskDialog with the "Delete application data" checkbox and then starts
  `msiexec /x` elevated. The PowerShell scripts `uninstall.ps1` and
  `delete-appdata.ps1` were removed; data and Credential Manager cleanup now
  happens in the uninstaller binary before MSI removal.
- The NSIS uninstaller now has its own icon: the full phonebook logo with the
  red trash mark overlaid in the lower-right corner.

### Security

- Removed the remaining high-severity `npm audit` findings. All 11 came from
  the dev-only `picomatch@4.0.7` (CVE-2026-112366), pulled in by Vite, Vitest
  and `@typescript-eslint`. No patched npm release exists yet, so the upstream
  fix from micromatch/picomatch#237 is vendored in `vendor/picomatch` as local
  version `4.0.8` and wired through `devDependencies`/`overrides`. `npm audit`
  is now clean; remove the local patch when upstream publishes a fixed release.

### Fixed

- The MSI and NSIS "launch application" checkbox is now labelled in Russian:
  "Запустить KMAruda PhoneBook" instead of "Launch KMAruda PhoneBook".
- The MSI entry keeps the application icon in Settings > Apps. Because the
  uninstaller rewrite sets ARP `WindowsInstaller=0`, Windows no longer derives
  the icon from the MSI; the installer now writes an explicit `DisplayIcon`
  pointing at the installed executable.
- The LDAP connection and operation timeout fields no longer draw a blue
  border/outline when focused.
- Contacts no longer disappear from the list after an application restart
  while sync metadata and organization groups are still present. The cache
  was restored with `sqlite3_deserialize` on the main shared-cache connection
  only; reader connections kept seeing an empty database, so `count`/sync
  status were non-zero but `search_contacts` returned nothing. Restore now
  copies the deserialized image through SQLite's backup API, which publishes
  the pages to every shared-cache reader. Added a regression test for reader
  visibility after restore.
- The sync-finished toast now transliterates the organization name when the
  UI language is English, using the same Russian-to-Latin rules as contact
  names.
- The external-phonebook interval dropdown no longer clips at the viewport
  edge: collision avoidance is enabled with padding, so it flips/repositions
  instead of being cut off. The interval trigger no longer shows a focus ring,
  and the path clear button is centered on the first text line.
- Importing a full configuration export from the Organization groups screen
  now takes the `orgGroups` from its `config` block instead of rejecting the
  file with `missing field groups`. A hint on the Import button explains that
  both file kinds are accepted.
- The organization-group editor no longer draws a blue focus ring around the
  group-name input; its appearance/disappearance is now animated with a short
  fade/slide transition.
- Testing an AD connection no longer scrolls the settings page to the top.
  The active "Test connection" button stays focusable while its test is
  running (other cards are disabled), and repeated clicks are guarded.
- The enterprise tab no longer shows the whole holding when its organization
  filter cannot be resolved. It now honors the legacy `enterpriseGroupId`
  when that group still exists, skips empty LDAP connections when choosing the
  default organization, and no longer passes `sourceOrg` (which disabled the
  backend's org filter and returned every company).
- About screen no longer flashes a placeholder version: the version from
  `package.json` is embedded at build time, so `0.2.21` is shown on the first
  render instead of `0.2.0`/an intermediate value before Tauri resolves it.
- The KMAruda tab can now be assigned a group explicitly: each organization
  group has a star button, and the selected group's organizations are used by
  the enterprise tab (including non-global mode).
- When no organization groups exist, the KMAruda tab no longer falls back to
  the first AD connection: it shows "Organization groups are not configured"
  with a button that opens the groups settings.
- LDAP connection-test sample users are transliterated when the UI language is
  English, using the same name rules as contacts.
- The non-global KMAruda tab now returns an empty list when no organization
  group is selected with a star, even if groups exist. It no longer falls back
  to the first AD connection or shows the whole holding.
- Selecting or clearing the KMAruda group star now refetches the contact list
  immediately: the selected `enterpriseGroupId` is part of the React Query key,
  so the stale cached list is no longer kept until the app restarts.

## [0.2.21] - 2026-11-17

### Fixed

- Programs and Features now honors the custom uninstall launcher: after MSI
  registration the installer sets the ARP `WindowsInstaller` value to `0`, so
  Windows runs the PowerShell launcher instead of invoking `msiexec /x`
  directly. The launcher is where the "Delete application data" checkbox lives.
- The launcher remains best-effort: if the registry rewrite fails, installation
  still succeeds and the standard MSI uninstall remains available.

## [0.2.20] - 2026-11-17

### Fixed

- The MSI now registers its uninstall launcher from a deferred action running
  elevated before `InstallFinalize`, instead of an immediate action after it.
  This makes the Apps & Features `UninstallString` reliably point to the
  launcher that shows the "Delete application data" checkbox.
- The uninstaller checkbox wording and release notes now explicitly document
  that checked removes settings, cache, LDAP passwords and both the new and
  legacy data directories; unchecked preserves them.

## [0.2.19] - 2026-11-17

### Changed

- Application data now lives in `%APPDATA%\KMAruda PhoneBook` and local data in
  `%LOCALAPPDATA%\KMAruda PhoneBook` instead of the reverse-DNS identifier
  directory `com.kmaruda.phonebook`.
- The previous `%APPDATA%\com.kmaruda.phonebook` directory is migrated to the
  new location on first launch, so configuration, cache and the database key
  file are preserved.
- The uninstall data cleanup removes both the new and the legacy directories.

## [0.2.18] - 2026-11-17

### Changed

- Windows publisher/manufacturer is now **KirillGrachev** instead of `kmaruda`,
  so Apps & Features, the MSI `Manufacturer` property and the NSIS uninstall
  entry show the correct publisher.

## [0.2.17] - 2026-11-17

### Fixed

- The MSI no longer reports "A program run as part of the setup did not finish
  as expected" after a successful install when the best-effort `UninstallString`
  rewrite fails. The rewrite is now non-fatal, so the installer returns success
  and the application remains registered.

## [0.2.16] - 2026-11-17

### Changed

- The MSI package is now built with `ru-RU` WiX language, so the installer UI
  matches the Russian product and the asset is named `_x64_ru-RU.msi` instead of
  `_x64_en-US.msi`.

## [0.2.15] - 2026-11-17

### Added

- The MSI uninstaller now offers a "Delete application data" checkbox. The
  checkbox lives in an uninstall launcher installed by the MSI and registered
  as `UninstallString`, because `msiexec /x` does not show the WiX package UI.
  When checked, a deferred action removes the configuration, encrypted cache,
  WebView2 data and the application's Windows Credential Manager entries;
  unchecked preserves them.

### Removed

- The organization-group "enterprise group" pin action was removed. The
  KMAruda tab now always uses the first configured AD organization.

### Fixed

- The encrypted-cache key now also has a DPAPI-protected copy in
  `phonebook.key` next to the database. If Windows Credential Manager loses
  either or both `db-key` entries, the app recovers the key from this file
  instead of minting a new one and quarantining the cache. A transient keyring
  error no longer generates a fresh key while the database exists.
- The organization-group card icon is now optically centered on the group name.
- In test mode the directory no longer leaks real AD configuration into the
  organization filter or enterprise tab, including when real LDAP connections
  and groups are still present in the store.
- The LDAP connection/operation timeout number fields now center their values
  and no longer show the native up/down spin buttons.
- The external phonebook auto-refresh dropdown now always opens below its
  trigger instead of flipping above and covering the description; its width
  was widened so interval labels are not truncated.
- The MSI now carries the KMARuda artwork: the WiX dialog panel reuses the
  NSIS sidebar image without covering page content, and the top banner uses the
  plain application icon.

## [0.2.14] - 2026-11-16

### Fixed

- Organization-group entries in the directory filter now use the same `Groups`
  layers icon as the organization-group settings, instead of the temporary
  folder emoji.

## [0.2.13] - 2026-11-16

### Fixed

- The encrypted cache key now has a redundant Credential Manager entry
  (`db-key-backup`). If the primary entry disappears or becomes unreadable, the
  app recovers the key instead of minting a new one and losing the cache.
- If the key still does not match, the encrypted container is quarantined as
  `phonebook.db.unreadable-<timestamp>` instead of being deleted, so a later key
  recovery is possible. The app starts with a fresh cache and re-syncs.

## [0.2.12] - 2026-11-16

### Fixed

- Editing an organization group now opens its editor directly below the group
  card, scrolls it into view and focuses the name field. Previously the editor
  appeared after the whole list with no indication of where it opened.

## [0.2.11] - 2026-11-16

### Added

- Per-file auto-refresh interval for external Yealink XML phone books. Each
  selected file can be set to manual only, 1, 6, 12, 24, 72 or 168 hours. The
  scheduler re-reads the selected files as one atomic batch when any configured
  interval is due, so a file is never older than its interval.

## [0.2.10] - 2026-11-16

### Fixed

- Search by an e-mail local part without `@` now works: `grachev_ke` finds
  `Grachev_ke@metholding.com`. FTS query building treats `_`, `.`, `-` and `+`
  as separators for every word, not only for complete addresses.

## [0.2.9] - 2026-11-16

### Fixed

- Long Active Directory authentication/synchronization errors now wrap inside
  the AD settings card instead of being rendered as one line that runs off the
  window. Toast titles and descriptions are also capped to the viewport and
  wrap long LDAP details.

## [0.2.8] - 2026-11-16

### Fixed

- Removed the custom MSI banner and dialog images. In the WiX layout they
  overlapped the "Destination Folder" text; the MSI now uses the default WiX
  page layout again. The NSIS EXE keeps its existing header/sidebar artwork.

## [0.2.7] - 2026-11-14

### Changed

- MSI installer now uses the same KMARUDA banner and dialog artwork as the
  NSIS EXE installer.

## [0.2.6] - 2026-11-14

### Added

- Multiple external Yealink IPPhoneBook (XML) sources. Each file is imported
  as its own directory source.
- Cached fallback when an external source file is missing or unreadable: the
  encrypted directory cache is kept and a warning is shown instead of a sync
  error.
- Montserrat as the application font, with local 400/500/600/700 weights.
- Configurable LDAP connection and operation timeouts (1–300 seconds) in AD
  settings.
- Transient LDAP resets/timeouts are retried twice with exponential backoff.
- LDAP fetch logs include page count, elapsed time and retry context.
- Property test: the Yealink XML parser never panics on arbitrary input.
- LDAP controller failover: multiple comma/semicolon-separated URLs are tried in order.
- Playwright visual-regression baseline for the main light-theme window.
- SQLite schema self-heal now also detects missing contact columns such as
  `pager`, so an old cache no longer requires manual deletion.
- The contact card closes when a search/filter returns no matches, and changing
  the tab or organization filter resets the previous selection.
- Job title, department and organization are shown on separate lines in the
  contact header instead of a dot-separated sentence.
- English locale transliterates person names according to the company table;
  QR/vCard uses the same English name.
- Contact-info separators now run across the full card width.

### Changed

- New 34-icon set with currentColor masks; contact card, settings, external
  files, groups and modals now use the new visual language.
- Tauri 2.12.5, webview2-com 0.39.1 and windows 0.62.2.
- Montserrat is now used by both the sans and mono theme tokens, so the
  root `font-sans` class no longer falls back to the system font.
- The visual-regression baseline now reflects the new icon set and font.
- Removed the lucide-react dependency; control icons (check, chevrons, close,
  spinner, window controls) are inline SVG now.
- Removed the unused `base64` Rust dependency.
- Rust coverage runs on Ubuntu in Nightly with a 65% line / 58% function
  floor and uploads the lcov artifact.
- Header search/help icons are 24 px and the settings gear is 22 px, matching
  the filter control.
- SettingsGroupsView is split into OrgGroupCard and OrgGroupEditor components.
- ContactDetails is split into ContactInfoCard and CompanyInfoCard components.
- SettingsAdView is split into SettingsAdSyncCard and SettingsAdDuplicates.
- CI checks parity between the Rust DTOs and their TypeScript mirrors.
- libFuzzer target for the Yealink XML parser (`src-tauri/fuzz`).
- Nightly Windows builds the native executable, checks that it stays alive for
  8 seconds, has a visible window, and exposes the expected title.
- English backend-error catalog covers every exposed code; a test rejects
  Cyrillic fallbacks in the English UI.
- Fuzz seed corpus for valid, truncated and edge-case Yealink XML.
- Local native UI E2E via WebView2 CDP (`npm run test:native`); CI keeps the
  native build/launch/window/title smoke because WebView2 remote debugging is
  not available on the hosted Windows runner.
- Manual Release dry run workflow builds MSI/NSIS, verifies them, creates the
  portable ZIP and SHA256SUMS without publishing a release.
- Manual Linux Fuzz workflow runs the Yealink XML target for 60 seconds with
  the seed corpus on the GNU target (no static-libc ASan conflict).
- XML parser extracted into the `phonebook-xml` crate; the fuzzer no longer
  links Tauri/SQLite, runs on Windows too, and the fuzz lock no longer pulls the
  vulnerable `glib` version (Dependabot alert 19).
- Ten core DTO interfaces are generated from the Rust serde structs; CI rejects
  a stale generated TypeScript contract.

## [0.2.5] - 2026-11-12

### Added

- Multi-file external phone book selection, per-file sources, add/remove
  actions and atomic refresh.
- Legacy single-path configuration migration.

## [0.2.4] - 2026-11-12

### Fixed

- LDAP driver task is stopped with its session; late `socket shutdown error`
  warnings after a successful sync are gone.

## [0.2.3] - 2026-11-12

### Fixed

- Help icon centering, organization filter size, Save Contact person-plus
  icon, classic phone watermark and QR `text-scan` overlay.
- Theme icon/label vertical alignment.

## [0.2.2] - 2026-11-12

### Added

- English is the default interface language; existing installations migrate
  from the old Russian default unless the language was explicitly chosen.
- README light/dark screenshots captured from the live app.

## [0.2.1] - 2026-11-12

### Added

- New KMAruda SVG icon set rendered through `currentColor` masks.

## [0.2.0] - 2026-11-11

### Added

- First public release: Active Directory phone book, encrypted SQLite cache,
  FTS5/trigram search, QR vCard, favorites, organization groups, external
  Yealink XML import and MSI/NSIS installers.

[Unreleased]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.42...HEAD
[0.2.42]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.41...v0.2.42
[0.2.41]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.40...v0.2.41
[0.2.40]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.39...v0.2.40
[0.2.39]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.38...v0.2.39
[0.2.38]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.37...v0.2.38
[0.2.37]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.36...v0.2.37
[0.2.36]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.35...v0.2.36
[0.2.35]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.34...v0.2.35
[0.2.34]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.33...v0.2.34
[0.2.33]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.32...v0.2.33
[0.2.32]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.31...v0.2.32
[0.2.31]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.30...v0.2.31
[0.2.30]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.29...v0.2.30
[0.2.29]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.28...v0.2.29
[0.2.28]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.27...v0.2.28
[0.2.27]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.26...v0.2.27
[0.2.26]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.25...v0.2.26
[0.2.25]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.24...v0.2.25
[0.2.24]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.23...v0.2.24
[0.2.23]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.22...v0.2.23
[0.2.22]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.21...v0.2.22
[0.2.21]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.20...v0.2.21
[0.2.20]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.19...v0.2.20
[0.2.19]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.18...v0.2.19
[0.2.18]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.17...v0.2.18
[0.2.17]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.16...v0.2.17
[0.2.16]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.15...v0.2.16
[0.2.15]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.14...v0.2.15
[0.2.14]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.13...v0.2.14
[0.2.13]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.12...v0.2.13
[0.2.12]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.11...v0.2.12
[0.2.11]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.10...v0.2.11
[0.2.10]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.9...v0.2.10
[0.2.9]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.8...v0.2.9
[0.2.8]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.7...v0.2.8
[0.2.7]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.6...v0.2.7
[0.2.6]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.5...v0.2.6
[0.2.5]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.4...v0.2.5
[0.2.4]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.3...v0.2.4
[0.2.3]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.2...v0.2.3
[0.2.2]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.1...v0.2.2
[0.2.1]: https://github.com/KirillGrachev/PhoneBook/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/KirillGrachev/PhoneBook/releases/tag/v0.2.0

