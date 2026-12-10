//! An add-on package: one zip archive holding `addon.toml`, a view's files and, for a
//! provider, its component as `component.wasm`. Everything is checked before use.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use crate::Manifest;

/// The largest package file.
pub const MAX_PACKAGE: usize = 32 << 20;
/// The most a package may unpack to, all files together.
const MAX_UNPACKED: u64 = 64 << 20;
const MAX_FILES: usize = 1000;

pub const COMPONENT: &str = "component.wasm";

#[derive(Debug, Clone)]
pub struct Package {
    pub manifest: Manifest,
    /// Every file but the manifest, by its path inside the package.
    pub files: BTreeMap<String, Vec<u8>>,
}

#[derive(Debug, thiserror::Error)]
pub enum PackageError {
    #[error("the package is not a valid zip archive: {0}")]
    Archive(String),
    #[error("the package is larger than {} MiB", MAX_PACKAGE >> 20)]
    TooLarge,
    #[error("the package has more than {MAX_FILES} files")]
    TooManyFiles,
    #[error("the package holds a file outside it, or a link: {0}")]
    BadPath(String),
    #[error("the package has no addon.toml")]
    NoManifest,
    #[error("addon.toml: {0}")]
    Manifest(#[from] crate::Error),
    #[error("an add-on that provides {0} needs {1} in its package")]
    Missing(String, &'static str),
    #[error("an add-on without a view or a store has nothing to install")]
    Empty,
    #[error("the package lacks the icon its manifest names: {0}")]
    NoIcon(String),
}

impl Package {
    pub fn read(bytes: &[u8]) -> Result<Self, PackageError> {
        if bytes.len() > MAX_PACKAGE {
            return Err(PackageError::TooLarge);
        }
        let archive_error = |e: zip::result::ZipError| PackageError::Archive(e.to_string());
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(archive_error)?;
        if archive.len() > MAX_FILES {
            return Err(PackageError::TooManyFiles);
        }
        let mut files = BTreeMap::new();
        let mut budget = MAX_UNPACKED;
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).map_err(archive_error)?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().map_err(archive_error)?.into_owned();
            let safe = !name.is_empty()
                && !name.starts_with('/')
                && !name.contains('\\')
                && name.split('/').all(|part| !matches!(part, "" | "." | ".."));
            if !safe || entry.is_symlink() || files.contains_key(&name) {
                return Err(PackageError::BadPath(name));
            }
            // The archive's own sizes may lie, so the limit applies to what is read.
            let mut content = Vec::new();
            (&mut entry)
                .take(budget + 1)
                .read_to_end(&mut content)
                .map_err(|e| PackageError::Archive(e.to_string()))?;
            budget = budget
                .checked_sub(content.len() as u64)
                .ok_or(PackageError::TooLarge)?;
            files.insert(name, content);
        }
        let manifest = files.remove("addon.toml").ok_or(PackageError::NoManifest)?;
        let manifest = Manifest::parse(&String::from_utf8_lossy(&manifest))?;
        let mut has_something = false;
        for contract in &manifest.provides {
            let contract = contract.as_str();
            let needs = if contract.ends_with(".store") {
                COMPONENT
            } else if contract.ends_with(".view") || contract == "theme" {
                "index.html"
            } else {
                continue;
            };
            if !files.contains_key(needs) {
                return Err(PackageError::Missing(contract.to_owned(), needs));
            }
            has_something = true;
        }
        if !has_something {
            return Err(PackageError::Empty);
        }
        if let Some(rail) = &manifest.contributes.rail
            && !files.contains_key(&rail.icon)
        {
            return Err(PackageError::NoIcon(rail.icon.clone()));
        }
        Ok(Self { manifest, files })
    }

    /// The provider component, if the add-on provides a store.
    pub fn component(&self) -> Option<&[u8]> {
        self.manifest
            .provides
            .iter()
            .any(|c| c.as_str().ends_with(".store"))
            .then(|| self.files.get(COMPONENT).map(Vec::as_slice))
            .flatten()
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use zip::write::SimpleFileOptions;

    use super::*;

    const VIEW: &str = "id = \"org.example.notes\"\nversion = \"1.0.0\"\nprovides = [\"notes.view\"]\n\
                        languages = [\"en\"]\n\
                        [contributes.rail]\nicon = \"notes.svg\"\ntitle = \"Notes\"\n";

    fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in files {
            writer
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(content).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn reads_a_view_with_its_files() {
        let package = Package::read(&zip(&[
            ("addon.toml", VIEW.as_bytes()),
            ("index.html", b"<html>"),
            ("notes.svg", b"<svg/>"),
            ("assets/app.js", b"1"),
        ]))
        .unwrap();

        assert_eq!(package.manifest.id.as_str(), "org.example.notes");
        assert_eq!(
            package.files.keys().collect::<Vec<_>>(),
            ["assets/app.js", "index.html", "notes.svg"]
        );
        assert!(package.component().is_none());
    }

    #[test]
    fn needs_what_its_contracts_load() {
        let provider =
            "id = \"org.example.p\"\nversion = \"1.0.0\"\nprovides = [\"tasks.store\"]\n";

        let view = Package::read(&zip(&[("addon.toml", VIEW.as_bytes())]));
        let store = Package::read(&zip(&[("addon.toml", provider.as_bytes())]));
        let with_component = Package::read(&zip(&[
            ("addon.toml", provider.as_bytes()),
            (COMPONENT, b"\0asm"),
        ]))
        .unwrap();

        assert!(matches!(view, Err(PackageError::Missing(_, "index.html"))));
        assert!(matches!(store, Err(PackageError::Missing(_, COMPONENT))));
        assert_eq!(with_component.component(), Some(&b"\0asm"[..]));
    }

    #[test]
    fn needs_the_icon_its_rail_names() {
        let package = Package::read(&zip(&[
            ("addon.toml", VIEW.as_bytes()),
            ("index.html", b""),
        ]));

        assert!(matches!(package, Err(PackageError::NoIcon(icon)) if icon == "notes.svg"));
    }

    #[test]
    fn refuses_paths_outside_the_package_and_other_archives() {
        for name in ["../evil.js", "/etc/passwd", "a//b", "a\\b.js", "./x"] {
            let package = zip(&[
                ("addon.toml", VIEW.as_bytes()),
                ("index.html", b""),
                (name, b""),
            ]);

            assert!(
                matches!(Package::read(&package), Err(PackageError::BadPath(n)) if n == name),
                "{name}"
            );
        }
        assert!(matches!(
            Package::read(b"not a zip"),
            Err(PackageError::Archive(_))
        ));
        assert!(matches!(
            Package::read(&zip(&[("index.html", b"")])),
            Err(PackageError::NoManifest)
        ));
    }

    #[test]
    fn stops_reading_past_the_unpacked_limit() {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        writer.start_file("addon.toml", options).unwrap();
        writer.write_all(VIEW.as_bytes()).unwrap();
        writer.start_file("index.html", options).unwrap();
        writer
            .write_all(&vec![b' '; (MAX_UNPACKED + 1) as usize])
            .unwrap();
        let bomb = writer.finish().unwrap().into_inner();

        assert!(bomb.len() < MAX_PACKAGE);
        assert!(matches!(Package::read(&bomb), Err(PackageError::TooLarge)));
    }
}
