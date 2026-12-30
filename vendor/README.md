# Vendored dependencies

This directory provides an optional local npm cache for unreliable network connections. The cache contents are generated, not committed.

```
vendor/
├── npm-cache/     # generated cache for the selected platforms
├── manifest.json  # audit list: package, version, resolved URL, integrity
└── picomatch/     # patched picomatch (file: dependency, see its PATCH-NOTES.md)
```

## How to use it

For a normal first install from a fresh checkout, use the locked dependency tree from the project root:

```bat
npm.cmd ci
```

The first install normally needs registry access. Prepare and verify the cache before working offline:

```bat
npm.cmd run vendor:fetch
npm.cmd run vendor:verify
npm.cmd ci --offline
```

## How it works

`.npmrc` in the project root points npm at the vendored store:

```ini
cache=vendor/npm-cache
prefer-offline=true
```

* After `vendor:fetch`, the selected registry tarballs from `package-lock.json` are in
  `vendor/npm-cache/_cacache`, under the exact key npm looks up
  (`make-fetch-happen:request-cache:<registry url>`).
* The cache is ignored by Git and absent in a fresh checkout. To work offline,
  generate it in advance or copy a verified cache from the same lockfile.
* `prefer-offline` is used instead of a hard `offline`. Anything that is not
  vendored is still fetched from the network, so the setup degrades gracefully
  rather than failing.
* The lockfile, the dependency tree and all upstream `integrity` hashes are
  untouched. npm still verifies every archive against its SHA-512 hash.

The fallback network settings in `.npmrc` are deliberately conservative, because
corporate proxies and antivirus filters often reset parallel TLS connections
(`ECONNRESET`):

```ini
maxsockets=1
fetch-retries=5
fetch-retry-mintimeout=20000
fetch-retry-maxtimeout=120000
fetch-timeout=600000
```

## Which platforms are covered

Platform selection follows what the project actually builds and tests on:
`.github/workflows/release.yml` and `ci.yml` use `windows-latest` and
`ubuntu-24.04`, and the release artifacts are Windows x64.

Cache targets by default:

| Target | Coverage |
| --- | --- |
| `win32-x64` (release + workstation) | Verified against the current lockfile |
| `linux-x64` (CI, glibc **and** musl) | Verified against the current lockfile |

Both glibc and musl builds of x64 are included deliberately. `package-lock.json`
v3 records `os` and `cpu` but **no `libc` field**, so npm cannot distinguish the
two and requests the musl variant even on a glibc host. Leaving musl out caused
exactly four network fetches on Ubuntu — a hole in the project's own CI coverage.

Not vendored: macOS, Windows ARM64, Linux ARM/ppc64/riscv64, FreeBSD, Android.
The project never builds or runs on those, and their native binaries add
**~222 MB** (the store would grow from ~107 MB to ~308 MB). If such a target is
ever added, either run `npm.cmd run vendor:fetch -- --all-platforms` or let the
`prefer-offline` fallback fetch just those few archives.

Coverage is asserted, not assumed:

```bat
npm.cmd run vendor:verify
```

```text
win32-x64: <total>/<total> vendored and valid -> OK
linux-x64: <total>/<total> vendored and valid -> OK
```

The script mirrors npm's os/cpu filtering and checks every archive against its
lockfile integrity hash, exiting non-zero on any gap. To check another target:

```bat
node scripts/vendor-verify.mjs --platform darwin-arm64
```

`npm.cmd ci --offline` prevents registry access. Installation still requires compatible native packages and any separate prerequisites.

## Refreshing the store

After changing dependencies (and committing the updated `package-lock.json`):

```bat
npm.cmd run vendor:fetch
```

Options:

```bat
node scripts/vendor-fetch.mjs --all-platforms   # every optional native binary
node scripts/vendor-fetch.mjs --force           # re-download even if present
```

The script downloads each tarball, verifies its integrity against the lockfile
and only then writes it into the store, so a truncated download can never poison
the cache. `vendor/manifest.json` is regenerated as the audit list.

## Notes

* All of `vendor/npm-cache/` is gitignored. Cache contents can be copied locally
  between checkouts using the same lockfile and checked with `vendor:verify`.
* The store is excluded from the Vite file watcher and from Tailwind's source
  scanner (`@source not` in `src/index.css`) — it is a binary package store, not
  application source.
* If the project directory is read-only, npm cannot write its logs there. Either
  make it writable or override the cache location for that run:
  `npm.cmd ci --cache "%LOCALAPPDATA%\npm-cache"`.
