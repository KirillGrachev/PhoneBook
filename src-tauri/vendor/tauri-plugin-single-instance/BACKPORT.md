# Tauri single-instance 2.5.5 local backport

Base: official crates.io package tauri-plugin-single-instance 2.5.5, SHA-256
726b6da0dd5bd1344f84f4108a622c07d01923baacb5c803a605189672c5352f.
Original sources and dual MIT/Apache-2.0 licenses retained; see LICENSE* and original copyright headers.
Upstream proposed migration: https://github.com/tauri-apps/plugins-workspace/pull/3759
Upstream proposal head f88a7fdae2e6467803a5ac7fd5cc58f066b4eb58 (base dbddc283052e75d29e5221ad8df5d962171afdbd). Author: owenpkent. Upstream code, documentation and tests backported, preserving native Windows/macOS implementations.
Local adaptation: registry manifest uses zbus =6.11.1, compatible with MSRV 1.89, and enables unixexec to retain existing transport support.
This is a temporary audited local source patch, not an official Tauri release.
Remove the local dependency once an upstream release resolves RustSec RUSTSEC-2026-0370/0371/0372 and all tests pass.
The original registry package Cargo.lock and Cargo.toml.orig are not included in the vendored build source; root Cargo.lock is authoritative.
Original .cargo_vcs_info.json points to upstream published source 128190689dbe59b59d344e01bf07b00862aa3791.
The vendored dependency has no crates.io source in the root Cargo.lock. The upstream.cdx.json feeds its original crates.io package identity to OSV in addition to the complete current root lockfile, retaining conservative advisory coverage of the vendor base. The hash identifies the original archive, not modified files.

Removed one whitespace-only line indentation in the original CHANGELOG.md to pass git diff --check; source code remains unchanged except the documented backport.
