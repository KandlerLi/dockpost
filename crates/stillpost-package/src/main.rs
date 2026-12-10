//! Packs an add-on's built files into a package and signs it with its author's key
//! (docs/decisions/0007). Usage:
//!
//! ```text
//! stillpost-package keygen <secret-key-file> [--unencrypted]
//! stillpost-package pack <dir> [--key <secret-key-file>] [--out <package.zip>]
//! stillpost-package release <package.zip> --url <where it is published>
//! stillpost-package check-index <index.json> [--previous <index.json>]
//! ```
//!
//! `release` prints a version's entry for the registry's index; `check-index` is what the
//! registry's CI runs on every change.

use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use minisign::{KeyAlgorithm, KeyPair, PublicKey, SecretKey, SecretKeyBox};
use stillpost_addon::{Index, Manifest, Package, Release, SIGNATURE, signed_content};
use zip::write::SimpleFileOptions;

type Result<T> = std::result::Result<T, String>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| {
        let at = args.iter().position(|a| a == name)?;
        args.get(at + 1).cloned()
    };
    let usage = "usage:\n  stillpost-package keygen <secret-key-file> [--unencrypted]\n  \
                 stillpost-package pack <dir> [--key <secret-key-file>] [--out <package.zip>]\n  \
                 stillpost-package release <package.zip> --url <url>\n  \
                 stillpost-package check-index <index.json> [--previous <index.json>]";
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{usage}");
        return ExitCode::SUCCESS;
    }
    let result = match args.first().map(String::as_str) {
        Some("keygen") if args.len() >= 2 => keygen(
            Path::new(&args[1]),
            !args.iter().any(|a| a == "--unencrypted"),
        )
        .map(|key| {
            println!("Add this line to the add-on's addon.toml, above its first [table]:");
            println!("key = \"{key}\"");
        }),
        Some("pack") if args.len() >= 2 => {
            let key = flag("--key").map(PathBuf::from);
            pack(Path::new(&args[1]), key.as_deref()).and_then(|(manifest, bytes)| {
                let out = flag("--out").map_or_else(
                    || format!("{}-{}.zip", manifest.id.as_str(), manifest.version),
                    |o| o.clone(),
                );
                std::fs::write(&out, bytes).map_err(|e| format!("cannot write {out}: {e}"))?;
                let signed = if key.is_some() { "signed" } else { "unsigned" };
                println!("{out} ({signed})");
                Ok(())
            })
        }
        Some("release") if args.len() >= 2 => flag("--url")
            .ok_or_else(|| "release needs --url".to_owned())
            .and_then(|url| release(Path::new(&args[1]), url))
            .map(|entry| println!("{entry}")),
        Some("check-index") if args.len() >= 2 => check_index(
            Path::new(&args[1]),
            flag("--previous").as_deref().map(Path::new),
        ),
        _ => Err(usage.to_owned()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// Writes a new Ed25519 secret key to `file`, password-protected unless `encrypted` is
/// false, and returns the public key for the manifest.
fn keygen(file: &Path, encrypted: bool) -> Result<String> {
    let pair = if encrypted {
        KeyPair::generate_encrypted_keypair(KeyAlgorithm::Ed25519, None)
    } else {
        KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519)
    }
    .map_err(|e| e.to_string())?;
    let secret = pair
        .sk
        .to_box(None)
        .map_err(|e| e.to_string())?
        .into_string();
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(file)
        .and_then(|mut f| f.write_all(secret.as_bytes()))
        .map_err(|e| format!("cannot create {}: {e}", file.display()))?;
    Ok(pair.pk.to_base64())
}

fn secret_key(file: &Path) -> Result<SecretKey> {
    let text = std::fs::read_to_string(file)
        .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    SecretKey::from_unencrypted_box(SecretKeyBox::from_string(&text).map_err(|e| e.to_string())?)
        .or_else(|_| {
            SecretKey::from_box(
                SecretKeyBox::from_string(&text).map_err(|e| e.to_string())?,
                None,
            )
            .map_err(|e| e.to_string())
        })
}

/// Every file under `dir`, by its path with `/` separators, but an old signature.
fn files(dir: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut files = BTreeMap::new();
    let mut pending = vec![dir.to_owned()];
    while let Some(folder) = pending.pop() {
        let entries = std::fs::read_dir(&folder)
            .map_err(|e| format!("cannot read {}: {e}", folder.display()))?;
        for entry in entries {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            let relative = path.strip_prefix(dir).expect("under dir");
            let name = relative
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            if name != SIGNATURE {
                let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
                files.insert(name, bytes);
            }
        }
    }
    Ok(files)
}

/// Packs the add-on in `dir`, signed with the secret key in `key` if given, and checks
/// the result as Stillpost will.
fn pack(dir: &Path, key: Option<&Path>) -> Result<(Manifest, Vec<u8>)> {
    let files = files(dir)?;
    let manifest = files
        .get("addon.toml")
        .ok_or("the folder has no addon.toml")?;
    let manifest =
        Manifest::parse(&String::from_utf8_lossy(manifest)).map_err(|e| e.to_string())?;
    let signature = match (key, &manifest.key) {
        (None, None) => None,
        (None, Some(_)) => return Err("addon.toml names a key: sign with --key".to_owned()),
        (Some(file), named) => {
            let secret = secret_key(file)?;
            let public = PublicKey::from_secret_key(&secret).map_err(|e| e.to_string())?;
            if named.as_deref() != Some(public.to_base64().as_str()) {
                return Err(format!(
                    "addon.toml must name this key, above its first [table]:\nkey = \"{}\"",
                    public.to_base64()
                ));
            }
            let comment = format!("{} {}", manifest.id.as_str(), manifest.version);
            let content = Cursor::new(signed_content(&files));
            let signature = minisign::sign(Some(&public), &secret, content, Some(&comment), None)
                .map_err(|e| e.to_string())?;
            Some(signature.into_string())
        }
    };
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let entries = files.iter().map(|(p, b)| (p.as_str(), b.as_slice()));
    let signature = signature.as_ref().map(|s| (SIGNATURE, s.as_bytes()));
    for (name, bytes) in entries.chain(signature) {
        writer
            .start_file(name, options)
            .map_err(|e| e.to_string())?;
        writer.write_all(bytes).map_err(|e| e.to_string())?;
    }
    let bytes = writer.finish().map_err(|e| e.to_string())?.into_inner();
    let package = Package::read(&bytes).map_err(|e| format!("the package is not valid: {e}"))?;
    lint(&package)?;
    Ok((package.manifest, bytes))
}

/// Mistakes Stillpost would only notice once the package is installed and used.
fn lint(package: &Package) -> Result<()> {
    let m = &package.manifest;
    let stores = m.provides.iter().any(|c| c.as_str().ends_with(".store"));
    match package.files.get(stillpost_addon::COMPONENT) {
        Some(wasm) => {
            // A component, not a core module: `\0asm`, then the component layer's version.
            if wasm.get(..8) != Some(b"\0asm\x0d\0\x01\0".as_slice()) {
                return Err(format!(
                    "{} is not a WebAssembly component: build it for wasm32-wasip2",
                    stillpost_addon::COMPONENT
                ));
            }
            if !stores || m.contributes.account.is_none() {
                return Err(
                    "a provider provides a *.store contract and has [contributes.account]".into(),
                );
            }
        }
        None if stores || m.contributes.account.is_some() => {
            return Err(format!(
                "a provider needs its {}",
                stillpost_addon::COMPONENT
            ));
        }
        None if !m.network.is_empty() => {
            return Err("network is for providers; a view reaches nothing on its own".into());
        }
        None => {}
    }
    Ok(())
}

/// A version's entry for the index, from its package.
fn release(file: &Path, url: String) -> Result<String> {
    let bytes = std::fs::read(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let package = Package::read(&bytes).map_err(|e| e.to_string())?;
    if !package.signed {
        return Err("the registry lists signed packages only".to_owned());
    }
    let m = package.manifest;
    let entry = Release {
        version: m.version,
        url,
        sha256: stillpost_addon::hex(&<sha2::Sha256 as sha2::Digest>::digest(&bytes)),
        permissions: m.permissions,
        network: m.network,
        verified: false,
    };
    serde_json::to_string_pretty(&entry).map_err(|e| e.to_string())
}

fn read_index(file: &Path) -> Result<Index> {
    let text = std::fs::read_to_string(file)
        .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    Index::parse(&text).map_err(|e| format!("{}: {e}", file.display()))
}

/// Validates the index, downloads every listed package and checks it against its entry,
/// and names what changed since `previous` that a maintainer must look at.
fn check_index(file: &Path, previous: Option<&Path>) -> Result<()> {
    let index = read_index(file)?;
    let mut problems = match previous {
        Some(previous) => index.changes_from(&read_index(previous)?),
        None => Vec::new(),
    };
    for listing in &index.addons {
        for release in &listing.versions {
            let id = listing.id.as_str();
            // ponytail: curl does the downloading, which keeps HTTP out of this crate.
            let output = std::process::Command::new("curl")
                .args(["-fsSL", "--max-filesize", "33554432", &release.url])
                .output()
                .map_err(|e| format!("cannot run curl: {e}"))?;
            let checked = if output.status.success() {
                index
                    .check(id, &release.version, &output.stdout)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            } else {
                Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
            };
            match checked {
                Ok(()) => println!("ok {id} {}", release.version),
                Err(e) => problems.push(format!("{id} {}: {e}", release.version)),
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_and_signs_an_add_on_that_stillpost_accepts() {
        let dir = std::env::temp_dir().join(format!("stillpost-pack-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("addon/assets")).unwrap();
        let key = keygen(&dir.join("author.key"), false).unwrap();
        let manifest = format!(
            "id = \"org.example.notes\"\nversion = \"1.0.0\"\nkey = \"{key}\"\n\
             provides = [\"notes.view\"]\nlanguages = [\"en\"]\n\
             [contributes.rail]\nicon = \"notes.svg\"\ntitle = \"Notes\"\n"
        );
        for (name, content) in [
            ("addon.toml", manifest.as_bytes()),
            ("index.html", b"<p>notes"),
            ("notes.svg", b"<svg/>"),
            ("assets/app.js", b"1"),
        ] {
            std::fs::write(dir.join("addon").join(name), content).unwrap();
        }

        let (_, bytes) = pack(&dir.join("addon"), Some(&dir.join("author.key"))).unwrap();
        let unsigned = pack(&dir.join("addon"), None);
        let other = keygen(&dir.join("other.key"), false).unwrap();
        let wrong_key = pack(&dir.join("addon"), Some(&dir.join("other.key")));

        let package = Package::read(&bytes).unwrap();
        assert!(package.signed);
        assert!(package.files.contains_key("assets/app.js"));
        assert!(unsigned.unwrap_err().contains("--key"));
        assert!(wrong_key.unwrap_err().contains(&other));
        assert!(
            keygen(&dir.join("author.key"), false).is_err(),
            "never overwrites a key"
        );

        let file = dir.join("notes.zip");
        std::fs::write(&file, &bytes).unwrap();
        let entry = release(&file, "https://example.com/notes-1.0.0.zip".into()).unwrap();
        let index = format!(
            r#"{{"addons": [{{"id": "org.example.notes", "name": "Notes", "description": "",
               "key": "{key}", "source": "https://example.com", "versions": [{entry}]}}]}}"#
        );
        let index = Index::parse(&index).unwrap();
        assert!(
            index
                .check("org.example.notes", &"1.0.0".parse().unwrap(), &bytes)
                .is_ok()
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn refuses_what_would_only_fail_once_installed() {
        let dir = std::env::temp_dir().join(format!("stillpost-lint-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let provider = "id = \"org.example.p\"\nversion = \"1.0.0\"\nprovides = [\"tasks.store\"]\n\
                        [contributes.account]\ndiscovery = [\"domains\"]\ndomains = [\"p.example\"]\n\
                        server = \"https://p.example\"\nsign-in = [\"password\"]\n";
        std::fs::write(dir.join("addon.toml"), provider).unwrap();
        std::fs::write(dir.join("component.wasm"), b"\0asm\x01\0\0\0").unwrap();
        assert!(
            pack(&dir, None)
                .unwrap_err()
                .contains("not a WebAssembly component")
        );
        std::fs::write(dir.join("component.wasm"), b"\0asm\x0d\0\x01\0").unwrap();
        assert!(pack(&dir, None).is_ok());

        let view = "id = \"org.example.v\"\nversion = \"1.0.0\"\nprovides = [\"v.view\"]\n\
                    network = [\"api.example.com\"]\nlanguages = [\"en\"]\n\
                    [contributes.rail]\nicon = \"v.svg\"\ntitle = \"V\"\n";
        std::fs::remove_file(dir.join("component.wasm")).unwrap();
        std::fs::write(dir.join("addon.toml"), view).unwrap();
        std::fs::write(dir.join("index.html"), b"<p>v").unwrap();
        std::fs::write(dir.join("v.svg"), b"<svg/>").unwrap();
        assert!(
            pack(&dir, None)
                .unwrap_err()
                .contains("network is for providers")
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
