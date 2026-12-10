//! The add-on registry's index: which add-ons are listed, where each version's package is,
//! and the author key each add-on is pinned to. See docs/decisions/0007.

use std::collections::HashSet;

use minisign_verify::PublicKey;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{AddonId, Host, Package, Permission};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Index {
    pub addons: Vec<Listing>,
    /// Stolen author keys: their packages are refused, installed or not.
    #[serde(default)]
    pub revoked_keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Listing {
    pub id: AddonId,
    pub name: String,
    pub description: String,
    /// The author's public key; every listed package must be signed by it.
    pub key: String,
    /// Where its source code lives.
    pub source: String,
    pub versions: Vec<Release>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Release {
    pub version: Version,
    pub url: String,
    /// The package file's SHA-256, in lowercase hex.
    pub sha256: String,
    #[serde(default)]
    pub permissions: Vec<Permission>,
    #[serde(default)]
    pub network: Vec<Host>,
    /// A maintainer read this version's code.
    #[serde(default)]
    pub verified: bool,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RegistryError {
    #[error("the index is not valid: {0}")]
    Invalid(String),
    #[error("{0} is not listed")]
    NotListed(String),
    #[error("the downloaded package does not match the index: {0}")]
    Mismatch(String),
}

fn invalid(detail: String) -> RegistryError {
    RegistryError::Invalid(detail)
}

/// A URL the app may fetch from: HTTPS, or plain HTTP to this machine for tests.
fn secure(url: &str) -> bool {
    url.starts_with("https://")
        || [
            "http://localhost:",
            "http://127.0.0.1:",
            "http://localhost/",
            "http://127.0.0.1/",
        ]
        .iter()
        .any(|p| url.starts_with(p))
}

impl Index {
    pub fn parse(json: &str) -> Result<Self, RegistryError> {
        let index: Self = serde_json::from_str(json).map_err(|e| invalid(e.to_string()))?;
        let mut ids = HashSet::new();
        for listing in &index.addons {
            let id = listing.id.as_str();
            if id.starts_with("stillpost.") || !ids.insert(id) {
                return Err(invalid(format!("{id} is reserved or listed twice")));
            }
            PublicKey::from_base64(&listing.key)
                .map_err(|_| invalid(format!("{id} has no valid key")))?;
            let mut versions = HashSet::new();
            for release in &listing.versions {
                let v = &release.version;
                if !versions.insert(v) || !secure(&release.url) {
                    return Err(invalid(format!(
                        "{id} {v} is listed twice or not over HTTPS"
                    )));
                }
                if release.sha256.len() != 64
                    || !release
                        .sha256
                        .bytes()
                        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                {
                    return Err(invalid(format!("{id} {v} has no valid sha256")));
                }
            }
        }
        Ok(index)
    }

    pub fn listing(&self, id: &str) -> Option<&Listing> {
        self.addons.iter().find(|l| l.id.as_str() == id)
    }

    pub fn is_revoked(&self, key: &str) -> bool {
        self.revoked_keys.iter().any(|k| k == key)
    }

    /// Reads a downloaded package and checks it is exactly what the index lists: the same
    /// file, signed by the pinned key, asking for what the index says.
    pub fn check(
        &self,
        id: &str,
        version: &Version,
        bytes: &[u8],
    ) -> Result<Package, RegistryError> {
        let not_listed = || RegistryError::NotListed(format!("{id} {version}"));
        let listing = self.listing(id).ok_or_else(not_listed)?;
        let release = listing
            .versions
            .iter()
            .find(|r| &r.version == version)
            .ok_or_else(not_listed)?;
        let mismatch = |what: &str| RegistryError::Mismatch(what.to_owned());
        if hex(&Sha256::digest(bytes)) != release.sha256 {
            return Err(mismatch("its checksum differs"));
        }
        let package = Package::read(bytes).map_err(|e| RegistryError::Mismatch(e.to_string()))?;
        let m = &package.manifest;
        if !package.signed || m.key.as_deref() != Some(listing.key.as_str()) {
            return Err(mismatch("it is not signed by the add-on's key"));
        }
        if self.is_revoked(&listing.key) {
            return Err(mismatch("its author's key was revoked"));
        }
        if m.id.as_str() != id || &m.version != version {
            return Err(mismatch("its ID or version differs"));
        }
        let permissions = |p: &[Permission]| p.iter().map(|p| p.as_str()).collect::<HashSet<_>>();
        let hosts = |h: &[Host]| {
            h.iter()
                .map(|h| h.as_str().to_owned())
                .collect::<HashSet<_>>()
        };
        if permissions(&m.permissions) != permissions(&release.permissions)
            || hosts(&m.network) != hosts(&release.network)
        {
            return Err(mismatch("it asks for other permissions or hosts"));
        }
        Ok(package)
    }

    /// What a change to the index does that needs a maintainer's eye: a changed key, or a
    /// listed version that changed or went away. Only `verified` may change on a version.
    pub fn changes_from(&self, previous: &Index) -> Vec<String> {
        let mut changes = Vec::new();
        for old in &previous.addons {
            let id = old.id.as_str();
            let Some(new) = self.listing(id) else {
                changes.push(format!("{id} was removed"));
                continue;
            };
            if new.key != old.key {
                changes.push(format!("{id} changed its key"));
            }
            for release in &old.versions {
                let kept = new.versions.iter().find(|r| r.version == release.version);
                if kept.is_none_or(|r| {
                    Release {
                        verified: release.verified,
                        ..r.clone()
                    } != *release
                }) {
                    changes.push(format!("{id} {} changed or was removed", release.version));
                }
            }
        }
        changes
    }
}

impl Listing {
    /// The newest version.
    pub fn latest(&self) -> Option<&Release> {
        self.versions
            .iter()
            .max_by(|a, b| a.version.cmp(&b.version))
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::tests::{key, signed};

    fn index(key: &str, sha256: &str, permissions: &str) -> String {
        format!(
            r#"{{"addons": [{{"id": "org.example.notes", "name": "Notes", "description": "Notes.",
              "key": "{key}", "source": "https://example.com/notes",
              "versions": [{{"version": "1.0.0", "url": "https://example.com/notes-1.0.0.zip",
                "sha256": "{sha256}", "permissions": {permissions}}}]}}]}}"#
        )
    }

    #[test]
    fn a_listed_package_is_checked_against_its_entry() {
        let author = key();
        let package = signed(&author, &author, b"<p>notes");
        let pk = author.pk.to_base64();
        let sha = hex(&Sha256::digest(&package));
        let v = Version::new(1, 0, 0);

        let ok = Index::parse(&index(&pk, &sha, "[]")).unwrap();
        assert!(ok.check("org.example.notes", &v, &package).is_ok());
        assert_eq!(
            ok.listing("org.example.notes")
                .unwrap()
                .latest()
                .unwrap()
                .version,
            v
        );

        let other = key();
        let wrong_key = Index::parse(&index(&other.pk.to_base64(), &sha, "[]")).unwrap();
        assert!(matches!(
            wrong_key.check("org.example.notes", &v, &package),
            Err(RegistryError::Mismatch(_))
        ));

        let wrong_sum = Index::parse(&index(&pk, &"0".repeat(64), "[]")).unwrap();
        assert!(wrong_sum.check("org.example.notes", &v, &package).is_err());

        let more = Index::parse(&index(&pk, &sha, r#"["mail:read"]"#)).unwrap();
        assert!(more.check("org.example.notes", &v, &package).is_err());

        let mut revoked = ok.clone();
        revoked.revoked_keys.push(pk.clone());
        assert!(revoked.check("org.example.notes", &v, &package).is_err());

        assert!(matches!(
            ok.check("org.example.other", &v, &package),
            Err(RegistryError::NotListed(_))
        ));
    }

    #[test]
    fn the_index_refuses_bad_entries() {
        let pk = key().pk.to_base64();
        let sha = "a".repeat(64);
        assert!(Index::parse(&index(&pk, &sha, "[]")).is_ok());
        assert!(Index::parse(&index("nope", &sha, "[]")).is_err());
        assert!(Index::parse(&index(&pk, "ABC", "[]")).is_err());
        assert!(Index::parse(&index(&pk, &sha, r#"["mail:everything"]"#)).is_err());
        let http = index(&pk, &sha, "[]")
            .replace("https://example.com/notes-", "http://example.com/notes-");
        assert!(Index::parse(&http).is_err());
        let reserved = index(&pk, &sha, "[]").replace("org.example.notes", "stillpost.notes");
        assert!(Index::parse(&reserved).is_err());
    }

    #[test]
    fn key_changes_and_rewritten_versions_are_flagged() {
        let pk = key().pk.to_base64();
        let sha = "a".repeat(64);
        let old = Index::parse(&index(&pk, &sha, "[]")).unwrap();

        let mut verified = old.clone();
        verified.addons[0].versions[0].verified = true;
        assert!(verified.changes_from(&old).is_empty());

        let mut rekeyed = old.clone();
        rekeyed.addons[0].key = key().pk.to_base64();
        assert_eq!(
            rekeyed.changes_from(&old),
            ["org.example.notes changed its key"]
        );

        let mut rewritten = old.clone();
        rewritten.addons[0].versions[0].sha256 = "b".repeat(64);
        assert_eq!(rewritten.changes_from(&old).len(), 1);

        let empty = Index {
            addons: vec![],
            revoked_keys: vec![],
        };
        assert_eq!(empty.changes_from(&old), ["org.example.notes was removed"]);
    }
}
