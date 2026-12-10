//! The add-ons' views, built in or installed from packages: their manifests, and the
//! `stillpost-addon:` scheme that serves their files to sandboxed iframes, each under its
//! own CSP.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};

use serde::Serialize;
use stillpost_addon::{Manifest, Package};
use stillpost_core::ErrorInfo;
use tauri::http::{Request, Response, StatusCode, header};

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/addons.rs"));
}

pub const SCHEME: &str = "stillpost-addon";

/// How the webview spells the scheme's origin: Windows and Android serve custom
/// schemes over `http://<scheme>.localhost`.
#[cfg(any(windows, target_os = "android"))]
const ORIGIN: &str = "http://stillpost-addon.localhost";
#[cfg(not(any(windows, target_os = "android")))]
const ORIGIN: &str = "stillpost-addon://localhost";

/// The shell's own origins, in development and in the built app, which may embed views.
const SHELL: &str = "http://localhost:1420 tauri://localhost http://tauri.localhost";

#[derive(Debug, Clone, Serialize)]
pub struct AddonView {
    id: String,
    version: String,
    title: String,
    /// The rail icon's URL; every add-on with a view has one.
    icon: Option<String>,
    slot: Option<String>,
    url: String,
    permissions: Vec<&'static str>,
    languages: Vec<String>,
    actions: Vec<stillpost_addon::ActionEntry>,
}

/// What a package asks for, shown before it is installed.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddonSummary {
    id: String,
    version: String,
    title: String,
    provides: Vec<String>,
    permissions: Vec<&'static str>,
    network: Vec<String>,
    actions: Vec<String>,
    /// Whether it sets up accounts, which then reach their servers through it.
    signs_in: bool,
    /// The installed version this package would replace.
    installed: Option<String>,
    /// What it asks for beyond the installed version; all of it for a new add-on.
    new_permissions: Vec<&'static str>,
    new_network: Vec<String>,
    /// Whether its author's signature verified; unsigned packages install after a warning.
    signed: bool,
    /// The author's key, shortened for the dialog.
    key: Option<String>,
    /// An update whose key differs from the installed version's, which is asked like a new
    /// add-on.
    key_changed: bool,
}

/// An add-on in the settings' list.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledAddon {
    id: String,
    version: String,
    title: String,
    built_in: bool,
    /// Its author's key was revoked in the registry since it was installed.
    revoked: bool,
}

struct Entry {
    manifest: Manifest,
    /// An installed package's files; built-in add-ons are served from the embedded ones.
    files: Option<Arc<BTreeMap<String, Vec<u8>>>>,
}

/// IDs under this prefix belong to the add-ons that come with Stillpost.
const RESERVED: &str = "stillpost.";

pub struct Addons {
    entries: RwLock<Vec<Entry>>,
    /// Where installed packages are kept, one `<id>.zip` each.
    dir: Option<PathBuf>,
    /// Author keys the registry revoked, as last seen, kept in `<dir>/revoked-keys.json`.
    revoked: RwLock<Vec<String>>,
}

const REVOKED_FILE: &str = "revoked-keys.json";

fn invalid_package(detail: impl std::fmt::Display) -> ErrorInfo {
    let detail = detail.to_string();
    ErrorInfo::new(
        "invalid-package",
        format!("this is not a Stillpost add-on package: {detail}"),
        &[("detail", &detail)],
    )
}

fn file_error(detail: impl std::fmt::Display) -> ErrorInfo {
    let detail = detail.to_string();
    ErrorInfo::new(
        "addon-files",
        format!("the add-on's files could not be changed: {detail}"),
        &[("detail", &detail)],
    )
}

fn title(m: &Manifest) -> String {
    m.contributes
        .rail
        .as_ref()
        .map_or_else(|| m.id.as_str().to_owned(), |rail| rail.title.clone())
}

impl Addons {
    pub fn built_in() -> Result<Self, stillpost_addon::Error> {
        let entries = embedded::FILES
            .iter()
            .filter(|(path, _)| path.ends_with("/addon.toml"))
            .map(|(_, bytes)| {
                Manifest::parse(&String::from_utf8_lossy(bytes)).map(|manifest| Entry {
                    manifest,
                    files: None,
                })
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            entries: RwLock::new(entries),
            dir: None,
            revoked: RwLock::default(),
        })
    }

    /// Adds the packages kept in `dir` and returns them, so their providers can be loaded.
    /// A package that no longer reads is skipped, with a message.
    pub fn with_installed(mut self, dir: &Path) -> (Self, Vec<Package>) {
        let mut packages = Vec::new();
        let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
        for path in files
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| e == "zip"))
        {
            match std::fs::read(&path)
                .map_err(|e| e.to_string())
                .and_then(|bytes| Package::read(&bytes).map_err(|e| e.to_string()))
            {
                Ok(package) => packages.push(package),
                Err(e) => eprintln!("skipping the add-on package {}: {e}", path.display()),
            }
        }
        let entries = self
            .entries
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        entries.extend(packages.iter().map(|p| Entry {
            manifest: p.manifest.clone(),
            files: Some(Arc::new(p.files.clone())),
        }));
        self.dir = Some(dir.to_owned());
        let revoked = std::fs::read(dir.join(REVOKED_FILE)).unwrap_or_default();
        *self
            .revoked
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner) =
            serde_json::from_slice(&revoked).unwrap_or_default();
        (self, packages)
    }

    fn entries(&self) -> std::sync::RwLockReadGuard<'_, Vec<Entry>> {
        self.entries.read().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn manifest(&self, id: &str) -> Option<Manifest> {
        self.entries()
            .iter()
            .find(|e| e.manifest.id.as_str() == id)
            .map(|e| e.manifest.clone())
    }

    /// Reads a package and says what it asks for, compared with the installed version.
    pub fn inspect(&self, bytes: &[u8]) -> Result<(Package, AddonSummary), ErrorInfo> {
        let package = Package::read(bytes).map_err(invalid_package)?;
        let m = &package.manifest;
        if m.id.as_str().starts_with(RESERVED) {
            return Err(invalid_package(format!(
                "IDs starting with {RESERVED} are kept for the add-ons that come with Stillpost"
            )));
        }
        if m.key.as_ref().is_some_and(|k| self.is_revoked(k)) {
            return Err(invalid_package("its author's key was revoked"));
        }
        let installed = self.manifest(m.id.as_str());
        let permissions: Vec<_> = m.permissions.iter().map(|p| p.as_str()).collect();
        let network: Vec<_> = m.network.iter().map(|h| h.as_str().to_owned()).collect();
        let summary = AddonSummary {
            id: m.id.as_str().to_owned(),
            version: m.version.to_string(),
            title: title(m),
            provides: m.provides.iter().map(|c| c.as_str().to_owned()).collect(),
            actions: m
                .contributes
                .actions
                .iter()
                .map(|a| a.title.clone())
                .collect(),
            signs_in: m.contributes.account.is_some(),
            installed: installed.as_ref().map(|i| i.version.to_string()),
            new_permissions: permissions
                .iter()
                .copied()
                .filter(|p| {
                    !installed
                        .as_ref()
                        .is_some_and(|i| i.permissions.iter().any(|q| q.as_str() == *p))
                })
                .collect(),
            new_network: network
                .iter()
                .filter(|h| {
                    !installed
                        .as_ref()
                        .is_some_and(|i| i.network.iter().any(|g| g.as_str() == *h))
                })
                .cloned()
                .collect(),
            permissions,
            network,
            signed: package.signed,
            key: m
                .key
                .as_ref()
                .map(|k| format!("{}…{}", &k[..6], &k[k.len() - 6..])),
            key_changed: installed.as_ref().is_some_and(|i| i.key != m.key),
        };
        Ok((package, summary))
    }

    /// Keeps the package and serves its view, replacing an installed version.
    pub fn install(&self, package: &Package, bytes: &[u8]) -> Result<(), ErrorInfo> {
        let dir = self
            .dir
            .as_ref()
            .ok_or_else(|| file_error("no add-on folder"))?;
        let id = package.manifest.id.as_str();
        std::fs::create_dir_all(dir).map_err(file_error)?;
        let file = dir.join(format!("{id}.zip"));
        let partial = dir.join(format!("{id}.zip.partial"));
        std::fs::write(&partial, bytes).map_err(file_error)?;
        std::fs::rename(&partial, &file).map_err(file_error)?;
        let mut entries = self.entries.write().unwrap_or_else(PoisonError::into_inner);
        entries.retain(|e| e.manifest.id.as_str() != id);
        entries.push(Entry {
            manifest: package.manifest.clone(),
            files: Some(Arc::new(package.files.clone())),
        });
        Ok(())
    }

    fn is_revoked(&self, key: &str) -> bool {
        self.revoked
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(|k| k == key)
    }

    /// Remembers the registry's revoked keys, so they are refused offline too.
    pub fn set_revoked(&self, keys: Vec<String>) -> Result<(), ErrorInfo> {
        if let Some(dir) = &self.dir {
            std::fs::create_dir_all(dir).map_err(file_error)?;
            let json = serde_json::to_vec(&keys).map_err(file_error)?;
            std::fs::write(dir.join(REVOKED_FILE), json).map_err(file_error)?;
        }
        *self.revoked.write().unwrap_or_else(PoisonError::into_inner) = keys;
        Ok(())
    }

    /// Whether `id` comes with Stillpost.
    pub fn is_built_in(id: &str) -> bool {
        id.starts_with(RESERVED)
    }

    /// Deletes an installed package; the core forgets its provider, database and settings.
    pub fn uninstall(&self, id: &str) -> Result<(), ErrorInfo> {
        if let Some(dir) = &self.dir {
            match std::fs::remove_file(dir.join(format!("{id}.zip"))) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(file_error(e)),
                _ => {}
            }
        }
        self.entries
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|e| e.manifest.id.as_str() != id || e.files.is_none());
        Ok(())
    }

    /// Every add-on with a view, and every installed one.
    pub fn installed(&self) -> Vec<InstalledAddon> {
        self.entries()
            .iter()
            .map(|e| InstalledAddon {
                id: e.manifest.id.as_str().to_owned(),
                version: e.manifest.version.to_string(),
                title: title(&e.manifest),
                built_in: e.files.is_none(),
                revoked: e.manifest.key.as_ref().is_some_and(|k| self.is_revoked(k)),
            })
            .collect()
    }

    pub fn views(&self) -> Vec<AddonView> {
        self.entries()
            .iter()
            .map(|e| &e.manifest)
            .filter(|m| {
                m.provides
                    .iter()
                    .any(|c| c.as_str().ends_with(".view") || c.as_str() == "theme")
            })
            .map(|m| AddonView {
                id: m.id.as_str().to_owned(),
                version: m.version.to_string(),
                title: title(m),
                icon: m
                    .contributes
                    .rail
                    .as_ref()
                    .map(|rail| format!("{ORIGIN}/{}/{}", m.id.as_str(), rail.icon)),
                slot: m
                    .provides
                    .iter()
                    .find(|c| c.as_str().ends_with(".view") || c.as_str() == "theme")
                    .map(|c| c.as_str().to_owned()),
                url: format!("{ORIGIN}/{}/index.html", m.id.as_str()),
                permissions: m.permissions.iter().map(|p| p.as_str()).collect(),
                languages: m.languages.iter().map(|l| l.as_str().to_owned()).collect(),
                actions: m.contributes.actions.clone(),
            })
            .collect()
    }
}

/// Serves `/<add-on id>/<file>` from the embedded add-ons and the installed packages. HTML
/// gets a CSP that allows only the add-on's own files, no network, and embedding only by
/// the shell.
pub fn serve(addons: &Addons, request: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let path = request.uri().path().trim_start_matches('/');
    let (addon, file) = path.split_once('/').unwrap_or((path, ""));
    let embedded = embedded::FILES
        .iter()
        .find(|(served, _)| *served == path)
        .map(|(_, bytes)| Cow::Borrowed(*bytes));
    let installed = || {
        let entries = addons.entries();
        let files = entries
            .iter()
            .find(|e| e.manifest.id.as_str() == addon)?
            .files
            .as_ref()?;
        files.get(file).map(|bytes| Cow::Owned(bytes.clone()))
    };
    let Some(bytes) = embedded.or_else(installed) else {
        return Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Cow::Borrowed(&[][..]))
            .expect("a static response");
    };
    let mut response = Response::builder()
        .header(header::CONTENT_TYPE, media_type(path))
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        // A sandboxed view has an opaque origin, so even its own module scripts load cross-origin.
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*");
    if path.ends_with(".html") {
        response = response.header(header::CONTENT_SECURITY_POLICY, csp(addon));
    }
    response.body(bytes).expect("a static response")
}

fn csp(addon: &str) -> String {
    let own = format!("{ORIGIN}/{addon}/");
    let messages = stillpost_core::render::message_origin();
    format!(
        "default-src 'none'; script-src {own}; style-src {own}; img-src {own} data:; \
         font-src {own}; connect-src 'none'; frame-src {messages}; base-uri 'none'; \
         form-action 'none'; frame-ancestors {SHELL}"
    )
}

fn media_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, ext)| ext) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("woff2") => "font/woff2",
        Some("json") => "application/json",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(path: &str) -> Response<Cow<'static, [u8]>> {
        serve(
            &Addons::built_in().unwrap(),
            Request::builder()
                .uri(format!("{ORIGIN}{path}"))
                .body(Vec::new())
                .unwrap(),
        )
    }

    #[test]
    fn lists_the_built_in_mail_view() {
        let views = Addons::built_in().unwrap().views();
        let mail = views
            .iter()
            .find(|v| v.slot.as_deref() == Some("mail.view"))
            .unwrap();

        assert_eq!(mail.url, format!("{ORIGIN}/{}/index.html", mail.id));
        assert!(mail.permissions.contains(&"mail:read"));
    }

    #[test]
    fn serves_every_built_in_view_its_rail_icon() {
        for view in Addons::built_in().unwrap().views() {
            let icon = view.icon.unwrap();

            assert_eq!(
                get(icon.trim_start_matches(ORIGIN)).status(),
                StatusCode::OK,
                "{icon}"
            );
        }
    }

    #[test]
    fn serves_an_add_on_page_under_a_policy_of_its_own() {
        let response = get("/stillpost.mail-classic/index.html");
        let csp = response.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        assert!(csp.contains(&format!("script-src {ORIGIN}/stillpost.mail-classic/;")));
        assert!(csp.contains("connect-src 'none'"));
    }

    #[test]
    fn lets_the_sandboxed_page_load_its_own_module_scripts() {
        let page = String::from_utf8(get("/stillpost.mail-classic/index.html").into_body().into())
            .unwrap();
        let script = page
            .split("src=\"./")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();

        let response = get(&format!("/stillpost.mail-classic/{script}"));

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
    }

    fn package(version: &str, permissions: &str) -> Vec<u8> {
        package_of("org.example.notes", version, permissions)
    }

    fn package_of(id: &str, version: &str, permissions: &str) -> Vec<u8> {
        signed_package(id, version, permissions, None, b"<p>notes")
    }

    /// A view package, signed by `author` when given, with `index` as its page after
    /// signing (anything but `<p>notes` makes it a tampered package).
    fn signed_package(
        id: &str,
        version: &str,
        permissions: &str,
        author: Option<&minisign::KeyPair>,
        index: &[u8],
    ) -> Vec<u8> {
        use std::io::Write;
        let key = author.map_or_else(String::new, |a| format!("key = \"{}\"\n", a.pk.to_base64()));
        let manifest = format!(
            "id = \"{id}\"\nversion = \"{version}\"\n{key}provides = [\"notes.view\"]\n\
             permissions = {permissions}\nlanguages = [\"en\"]\n\
             [contributes.rail]\nicon = \"notes.svg\"\ntitle = \"Notes\"\n"
        );
        let mut files: BTreeMap<String, Vec<u8>> = [
            ("addon.toml", manifest.into_bytes()),
            ("index.html", b"<p>notes".to_vec()),
            ("notes.svg", b"<svg/>".to_vec()),
        ]
        .into_iter()
        .map(|(p, b)| (p.to_owned(), b))
        .collect();
        if let Some(author) = author {
            let content = std::io::Cursor::new(stillpost_addon::signed_content(&files));
            let signature = minisign::sign(None, &author.sk, content, None, None).unwrap();
            files.insert(
                stillpost_addon::SIGNATURE.to_owned(),
                signature.into_string().into_bytes(),
            );
        }
        files.insert("index.html".to_owned(), index.to_vec());
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, content) in &files {
            writer
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(content).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn author() -> minisign::KeyPair {
        minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519).unwrap()
    }

    /// The steps of a manual check, as the settings dialog takes them: what each package
    /// shows before installing, and what is refused.
    #[test]
    fn signed_updates_keep_their_key_and_tampered_packages_are_refused() {
        let dir = std::env::temp_dir().join(format!("stillpost-signed-{}", std::process::id()));
        let (addons, _) = Addons::built_in().unwrap().with_installed(&dir);
        let (first, second) = (author(), author());
        let id = "org.example.notes";
        let v1 = signed_package(id, "1.0.0", "[]", Some(&first), b"<p>notes");

        let (package, new) = addons.inspect(&v1).unwrap();
        addons.install(&package, &v1).unwrap();
        let (_, same) = addons.inspect(&v1).unwrap();
        let (_, other_key) = addons
            .inspect(&signed_package(
                id,
                "1.1.0",
                "[]",
                Some(&second),
                b"<p>notes",
            ))
            .unwrap();
        let (_, unsigned) = addons.inspect(&package_of(id, "1.1.0", "[]")).unwrap();
        let tampered = addons.inspect(&signed_package(id, "1.1.0", "[]", Some(&first), b"<p>evil"));

        assert!(new.signed && new.installed.is_none() && !new.key_changed);
        assert!(new.key.as_deref().is_some_and(|k| k.contains('…')));
        assert!(same.signed && !same.key_changed && same.new_permissions.is_empty());
        assert!(other_key.signed && other_key.key_changed);
        assert!(!unsigned.signed && unsigned.key_changed);
        let refused = tampered.unwrap_err();
        assert_eq!(refused.code, "invalid-package");
        assert!(refused.message.contains("signature"), "{}", refused.message);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn installs_serves_updates_and_uninstalls_a_view_package() {
        let dir = std::env::temp_dir().join(format!("stillpost-packages-{}", std::process::id()));
        let (addons, loaded) = Addons::built_in().unwrap().with_installed(&dir);
        let first = package("1.0.0", r#"["mail:read"]"#);
        let page = |addons: &Addons| {
            let request = Request::builder()
                .uri(format!("{ORIGIN}/org.example.notes/index.html"))
                .body(Vec::new())
                .unwrap();
            serve(addons, request).status()
        };

        let (package_1, summary) = addons.inspect(&first).unwrap();
        addons.install(&package_1, &first).unwrap();
        let (_, update) = addons
            .inspect(&package("1.1.0", r#"["mail:read", "mail:send"]"#))
            .unwrap();
        let (reloaded, again) = Addons::built_in().unwrap().with_installed(&dir);

        assert!(loaded.is_empty());
        assert_eq!(summary.new_permissions, ["mail:read"]);
        assert_eq!(update.installed.as_deref(), Some("1.0.0"));
        assert_eq!(update.new_permissions, ["mail:send"]);
        assert_eq!(page(&addons), StatusCode::OK);
        assert!(addons.views().iter().any(|v| v.id == "org.example.notes"));
        assert_eq!(again.len(), 1);
        assert_eq!(page(&reloaded), StatusCode::OK);

        addons.uninstall("org.example.notes").unwrap();

        assert_eq!(page(&addons), StatusCode::NOT_FOUND);
        assert!(!dir.join("org.example.notes.zip").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn keeps_the_built_in_ids_to_itself() {
        let refused =
            Addons::built_in()
                .unwrap()
                .inspect(&package_of("stillpost.notes", "1.0.0", "[]"));

        assert!(matches!(refused, Err(e) if e.code == "invalid-package"));
        assert!(Addons::is_built_in("stillpost.mail-classic"));
    }

    #[test]
    fn serves_nothing_outside_the_embedded_files() {
        for path in [
            "/stillpost.mail-classic/../../Cargo.toml",
            "/stillpost.mail-classic/missing.js",
            "/",
        ] {
            assert_eq!(get(path).status(), StatusCode::NOT_FOUND, "{path}");
        }
    }
}
