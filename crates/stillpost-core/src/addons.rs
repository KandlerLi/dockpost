//! The add-on host: runs add-on logic as WebAssembly components
//! ([ADR 3](../../../docs/decisions/0003-wasmtime-component-model-for-add-on-logic.md))
//! and grants each one only what its manifest declares.

use std::sync::{Arc, OnceLock};

use stillpost_addon::Manifest;
use stillpost_model::{Account, AccountId, Address, Email, Flags, Mailbox, Role, Timestamp};
use url::{Origin, Url};
use wasmtime::component::{Component, HasSelf, Linker, ResourceTable};
use wasmtime::{Engine, Store};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

use crate::http::{Body, HttpRequest, Method, Transport};
use crate::{Credentials, Error, credentials, ensure_secure};

mod bindings {
    wasmtime::component::bindgen!({
        world: "provider",
        path: "../../wit",
        imports: { default: async },
        exports: { default: async },
    });
}

use bindings::exports::stillpost::mail::store;
use bindings::stillpost::mail::http;

const JMAP_MANIFEST: &str = include_str!("../../stillpost-jmap-provider/addon.toml");
const JMAP_COMPONENT: &[u8] = include_bytes!(env!("STILLPOST_JMAP_PROVIDER"));

fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(Engine::default)
}

fn addon(error: impl std::fmt::Display) -> Error {
    Error::Addon(error.to_string())
}

/// A loaded mail provider add-on, ready to serve accounts.
pub(crate) struct Provider<T: Transport> {
    pre: bindings::ProviderPre<HostState<T>>,
    hosts: Vec<String>,
}

impl<T: Transport> Provider<T> {
    pub(crate) fn jmap() -> Result<Self, Error> {
        static COMPONENT: OnceLock<Result<Component, String>> = OnceLock::new();
        let component = COMPONENT
            .get_or_init(|| Component::new(engine(), JMAP_COMPONENT).map_err(|e| e.to_string()))
            .as_ref()
            .map_err(addon)?;
        Self::load(JMAP_MANIFEST, component)
    }

    /// Checks the manifest and links the component against only the host interfaces a
    /// provider gets: `http`, and the WASI basics without files, sockets or environment.
    pub(crate) fn load(manifest: &str, component: &Component) -> Result<Self, Error> {
        let manifest = Manifest::parse(manifest).map_err(addon)?;
        if !manifest.provides.iter().any(|c| c.as_str() == "mail.store") {
            return Err(Error::Addon(format!(
                "{} does not provide mail.store",
                manifest.id.as_str()
            )));
        }
        let mut linker = Linker::new(engine());
        add_wasi_basics(&mut linker).map_err(addon)?;
        http::add_to_linker::<_, HasSelf<_>>(&mut linker, |state| state).map_err(addon)?;
        let pre = linker
            .instantiate_pre(component)
            .and_then(bindings::ProviderPre::new)
            .map_err(addon)?;
        Ok(Self {
            pre,
            hosts: manifest
                .network
                .iter()
                .map(|h| h.as_str().to_owned())
                .collect(),
        })
    }

    /// A fresh instance serving `account`, holding its current credentials.
    pub(crate) async fn start(
        &self,
        http: Arc<T>,
        account: &Account,
    ) -> Result<Instance<T>, Error> {
        let credentials = credentials(&*http, &account.id, false).await?;
        let origin = Url::parse(&account.server)
            .map_err(|_| Error::InvalidServer(account.server.clone()))?
            .origin();
        let state = HostState {
            wasi: WasiCtx::builder().build(),
            table: ResourceTable::new(),
            http,
            account: account.id.clone(),
            credentials,
            refreshed: false,
            grant: Grant {
                origin,
                hosts: self.hosts.clone(),
            },
        };
        let mut store = Store::new(engine(), state);
        let bindings = self
            .pre
            .instantiate_async(&mut store)
            .await
            .map_err(addon)?;
        Ok(Instance {
            store,
            bindings,
            account: store::Account {
                remote_id: account.remote_id.clone(),
                server: account.server.clone(),
            },
        })
    }
}

fn add_wasi_basics<T: WasiView>(linker: &mut Linker<T>) -> wasmtime::Result<()> {
    use wasmtime_wasi::cli::{WasiCli, WasiCliView};
    use wasmtime_wasi::p2::bindings::{cli, random};
    use wasmtime_wasi::random::WasiRandom;

    // Clocks, random and the standard streams, which Rust's std imports on wasm32-wasip2.
    wasmtime_wasi::p2::add_to_linker_proxy_interfaces_async(linker)?;
    random::insecure::add_to_linker::<T, WasiRandom>(linker, |t| t.ctx().ctx.random())?;
    random::insecure_seed::add_to_linker::<T, WasiRandom>(linker, |t| t.ctx().ctx.random())?;
    cli::environment::add_to_linker::<T, WasiCli>(linker, T::cli)?;
    cli::exit::add_to_linker::<T, WasiCli>(linker, T::cli)?;
    cli::terminal_input::add_to_linker::<T, WasiCli>(linker, T::cli)?;
    cli::terminal_output::add_to_linker::<T, WasiCli>(linker, T::cli)?;
    cli::terminal_stdin::add_to_linker::<T, WasiCli>(linker, T::cli)?;
    cli::terminal_stdout::add_to_linker::<T, WasiCli>(linker, T::cli)?;
    cli::terminal_stderr::add_to_linker::<T, WasiCli>(linker, T::cli)?;
    Ok(())
}

/// One running provider instance for one account.
pub(crate) struct Instance<T: Transport> {
    store: Store<HostState<T>>,
    bindings: bindings::Provider,
    account: store::Account,
}

pub(crate) use store::{Changes, States};

impl<T: Transport> Instance<T> {
    pub(crate) async fn sync(&mut self, states: &States) -> Result<Changes, Error> {
        self.bindings
            .stillpost_mail_store()
            .call_sync(&mut self.store, &self.account, states)
            .await
            .map_err(addon)?
            .map_err(Error::from)
    }

    pub(crate) async fn push_url(&mut self) -> Result<Option<Url>, Error> {
        let url = self
            .bindings
            .stillpost_mail_store()
            .call_push_url(&mut self.store, &self.account)
            .await
            .map_err(addon)??;
        url.map(|url| Url::parse(&url).map_err(|_| Error::InvalidServer(url)))
            .transpose()
    }

    pub(crate) async fn is_change(&mut self, event: &str, data: &str) -> Result<bool, Error> {
        self.bindings
            .stillpost_mail_store()
            .call_is_change(&mut self.store, &self.account, event, data)
            .await
            .map_err(addon)
    }

    /// The `Authorization` header for a request the core makes on the add-on's behalf.
    pub(crate) fn authorization(&self, url: &Url) -> Result<Option<String>, Error> {
        let state = self.store.data();
        match state.grant.check(url).map_err(Error::NotPermitted)? {
            Access::Account => Ok(Some(state.credentials.authorization())),
            Access::Public => Ok(None),
        }
    }
}

impl From<store::Error> for Error {
    fn from(error: store::Error) -> Self {
        match error {
            store::Error::Unauthorized => Error::Unauthorized,
            store::Error::NotPermitted(reason) => Error::NotPermitted(reason),
            store::Error::Failed(reason) => Error::Provider(reason),
        }
    }
}

/// Where an add-on's requests may go.
struct Grant {
    /// The account's own origin: requests there carry its credentials.
    origin: Origin,
    /// The manifest's hosts: requests there carry no credentials.
    hosts: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
enum Access {
    Account,
    Public,
}

impl Grant {
    fn check(&self, url: &Url) -> Result<Access, String> {
        let refused = || format!("the provider may not reach {url}");
        ensure_secure(url).map_err(|_| refused())?;
        if url.origin() == self.origin {
            return Ok(Access::Account);
        }
        match url.host_str() {
            Some(host) if url.scheme() == "https" && self.hosts.iter().any(|h| h == host) => {
                Ok(Access::Public)
            }
            _ => Err(refused()),
        }
    }
}

struct HostState<T> {
    wasi: WasiCtx,
    table: ResourceTable,
    http: Arc<T>,
    account: AccountId,
    credentials: Credentials,
    refreshed: bool,
    grant: Grant,
}

impl<T: Transport> WasiView for HostState<T> {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

impl<T: Transport> HostState<T> {
    async fn forward(
        &mut self,
        request: &http::Request,
        url: &Url,
        access: &Access,
    ) -> Result<crate::HttpResponse, http::Error> {
        let http = Arc::clone(&self.http);
        let request = HttpRequest {
            method: match request.method {
                http::Method::Get => Method::Get,
                http::Method::Post => Method::Post,
            },
            url: url.clone(),
            authorization: (*access == Access::Account).then(|| self.credentials.authorization()),
            body: request.body.clone().map(Body::Json),
        };
        http.send(request)
            .await
            .map_err(|e| http::Error::Failed(e.to_string()))
    }
}

impl<T: Transport> http::Host for HostState<T> {
    async fn send(&mut self, request: http::Request) -> Result<http::Response, http::Error> {
        let url = Url::parse(&request.url)
            .map_err(|_| http::Error::NotPermitted(format!("not a URL: {}", request.url)))?;
        let access = self.grant.check(&url).map_err(http::Error::NotPermitted)?;
        let mut response = self.forward(&request, &url, &access).await?;
        let rejected = matches!(response.status, 401 | 403);
        let renewable = matches!(self.credentials, Credentials::OAuth { .. });
        if access == Access::Account && rejected && renewable && !self.refreshed {
            self.refreshed = true;
            self.credentials = credentials(&*self.http, &self.account, true)
                .await
                .map_err(|e| http::Error::Failed(e.to_string()))?;
            response = self.forward(&request, &url, &access).await?;
        }
        Ok(http::Response {
            status: response.status,
            body: response.body,
        })
    }
}

impl store::Mailbox {
    pub(crate) fn into_model(self, account: &AccountId) -> Mailbox {
        Mailbox {
            account: account.clone(),
            remote_id: self.id,
            name: self.name,
            parent: self.parent,
            role: self.role.map(|role| match role {
                store::Role::Inbox => Role::Inbox,
                store::Role::Archive => Role::Archive,
                store::Role::Drafts => Role::Drafts,
                store::Role::Sent => Role::Sent,
                store::Role::Junk => Role::Junk,
                store::Role::Trash => Role::Trash,
            }),
            sort_order: self.sort_order,
            total: self.total,
            unread: self.unread,
        }
    }
}

impl store::Email {
    pub(crate) fn into_model(self, account: &AccountId) -> Result<Email, Error> {
        let addresses = |list: Vec<store::Address>| {
            list.into_iter()
                .map(|a| Address {
                    name: a.name,
                    email: a.email,
                })
                .collect()
        };
        Ok(Email {
            account: account.clone(),
            received_at: Timestamp::from_millisecond(self.received_at)
                .map_err(|_| Error::Provider(format!("email {} has an invalid date", self.id)))?,
            remote_id: self.id,
            thread: self.thread,
            mailboxes: self.mailboxes,
            flags: Flags {
                seen: self.flags.seen,
                flagged: self.flags.flagged,
                answered: self.flags.answered,
                draft: self.flags.draft,
            },
            from: addresses(self.from),
            to: addresses(self.to),
            subject: self.subject,
            preview: self.preview,
            size: self.size,
            has_attachment: self.has_attachment,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(hosts: &[&str]) -> Grant {
        Grant {
            origin: Url::parse("https://mail.example.com/jmap/session")
                .unwrap()
                .origin(),
            hosts: hosts.iter().map(|h| (*h).to_owned()).collect(),
        }
    }

    fn check(grant: &Grant, url: &str) -> Result<Access, String> {
        grant.check(&Url::parse(url).unwrap())
    }

    #[test]
    fn grants_the_account_origin_with_credentials_and_manifest_hosts_without() {
        let grant = grant(&["api.example.org"]);

        assert_eq!(
            check(&grant, "https://mail.example.com/jmap/"),
            Ok(Access::Account)
        );
        assert_eq!(
            check(&grant, "https://api.example.org/v1"),
            Ok(Access::Public)
        );
    }

    #[test]
    fn refuses_every_other_url() {
        let grant = grant(&["api.example.org"]);

        for url in [
            "https://other.example.com/jmap/",
            "https://mail.example.com:8443/jmap/",
            "http://mail.example.com/jmap/",
            "http://api.example.org/v1",
            "https://sub.api.example.org/v1",
            "file:///etc/passwd",
        ] {
            assert!(check(&grant, url).is_err(), "{url} was allowed");
        }
    }

    #[test]
    fn refuses_a_component_whose_manifest_does_not_provide_a_mail_store() {
        let component = Component::new(engine(), JMAP_COMPONENT).unwrap();
        let manifest = JMAP_MANIFEST.replace(r#"["mail.store"]"#, "[]");

        let error = Provider::<crate::ReqwestTransport>::load(&manifest, &component).err();

        assert!(matches!(error, Some(Error::Addon(reason)) if reason.contains("mail.store")));
    }
}
