# Windows installer localization

The release-only Tauri overlay selects 29 stock NSIS languages and 24 stock
WiX cultures. Packaging adds the six remaining NSIS languages in a private
copy of the NSIS tools and links 11 additional MSIs against the generated
WiX object. Regular and embedded-profile builds still produce one Russian MSI (using
the explicit Russian text table) and the original Russian/English NSIS setup.
The application UI supports the same 35 language codes, selected independently
in Settings. Choosing an installer language does not override an existing
application language preference. On a fresh installation the application
defaults to English until the user selects a language in Settings. No
installer writes or overrides the application configuration.

## Release layout

For a verified Windows x64 release:

- one NSIS setup with the 35-language selector;
- one MSI per each of the 35 installer UI locales;
- one unified MSI, byte-identical to the English (en-US) MSI, **with English installer UI**;
- portable archive of the pristine unbundled application EXE;
- required symbol archive, CycloneDX npm SBOM and SHA-256 checksum file.

The package step checks actual EXE and MSI versions, all ProductLanguage
LCIDs, the localized launch-label property, the existing application name
and UpgradeCode, and language-independent MSI related-product detection.
The stage verifier rejects missing/renamed/duplicate assets, wrong language
metadata, mismatched unified or portable files, invalid signatures and
mismatched server digests. The installers are not Authenticode-signed unless
a separate signing policy has been configured and verified.

The names and LCIDs are defined in scripts/verify-release-assets.mjs.
The 35 cultures are az-AZ, be-BY, bg-BG, cs-CZ, da-DK, de-DE, el-GR, en-US,
es-ES, et-EE, fi-FI, fr-FR, ga-IE, hr-HR, hu-HU, hy-AM, it-IT, ka-GE, kk-KZ,
ky-KG, lt-LT, lv-LV, mt-MT, nl-NL, pl-PL, pt-PT, ro-RO, ru-RU, sk-SK,
sl-SI, sv-SE, tg-TJ, tk-TM, uk-UA and uz-UZ.

## Localization maintenance and verification

The shared NSIS language assets and the 11 additional WiX localization
files are adapted from the companion KMAruda LAPS project. Preserve the
translator credits and original MIT notice in
src-tauri/installer/localization-source-license.txt. NSIS uses its upstream
zlib/libpng terms; the standard WiX UI strings remain supplied by WiX.
The 24 stock WiX cultures also have their own four localized Tauri-specific
texts (launch, downgrade, PATH feature and install description), instead of
the default English Tauri text appearing in a non-English installer.

The release dry run must exercise the complete language set, not just
count the intended locales. Compiler warnings about missing/duplicate or
fallback localization entries fail the custom NSIS build; the MSI database
is queried read-only. Neither package compilation nor static translation
checks are visual/linguistic QA of every dialog. Before production
distribution, inspect installer screens and language-switch/upgrade
behavior in a disposable Windows VM, without using a live directory or
production credentials.
