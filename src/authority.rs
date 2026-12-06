//! D-Bus types and proxy for `org.freedesktop.PolicyKit1.Authority`.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use zbus::{
    DBusError, proxy,
    zvariant::{Type, Value},
};

pub type Result<T> = std::result::Result<T, PolkitError>;

/// Errors from https://www.freedesktop.org/software/polkit/docs/latest/eggdbus-interface-org.freedesktop.PolicyKit1.Authority.html#eggdbus-errordomain-org.freedesktop.PolicyKit1.Error.
#[derive(Debug, DBusError)]
#[zbus(prefix = "org.freedesktop.PolicyKit1.Error")]
pub enum PolkitError {
    #[zbus(error)]
    ZBus(zbus::Error),
    Failed(String),
    Cancelled(String),
    NotSupported(String),
    NotAuthorized(String),
    CancellationIdNotUnique(String),
}

impl From<std::io::Error> for PolkitError {
    fn from(value: std::io::Error) -> Self {
        Self::Failed(value.to_string())
    }
}

#[derive(Debug, Deserialize, Serialize, Type)]
pub struct Identity<'a> {
    pub(crate) kind: String,
    #[serde(borrow)]
    pub(crate) details: HashMap<String, Value<'a>>,
}

#[derive(Clone, Debug, Deserialize, Serialize, Type)]
pub struct Subject<'a> {
    kind: String,
    #[serde(borrow)]
    details: HashMap<String, Value<'a>>,
}

impl<'a> Subject<'a> {
    pub fn new(kind: String, details: HashMap<String, Value<'a>>) -> Self {
        Self { kind, details }
    }
}

#[proxy(
    interface = "org.freedesktop.PolicyKit1.Authority",
    default_service = "org.freedesktop.PolicyKit1",
    default_path = "/org/freedesktop/PolicyKit1/Authority"
)]
pub trait Authority {
    /// RegisterAuthenticationAgent method
    fn register_authentication_agent(
        &self,
        subject: &Subject<'_>,
        locale: &str,
        object_path: &str,
    ) -> Result<()>;
}
