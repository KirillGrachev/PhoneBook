//! Private contact annotations are not directory cache rows. Retired entries
//! remain encrypted and are never selected by a GUID without exact ownership.
//! Callers serialize all reads and writes with the config -> DB lock order.
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::Path;

use getrandom::getrandom;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

use super::{crypto, ownership};
use crate::error::AppError;

const FILE: &str = "contact-annotations.bin";
const MAX_ENTRIES: usize = 10_000;
pub(crate) const MAX_ANNOTATION_ID_BYTES: usize = 256;
const MAX_FIELD_BYTES: usize = 4096;
const MAX_BYTES: usize = crypto::MAX_CONTAINER_BYTES;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct AnnotationOwner(#[serde(with = "owner_hex")] [u8; 32]);

// A compact canonical encoding keeps large favorite sets within the bounded
// encrypted sidecar. This is encoding only, not a cryptographic primitive.
mod owner_hex {
    use serde::{de::Error, Deserialize, Deserializer, Serializer};
    const HEX: &[u8; 16] = b"0123456789abcdef";

    pub(super) fn serialize<S: Serializer>(
        value: &[u8; 32],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut text = String::with_capacity(64);
        for byte in value {
            text.push(HEX[(byte >> 4) as usize] as char);
            text.push(HEX[(byte & 15) as usize] as char);
        }
        serializer.serialize_str(&text)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<[u8; 32], D::Error> {
        let text = String::deserialize(deserializer)?;
        let bytes = text.as_bytes();
        if bytes.len() != 64 {
            return Err(D::Error::custom("invalid owner"));
        }
        let nibble = |byte: u8| HEX.iter().position(|v| *v == byte).map(|v| v as u8);
        let mut value = [0; 32];
        for (out, pair) in value.iter_mut().zip(bytes.as_chunks::<2>().0) {
            let high = nibble(pair[0]).ok_or_else(|| D::Error::custom("invalid owner"))?;
            let low = nibble(pair[1]).ok_or_else(|| D::Error::custom("invalid owner"))?;
            *out = high << 4 | low;
        }
        Ok(value)
    }
}

impl AnnotationOwner {
    pub(crate) fn external(token: &[u8; 16], row_token: &[u8; 16], row: &[u8; 32]) -> Self {
        let mut hash = Sha256::new();
        hash.update(b"phonebook/contact-annotations/external/v1\0");
        hash.update(token);
        hash.update(row_token);
        hash.update(row);
        Self(hash.finalize().into())
    }

    pub(crate) fn ad(token: &[u8; 16]) -> Self {
        let mut hash = Sha256::new();
        hash.update(b"phonebook/contact-annotations/ad/v1\0");
        hash.update(token);
        Self(hash.finalize().into())
    }
}

/// Only a fixed set of fields may be stored locally. Neither raw identity
/// evidence nor the owner token ever crosses IPC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AnnotationField {
    Email,
    MobilePhone,
    IpPhone,
    FullIpPhone,
    Organization,
    Department,
    JobTitle,
    Office,
    Manager,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContactAnnotation {
    pub favorite: bool,
    pub fields: BTreeMap<AnnotationField, String>,
}

impl Drop for ContactAnnotation {
    fn drop(&mut self) {
        for value in self.fields.values_mut() {
            value.zeroize();
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum AnnotationChange {
    Favorite {
        value: bool,
    },
    Field {
        field: AnnotationField,
        value: Option<String>,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VisibleFavorites {
    pub ids: Vec<String>,
    /// Indicates archived GUID-only data exists, not its contents or count.
    pub legacy_retained: bool,
}

impl ContactAnnotation {
    pub(crate) fn apply(&mut self, change: AnnotationChange) -> Result<(), AppError> {
        match change {
            AnnotationChange::Favorite { value } => self.favorite = value,
            AnnotationChange::Field { field, value } => {
                let value = Zeroizing::new(value.unwrap_or_default());
                if value.len() > MAX_FIELD_BYTES || value.chars().any(char::is_control) {
                    return Err(invalid());
                }
                let trimmed = value.trim();
                if let Some(mut old) = self.fields.remove(&field) {
                    old.zeroize();
                }
                if !trimmed.is_empty() {
                    self.fields.insert(field, trimmed.to_owned());
                }
            }
        }
        Ok(())
    }

    fn valid(&self) -> bool {
        self.fields.len() <= 9
            && self.fields.values().all(|value| {
                value.len() <= MAX_FIELD_BYTES
                    && !value.is_empty()
                    && value.trim() == value
                    && !value.chars().any(char::is_control)
            })
    }

    fn empty(&self) -> bool {
        !self.favorite && self.fields.is_empty()
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Key {
    owner: AnnotationOwner,
    id: String,
}

impl Drop for Key {
    fn drop(&mut self) {
        self.id.zeroize();
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    key: Key,
    value: ContactAnnotation,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Annotations {
    format: u8,
    entries: Vec<Entry>,
}

pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_ANNOTATION_ID_BYTES && !id.chars().any(char::is_control)
}

impl Annotations {
    fn empty() -> Self {
        Self {
            format: 1,
            entries: Vec::new(),
        }
    }

    fn valid(&self) -> bool {
        self.format == 1
            && self.entries.len() <= MAX_ENTRIES
            && self
                .entries
                .iter()
                .all(|entry| valid_id(&entry.key.id) && entry.value.valid() && !entry.value.empty())
            && self
                .entries
                .windows(2)
                .all(|pair| pair[0].key < pair[1].key)
    }

    fn find(&self, owner: AnnotationOwner, id: &str) -> Result<usize, usize> {
        self.entries.binary_search_by(|entry| {
            entry
                .key
                .owner
                .cmp(&owner)
                .then_with(|| entry.key.id.as_str().cmp(id))
        })
    }

    pub(crate) fn get(&self, owner: AnnotationOwner, id: &str) -> ContactAnnotation {
        self.find(owner, id)
            .ok()
            .map_or_else(ContactAnnotation::default, |index| {
                self.entries[index].value.clone()
            })
    }

    pub(crate) fn favorite_ids(&self) -> impl Iterator<Item = &str> {
        self.entries
            .iter()
            .filter(|entry| entry.value.favorite)
            .map(|entry| entry.key.id.as_str())
    }

    pub(crate) fn is_favorite(&self, owner: AnnotationOwner, id: &str) -> bool {
        self.find(owner, id)
            .is_ok_and(|index| self.entries[index].value.favorite)
    }

    pub(crate) fn set(
        &mut self,
        owner: AnnotationOwner,
        id: &str,
        value: ContactAnnotation,
    ) -> Result<(), AppError> {
        if !valid_id(id) || !value.valid() {
            return Err(invalid());
        }
        match self.find(owner, id) {
            Ok(index) => {
                if value.empty() {
                    self.entries.remove(index);
                } else {
                    self.entries[index].value = value;
                }
            }
            Err(index) if !value.empty() => {
                if self.entries.len() >= MAX_ENTRIES {
                    return Err(capacity());
                }
                self.entries.insert(
                    index,
                    Entry {
                        key: Key {
                            owner,
                            id: id.into(),
                        },
                        value,
                    },
                );
            }
            Err(_) => {}
        }
        Ok(())
    }

    /// Missing file only is an empty store. An inaccessible or malformed
    /// existing file is never silently replaced or reset.
    pub(crate) fn read(dir: &Path, root_key: &[u8; 32]) -> Result<Self, AppError> {
        ownership::check_directory(dir).map_err(|_| unavailable())?;
        let path = dir.join(FILE);
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Self::empty()),
            Err(_) => return Err(unavailable()),
            Ok(_) => {}
        }
        let file = ownership::open_checked(&path).map_err(|_| unavailable())?;
        let mut bytes = Vec::new();
        file.take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| unavailable())?;
        if bytes.len() > MAX_BYTES {
            return Err(unavailable());
        }
        let key = annotation_key(root_key)?;
        let plain = Zeroizing::new(crypto::decrypt(&bytes, &key).map_err(|_| unavailable())?);
        let result: Self = serde_json::from_slice(&plain).map_err(|_| unavailable())?;
        if !result.valid() {
            return Err(unavailable());
        }
        Ok(result)
    }

    /// Serialized size is bounded by the existing authenticated container
    /// cap. Adding one entry to a previously bounded file cannot allocate
    /// unbounded data. Capacity failure preserves the previous on-disk bytes;
    /// no automatic eviction of retired annotations.
    pub(crate) fn write(&self, dir: &Path, root_key: &[u8; 32]) -> Result<(), AppError> {
        if !self.valid() {
            return Err(invalid());
        }
        let plain = Zeroizing::new(serde_json::to_vec(self).map_err(|_| unavailable())?);
        if plain.len() > crypto::MAX_PLAINTEXT_BYTES {
            return Err(capacity());
        }
        let key = annotation_key(root_key)?;
        let payload = crypto::encrypt(&plain, &key).map_err(|_| unavailable())?;
        ownership::check_directory(dir).map_err(|_| unavailable())?;
        let path = dir.join(FILE);
        match fs::symlink_metadata(&path) {
            Ok(_) => {
                let _ = ownership::open_checked(&path).map_err(|_| unavailable())?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(unavailable()),
        }
        let mut suffix = [0; 16];
        getrandom(&mut suffix).map_err(|_| unavailable())?;
        let temp = dir.join(format!(
            ".contact-annotations-{:032x}.tmp",
            u128::from_le_bytes(suffix)
        ));
        let mut options = fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp).map_err(|_| unavailable())?;
        let result = ownership::check_regular_handle(&file)
            .and_then(|_| file.write_all(&payload).and_then(|_| file.sync_all()));
        drop(file);
        let result = result.and_then(|_| ownership::durable_replace(&temp, &path));
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result.map_err(|_| unavailable())
    }
}

fn annotation_key(root_key: &[u8; 32]) -> Result<Zeroizing<[u8; 32]>, AppError> {
    ownership::derive(root_key, b"phonebook/contact-annotations/storage-key/v1\0")
        .map_err(|_| unavailable())
}

fn invalid() -> AppError {
    AppError::Validation("Invalid contact annotation".into())
}
fn capacity() -> AppError {
    AppError::Config("Contact annotation storage capacity reached".into())
}
fn unavailable() -> AppError {
    AppError::Config("Contact annotation storage unavailable".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn owner_hex_requires_exact_canonical_lowercase_pairs() {
        let owner = AnnotationOwner([0xab; 32]);
        let canonical = serde_json::to_string(&owner).unwrap();
        assert_eq!(canonical, format!("\"{}\"", "ab".repeat(32)));
        assert!(serde_json::from_str::<AnnotationOwner>(&canonical).unwrap() == owner);
        for invalid in [
            "ab".repeat(31),
            "ab".repeat(33),
            "AB".repeat(32),
            "ax".repeat(32),
        ] {
            let json = serde_json::to_string(&invalid).unwrap();
            assert!(serde_json::from_str::<AnnotationOwner>(&json).is_err());
        }
    }

    fn directory() -> std::path::PathBuf {
        let mut random = [0; 16];
        getrandom(&mut random).unwrap();
        let dir = std::env::temp_dir().join(format!(
            "phonebook-annotations-{:032x}",
            u128::from_le_bytes(random)
        ));
        fs::create_dir(&dir).unwrap();
        dir
    }
    fn value(text: &str) -> ContactAnnotation {
        ContactAnnotation {
            favorite: true,
            fields: BTreeMap::from([(AnnotationField::Email, text.into())]),
        }
    }

    #[test]
    fn exact_owner_keeps_own_annotation_and_retired_owner_stays_encrypted() {
        let dir = directory();
        let root = [4; 32];
        let a = AnnotationOwner::ad(&[1; 16]);
        let b = AnnotationOwner::ad(&[2; 16]);
        let mut store = Annotations::read(&dir, &root).unwrap();
        store
            .set(a, "synthetic", value("old@example.invalid"))
            .unwrap();
        store.write(&dir, &root).unwrap();
        let mut store = Annotations::read(&dir, &root).unwrap();
        assert_eq!(
            store.get(a, "synthetic").fields[&AnnotationField::Email],
            "old@example.invalid"
        );
        assert!(store.get(b, "synthetic").empty());
        store
            .set(b, "synthetic", value("new@example.invalid"))
            .unwrap();
        store.write(&dir, &root).unwrap();
        let store = Annotations::read(&dir, &root).unwrap();
        assert!(store.is_favorite(a, "synthetic") && store.is_favorite(b, "synthetic"));
        assert_eq!(
            store.get(b, "synthetic").fields[&AnnotationField::Email],
            "new@example.invalid"
        );
        let bytes = fs::read(dir.join(FILE)).unwrap();
        assert!(!bytes
            .windows(b"old@example.invalid".len())
            .any(|part| part == b"old@example.invalid"));
        assert!(crypto::decrypt(&bytes, &root).is_err());
        assert!(Annotations::read(&dir, &[5; 32]).is_err());
        fs::remove_file(dir.join(FILE)).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn capacity_and_invalid_updates_do_not_replace_last_valid_bytes() {
        let dir = directory();
        let root = [4; 32];
        let owner = AnnotationOwner::ad(&[1; 16]);
        let mut store = Annotations::empty();
        store
            .set(owner, "first", value("kept@example.invalid"))
            .unwrap();
        store.write(&dir, &root).unwrap();
        let before = fs::read(dir.join(FILE)).unwrap();
        assert!(store
            .set(owner, "bad", value(&"x".repeat(MAX_FIELD_BYTES + 1)))
            .is_err());
        for index in 0..400 {
            store
                .set(
                    owner,
                    &format!("synthetic-{index}"),
                    value(&"x".repeat(MAX_FIELD_BYTES)),
                )
                .unwrap();
        }
        assert!(store.write(&dir, &root).is_err());
        assert_eq!(fs::read(dir.join(FILE)).unwrap(), before);
        fs::remove_file(dir.join(FILE)).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn five_thousand_standard_guid_favorites_fit_without_eviction() {
        let dir = directory();
        let root = [4; 32];
        let owner = AnnotationOwner::ad(&[1; 16]);
        let mut store = Annotations::empty();
        for index in 0..5000 {
            store
                .set(
                    owner,
                    &format!("00000000-0000-0000-0000-{index:012x}"),
                    ContactAnnotation {
                        favorite: true,
                        fields: BTreeMap::new(),
                    },
                )
                .unwrap();
        }
        store.write(&dir, &root).unwrap();
        let store = Annotations::read(&dir, &root).unwrap();
        assert_eq!(store.favorite_ids().count(), 5000);
        fs::remove_file(dir.join(FILE)).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn corrupt_existing_file_is_not_treated_as_an_empty_store() {
        let dir = directory();
        let bytes = b"synthetic corrupt";
        fs::write(dir.join(FILE), bytes).unwrap();
        assert!(Annotations::read(&dir, &[4; 32]).is_err());
        assert_eq!(fs::read(dir.join(FILE)).unwrap(), bytes);
        fs::remove_file(dir.join(FILE)).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
