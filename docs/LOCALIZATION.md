# Application localization

PhoneBook provides 35 application interface languages, the same language roster
as the Windows release installers. Change the application language in Settings;
its local configuration retains the preference across restarts and configuration
export/import. Managed profiles do not override the local language. A new
installation starts in English independently of the installer language.

The supported language codes are defined in `src/lib/languages.ts`. Native
configuration admission and the Windows MSI culture roster must match this set.
English and Russian are bundled with the initial interface; the other 33
language dictionaries are loaded locally on selection. A failed dictionary
load leaves the last working language available and can be retried. No
translation service or external network access is needed at runtime.

The native-language names are reused from the companion KMAruda LAPS project.
The existing English and Russian PhoneBook dictionaries are the reference for
new PhoneBook-specific translations; the translation data is not a copy of LAPS
application features or labels. The LAPS source MIT notice is preserved in
`src-tauri/installer/localization-source-license.txt`.

## Verification

`npm run check:locales` validates the exact locale roster, dictionary key
coverage, CLDR plural forms, interpolation placeholders, nonempty valid text,
and reviewed identical technical terms. `npm run check:bundle` retains the
application JavaScript size limit, with a separate bounded budget for each
lazy dictionary. Regression tests exercise language loading, selection, stale
requests, unknown error codes, configuration exchange and the picker.

The translations are technically reviewed but not independently certified by
native speakers. Visually inspect representative long labels and small-window
layouts in the test environment before releasing language changes. The UI
never changes actual contact names, organization data, or telephone numbers
merely because a new interface language is selected; existing English
transliteration behavior remains unchanged.
