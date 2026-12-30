import { readFileSync } from 'node:fs';

// Release manifests and the root package entries in both lockfiles must agree.
const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8');
const pkg = JSON.parse(read('../package.json'));
const npmLock = JSON.parse(read('../package-lock.json'));
const tauriVersion = JSON.parse(read('../src-tauri/tauri.conf.json')).version;
const cargoVersion = read('../src-tauri/Cargo.toml').match(/^version = "([^"]+)"/m)?.[1];
const cargoPackages = read('../src-tauri/Cargo.lock').split(/^\[\[package\]\]\s*$/m);
const appPackages = cargoPackages.filter((entry) => entry.match(/^name = "([^"]+)"\s*$/m)?.[1] === pkg.name);
const cargoLockVersion = appPackages.length === 1 ? appPackages[0].match(/^version = "([^"]+)"/m)?.[1] : undefined;

const versions = {
  package: pkg.version,
  npmLock: npmLock.version,
  npmLockRoot: npmLock.packages?.['']?.version,
  tauri: tauriVersion,
  cargo: cargoVersion,
  cargoLock: cargoLockVersion,
};

if (
  typeof pkg.version !== 'string' ||
  !pkg.version ||
  Object.values(versions).some((version) => version !== pkg.version)
) {
  console.error('Version mismatch:', versions);
  process.exit(1);
}

console.log(`version ${pkg.version} is consistent across manifests and lockfiles`);
