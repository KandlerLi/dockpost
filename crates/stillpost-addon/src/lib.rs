//! The add-on manifest (`addon.toml`): what an add-on is, which contracts it
//! provides and requires, and which permissions it asks for.

use std::collections::BTreeMap;
use std::fmt;

mod package;
mod registry;
pub use package::{COMPONENT, MAX_PACKAGE, Package, PackageError, SIGNATURE, signed_content};
pub use registry::{Index, Listing, RegistryError, Release, hex};

use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub id: AddonId,
    pub version: Version,
    #[serde(default)]
    pub provides: Vec<Capability>,
    #[serde(default)]
    pub requires: Vec<Requirement>,
    #[serde(default)]
    pub permissions: Vec<Permission>,
    #[serde(default)]
    pub network: Vec<Host>,
    /// The languages its strings come in; English is required for any add-on with a view.
    #[serde(default)]
    pub languages: Vec<Language>,
    #[serde(default)]
    pub contributes: Contributes,
    /// The author's Ed25519 public key in minisign's format, which signs the package.
    #[serde(default)]
    pub key: Option<String>,
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self, Error> {
        let manifest: Self = toml::from_str(text)?;
        if let Some(key) = &manifest.key
            && minisign_verify::PublicKey::from_base64(key).is_err()
        {
            return Err(Error::InvalidKey(key.clone()));
        }
        let provides_view = manifest
            .provides
            .iter()
            .any(|c| c.as_str().ends_with(".view"));
        let has_view = provides_view || manifest.contributes.rail.is_some();
        let english = manifest.languages.iter().any(|l| l.as_str() == "en");
        if (has_view || !manifest.languages.is_empty()) && !english {
            return Err(Error::NoEnglish);
        }
        match &manifest.contributes.rail {
            None if provides_view => return Err(Error::NoRail),
            Some(rail) if !is_icon_path(&rail.icon) => {
                return Err(Error::InvalidIcon(rail.icon.clone()));
            }
            _ => {}
        }
        if let Some(account) = &manifest.contributes.account {
            if account.sign_in.is_empty() {
                return Err(Error::NoSignIn);
            }
            let by_domain = account.discovery.contains(&Discovery::Domains);
            if by_domain && (account.domains.is_empty() || account.server.is_none()) {
                return Err(Error::IncompleteDomains);
            }
        }
        for requirement in &manifest.requires {
            let name = requirement.capability.as_str();
            match CONTRACTS.iter().find(|(contract, _)| *contract == name) {
                Some((_, version)) if requirement.version.matches(&contract_version(version)) => {}
                Some((_, version)) => {
                    return Err(Error::Unsupported(
                        format!("{name} {version}"),
                        requirement.to_string(),
                    ));
                }
                None => return Err(Error::UnknownContract(name.to_owned())),
            }
        }
        let actions = &manifest.contributes.actions;
        let twice = actions
            .iter()
            .enumerate()
            .find(|(i, a)| actions[..*i].iter().any(|b| b.id == a.id));
        if let Some((_, action)) = twice {
            return Err(Error::DuplicateAction(action.id.clone()));
        }
        Ok(manifest)
    }

    /// Whether the add-on has strings in `language`.
    pub fn speaks(&self, language: &str) -> bool {
        self.languages.iter().any(|l| l.as_str() == language)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Toml(#[from] toml::de::Error),
    #[error("an add-on with a view must list English (\"en\") in its languages")]
    NoEnglish,
    #[error("an account contribution must name at least one sign-in flow")]
    NoSignIn,
    #[error("discovery by domains needs `domains` and the `server` that serves them")]
    IncompleteDomains,
    #[error("two actions share the ID {0}")]
    DuplicateAction(String),
    #[error("not a minisign Ed25519 public key: {0:?}")]
    InvalidKey(String),
    #[error("an add-on with a view needs [contributes.rail] with its icon and title")]
    NoRail,
    #[error("the icon must be an .svg or .png file inside the add-on: {0:?}")]
    InvalidIcon(String),
    #[error("this Stillpost offers {0}, but the add-on requires {1}")]
    Unsupported(String, String),
    #[error("Stillpost offers no contract named {0}")]
    UnknownContract(String),
}

/// The contracts this Stillpost serves to add-ons, and their versions; see docs/addons/versioning.md.
pub const CONTRACTS: &[(&str, &str)] = &[
    ("mail.store", "1.0.0"),
    ("calendar.store", "1.0.0"),
    ("tasks.store", "1.0.0"),
];

fn contract_version(version: &str) -> Version {
    version.parse().expect("CONTRACTS holds valid versions")
}

/// A file inside the add-on, as a package path: relative, without `..`, an image.
fn is_icon_path(path: &str) -> bool {
    (path.ends_with(".svg") || path.ends_with(".png"))
        && !path.starts_with('/')
        && !path.contains(['\\', ':'])
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

/// A language tag such as `en`, `de` or `pt-BR` (BCP 47, as `Intl` reads it).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct Language(String);

impl TryFrom<String> for Language {
    type Error = InvalidValue;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let mut parts = value.split('-');
        let primary = parts.next().unwrap_or_default();
        let valid = (2..=3).contains(&primary.len())
            && primary.bytes().all(|b| b.is_ascii_lowercase())
            && parts.all(|p| {
                (2..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric())
            });
        if valid {
            Ok(Self(value))
        } else {
            Err(invalid("language", &value))
        }
    }
}

impl Language {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidValue {
    kind: &'static str,
    value: String,
}

impl fmt::Display for InvalidValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid {}: {:?}", self.kind, self.value)
    }
}

impl std::error::Error for InvalidValue {}

fn invalid(kind: &'static str, value: &str) -> InvalidValue {
    InvalidValue {
        kind,
        value: value.to_owned(),
    }
}

fn is_label(label: &str, max_len: usize) -> bool {
    !label.is_empty()
        && label.len() <= max_len
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Reverse-DNS add-on id, such as `org.example.inbox-zero`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(try_from = "String")]
pub struct AddonId(String);

impl TryFrom<String> for AddonId {
    type Error = InvalidValue;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let labels: Vec<&str> = value.split('.').collect();
        if value.len() <= 128 && labels.len() >= 2 && labels.iter().all(|l| is_label(l, 63)) {
            Ok(Self(value))
        } else {
            Err(invalid("add-on id", &value))
        }
    }
}

impl AddonId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A contract or slot name, such as `mail.store` or `theme`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct Capability(String);

impl TryFrom<String> for Capability {
    type Error = InvalidValue;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let valid = value
            .split('.')
            .all(|l| is_label(l, 63) && l.starts_with(|c: char| c.is_ascii_lowercase()));
        if valid {
            Ok(Self(value))
        } else {
            Err(invalid("capability", &value))
        }
    }
}

impl Capability {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A required contract with a semver range, written `mail.store ^1`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Requirement {
    pub capability: Capability,
    pub version: VersionReq,
}

impl fmt::Display for Requirement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.capability.as_str(), self.version)
    }
}

impl TryFrom<String> for Requirement {
    type Error = InvalidValue;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let (name, range) = value
            .trim()
            .split_once(char::is_whitespace)
            .ok_or_else(|| invalid("requirement", &value))?;
        Ok(Self {
            capability: Capability::try_from(name.to_owned())?,
            version: range
                .trim()
                .parse()
                .map_err(|_| invalid("requirement", &value))?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
pub enum Permission {
    #[serde(rename = "mail:read")]
    MailRead,
    #[serde(rename = "mail:write")]
    MailWrite,
    #[serde(rename = "mail:send")]
    MailSend,
    #[serde(rename = "calendar:read")]
    CalendarRead,
    #[serde(rename = "calendar:write")]
    CalendarWrite,
    #[serde(rename = "tasks:read")]
    TasksRead,
    #[serde(rename = "tasks:write")]
    TasksWrite,
}

impl Permission {
    /// The name used in manifests, such as `mail:read`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MailRead => "mail:read",
            Self::MailWrite => "mail:write",
            Self::MailSend => "mail:send",
            Self::CalendarRead => "calendar:read",
            Self::CalendarWrite => "calendar:write",
            Self::TasksRead => "tasks:read",
            Self::TasksWrite => "tasks:write",
        }
    }
}

/// A host the add-on may reach through the core: a plain hostname, no scheme, port or wildcard.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(try_from = "String")]
pub struct Host(String);

impl TryFrom<String> for Host {
    type Error = InvalidValue;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let labels: Vec<&str> = value.split('.').collect();
        if value.len() <= 253 && labels.len() >= 2 && labels.iter().all(|l| is_label(l, 63)) {
            Ok(Self(value))
        } else {
            Err(invalid("host", &value))
        }
    }
}

impl Host {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contributes {
    pub rail: Option<RailEntry>,
    /// How its accounts are set up; only providers contribute one.
    pub account: Option<AccountEntry>,
    /// What the add-on does for others when they hand it data.
    #[serde(default)]
    pub actions: Vec<ActionEntry>,
}

/// An action another add-on can invoke with data; the shell then shows this add-on to
/// finish it, so nothing is saved unseen.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ActionEntry {
    pub id: String,
    pub title: String,
    /// `title` in other languages, such as `de`.
    #[serde(default)]
    pub titles: BTreeMap<String, String>,
    pub accepts: DataKind,
}

/// The kinds of data actions take.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DataKind {
    /// An email the caller can read: its account, ID, subject, senders, date and preview.
    Email,
}

/// Where the core looks for a provider's server behind an address, and the sign-in flows
/// it may run for it. The core asks for the fields each flow needs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct AccountEntry {
    #[serde(default)]
    pub discovery: Vec<Discovery>,
    pub sign_in: Vec<SignIn>,
    /// The address domains `domains` discovery recognises, such as `outlook.com`.
    #[serde(default)]
    pub domains: Vec<String>,
    /// The server that serves the addresses at `domains`.
    pub server: Option<String>,
    /// The identity provider for browser sign-in, for servers that do not publish one.
    pub oauth: Option<OAuthEntry>,
}

/// A fixed OAuth identity provider and the client registered there for Stillpost.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct OAuthEntry {
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub client_id: String,
    #[serde(default)]
    pub scopes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Discovery {
    /// A JMAP session at `/.well-known/jmap` on the address's domain or its mail host.
    Jmap,
    /// The address's domain is one of the entry's `domains`, served at its `server`.
    Domains,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SignIn {
    /// OAuth in the system browser.
    Browser,
    /// A username and an (app) password.
    Password,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RailEntry {
    pub icon: String,
    pub title: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = r#"
id          = "org.example.inbox-zero"
version     = "0.3.0"
provides    = ["mail.view"]
requires    = ["mail.store ^1"]
permissions = ["mail:read", "mail:write"]
network     = []
languages   = ["en", "de"]

[contributes]
rail = { icon = "inbox.svg", title = "Inbox Zero" }
"#;

    #[test]
    fn parses_the_documented_example() {
        let m = Manifest::parse(EXAMPLE).unwrap();
        assert_eq!(m.id.as_str(), "org.example.inbox-zero");
        assert_eq!(m.version, Version::new(0, 3, 0));
        assert_eq!(m.provides[0].as_str(), "mail.view");
        assert_eq!(m.requires[0].capability.as_str(), "mail.store");
        assert_eq!(m.permissions, [Permission::MailRead, Permission::MailWrite]);
        assert!(m.network.is_empty());
        assert_eq!(m.contributes.rail.unwrap().title, "Inbox Zero");
    }

    #[test]
    fn a_view_offers_actions_with_translated_titles_and_unique_ids() {
        let view = "id = \"org.example.t\"\nversion = \"1.0.0\"\nprovides = [\"tasks.view\"]\n\
                    languages = [\"en\", \"de\"]\n\
                    [contributes.rail]\nicon = \"t.svg\"\ntitle = \"T\"\n\
                    [[contributes.actions]]\nid = \"create-task\"\ntitle = \"Create task\"\n\
                    titles = { de = \"Aufgabe anlegen\" }\naccepts = \"email\"\n";

        let m = Manifest::parse(view).unwrap();
        let twice = format!(
            "{view}[[contributes.actions]]\nid = \"create-task\"\ntitle = \"Again\"\naccepts = \"email\"\n"
        );

        assert_eq!(m.contributes.actions[0].accepts, DataKind::Email);
        assert_eq!(m.contributes.actions[0].titles["de"], "Aufgabe anlegen");
        assert!(
            matches!(Manifest::parse(&twice), Err(Error::DuplicateAction(id)) if id == "create-task")
        );
    }

    #[test]
    fn a_provider_says_how_its_accounts_are_set_up() {
        let provider = "id = \"org.example.p\"\nversion = \"1.0.0\"\nprovides = [\"mail.store\"]\n\
                        [contributes.account]\ndiscovery = [\"jmap\"]\n";

        let m = Manifest::parse(&format!("{provider}sign-in = [\"password\"]")).unwrap();
        let account = m.contributes.account.unwrap();
        assert_eq!(account.discovery, [Discovery::Jmap]);
        assert_eq!(account.sign_in, [SignIn::Password]);
        assert!(matches!(
            Manifest::parse(&format!("{provider}sign-in = []")),
            Err(Error::NoSignIn)
        ));
        assert!(Manifest::parse(&format!("{provider}sign-in = [\"smoke-signal\"]")).is_err());
    }

    #[test]
    fn discovery_by_domains_names_the_domains_and_their_server() {
        let provider = "id = \"org.example.p\"\nversion = \"1.0.0\"\nprovides = [\"mail.store\"]\n\
                        [contributes.account]\ndiscovery = [\"domains\"]\nsign-in = [\"browser\"]\n";

        let m = Manifest::parse(&format!(
            "{provider}domains = [\"example.com\"]\nserver = \"https://api.example.com/v1\"\n\
             [contributes.account.oauth]\nauthorization-endpoint = \"https://id.example.com/auth\"\n\
             token-endpoint = \"https://id.example.com/token\"\nclient-id = \"stillpost\"\n\
             scopes = [\"mail\"]"
        ))
        .unwrap();
        let account = m.contributes.account.unwrap();
        assert_eq!(account.domains, ["example.com"]);
        assert_eq!(account.oauth.unwrap().client_id, "stillpost");
        assert!(matches!(
            Manifest::parse(&format!("{provider}domains = [\"example.com\"]")),
            Err(Error::IncompleteDomains)
        ));
    }

    #[test]
    fn an_add_on_with_a_view_must_speak_english() {
        let view = |languages: &str| {
            format!(
                "id = \"org.example.v\"\nversion = \"1.0.0\"\nprovides = [\"mail.view\"]\n\
                 {languages}\n[contributes.rail]\nicon = \"v.svg\"\ntitle = \"V\""
            )
        };

        assert!(matches!(Manifest::parse(&view("")), Err(Error::NoEnglish)));
        assert!(matches!(
            Manifest::parse(&view("languages = [\"de\"]")),
            Err(Error::NoEnglish)
        ));
        let m = Manifest::parse(&view("languages = [\"en\", \"pt-BR\"]")).unwrap();
        assert!(m.speaks("pt-BR") && !m.speaks("de"));
        assert!(Manifest::parse(&view("languages = [\"en\", \"English\"]")).is_err());
    }

    #[test]
    fn a_view_needs_an_icon_inside_it_for_the_rail() {
        let view = "id = \"org.example.v\"\nversion = \"1.0.0\"\nprovides = [\"mail.view\"]\n\
                    languages = [\"en\"]\n";
        let with_icon =
            |icon: &str| format!("{view}[contributes.rail]\nicon = \"{icon}\"\ntitle = \"V\"");

        assert!(matches!(Manifest::parse(view), Err(Error::NoRail)));
        assert!(Manifest::parse(&with_icon("icons/v.svg")).is_ok());
        for icon in [
            "../v.svg",
            "/v.svg",
            "https://example.com/v.svg",
            "v.gif",
            "a//v.png",
        ] {
            assert!(
                matches!(
                    Manifest::parse(&with_icon(icon)),
                    Err(Error::InvalidIcon(_))
                ),
                "{icon}"
            );
        }
    }

    #[test]
    fn minimal_manifest_defaults_everything_else() {
        let m = Manifest::parse("id = \"org.example.min\"\nversion = \"1.0.0\"").unwrap();
        assert!(m.provides.is_empty() && m.permissions.is_empty());
        assert_eq!(m.contributes, Contributes::default());
    }

    fn rejects(field: &str, value: &str) {
        let text = format!("id = \"org.example.a\"\nversion = \"1.0.0\"\n{field} = {value}");
        assert!(
            Manifest::parse(&text).is_err(),
            "{field} = {value} was accepted"
        );
    }

    #[test]
    fn names_each_permission_as_its_manifest_spells_it() {
        let names = [
            "mail:read",
            "mail:write",
            "mail:send",
            "calendar:read",
            "calendar:write",
            "tasks:read",
            "tasks:write",
        ];
        let manifest =
            format!("id = \"org.example.all\"\nversion = \"1.0.0\"\npermissions = {names:?}");

        let parsed = Manifest::parse(&manifest).unwrap().permissions;

        assert_eq!(parsed.iter().map(|p| p.as_str()).collect::<Vec<_>>(), names);
    }

    #[test]
    fn rejects_unknown_permissions() {
        rejects("permissions", r#"["filesystem"]"#);
    }

    #[test]
    fn rejects_unknown_fields() {
        rejects("autostart", "true");
    }

    #[test]
    fn rejects_hosts_that_are_not_plain_hostnames() {
        for host in [
            "*.example.com",
            "https://example.com",
            "example.com:443",
            "localhost",
            "Example.com",
        ] {
            rejects("network", &format!("[\"{host}\"]"));
        }
    }

    #[test]
    fn accepts_plain_hostnames() {
        let text =
            "id = \"org.example.a\"\nversion = \"1.0.0\"\nnetwork = [\"graph.microsoft.com\"]";
        assert_eq!(
            Manifest::parse(text).unwrap().network[0].as_str(),
            "graph.microsoft.com"
        );
    }

    #[test]
    fn requires_only_contracts_this_stillpost_offers() {
        let manifest = |req: &str| {
            format!("id = \"org.example.a\"\nversion = \"1.0.0\"\nrequires = [\"{req}\"]")
        };

        assert!(Manifest::parse(&manifest("tasks.store ^1")).is_ok());
        assert!(Manifest::parse(&manifest("tasks.store >=1.0, <3")).is_ok());
        assert!(matches!(
            Manifest::parse(&manifest("tasks.store ^1.1")),
            Err(Error::Unsupported(offered, required)) if offered == "tasks.store 1.0.0" && required == "tasks.store ^1.1"
        ));
        assert!(matches!(
            Manifest::parse(&manifest("mail.store ^0.1")),
            Err(Error::Unsupported(..))
        ));
        assert!(
            matches!(Manifest::parse(&manifest("notes.view ^1")), Err(Error::UnknownContract(name)) if name == "notes.view")
        );
    }

    #[test]
    fn rejects_malformed_requirements() {
        for req in ["mail.store", "mail.store ^x", "Mail.store ^1", " ^1"] {
            rejects("requires", &format!("[\"{req}\"]"));
        }
    }

    #[test]
    fn rejects_ids_that_are_not_reverse_dns() {
        for id in ["inbox", "Org.example.a", "org..a", "org.-a", "org.a_b"] {
            let text = format!("id = \"{id}\"\nversion = \"1.0.0\"");
            assert!(Manifest::parse(&text).is_err(), "id {id} was accepted");
        }
    }
}
