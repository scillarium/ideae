//! What the app keeps in the system's keyring: a connection's password, an
//! integration's token. An item is found by its attributes (the Secret
//! Service, Linux) or by its address (elsewhere, through the window
//! library): both stay as earlier builds wrote them, or what those kept is
//! not found again.

use anyhow::Result;
use gpui_kit::{App, Task};

/// A kind of item: `kind` and `key` name it among the app's (Linux),
/// `path` and `user` in its address (elsewhere).
pub struct Kind {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub kind: &'static str,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub key: &'static str,
    pub path: &'static str,
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    pub user: &'static str,
}

impl Kind {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn attributes(&self, id: &str) -> [(&'static str, String); 3] {
        [("application", crate::state::APP_ID.to_string()), ("kind", self.kind.to_string()), (self.key, id.to_string())]
    }

    pub fn url(&self, id: &str) -> String {
        format!("{}://{}/{id}", crate::state::APP_ID, self.path)
    }

    pub fn read(&'static self, id: &str, cx: &App) -> Task<Result<Option<String>>> {
        #[cfg(target_os = "linux")]
        {
            let id = id.to_string();
            cx.background_executor().spawn(async move { service::read(self, &id).await })
        }
        #[cfg(not(target_os = "linux"))]
        {
            let found = cx.read_credentials(&self.url(id));
            cx.background_executor().spawn(async move { Ok(found.await?.map(|(_, bytes)| String::from_utf8_lossy(&bytes).into_owned())) })
        }
    }

    /// Kept as `label` where the keyring shows one (Linux).
    pub fn write(&'static self, id: &str, label: &str, secret: &str, cx: &App) -> Task<Result<()>> {
        #[cfg(target_os = "linux")]
        {
            let (id, label, secret) = (id.to_string(), label.to_string(), secret.to_string());
            cx.background_executor().spawn(async move { service::write(self, &id, &label, &secret).await })
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = label;
            cx.write_credentials(&self.url(id), self.user, secret.as_bytes())
        }
    }

    pub fn delete(&'static self, id: &str, cx: &App) -> Task<Result<()>> {
        #[cfg(target_os = "linux")]
        {
            let id = id.to_string();
            cx.background_executor().spawn(async move { service::delete(self, &id).await })
        }
        #[cfg(not(target_os = "linux"))]
        {
            cx.delete_credentials(&self.url(id))
        }
    }
}

/// The Secret Service, asked off the UI thread.
#[cfg(target_os = "linux")]
pub mod service {
    use anyhow::Result;
    use oo7::{Item, Keyring};

    use super::Kind;

    /// The keyring, unlocked: the system may ask for its password here.
    pub async fn open() -> Result<Keyring> {
        let keyring = Keyring::new().await?;
        keyring.unlock().await?;
        Ok(keyring)
    }

    pub async fn text(item: &Item) -> Result<String> {
        item.unlock().await?;
        Ok(String::from_utf8_lossy(item.secret().await?.as_bytes()).into_owned())
    }

    pub async fn read(kind: &Kind, id: &str) -> Result<Option<String>> {
        let keyring = open().await?;
        match keyring.search_items(&kind.attributes(id)).await?.into_iter().next() {
            Some(item) => Ok(Some(text(&item).await?)),
            None => Ok(None),
        }
    }

    /// In place of one kept before under the same attributes.
    pub async fn write(kind: &Kind, id: &str, label: &str, secret: &str) -> Result<()> {
        open().await?.create_item(label, &kind.attributes(id), secret, true).await?;
        Ok(())
    }

    pub async fn delete(kind: &Kind, id: &str) -> Result<()> {
        let keyring = open().await?;
        for item in keyring.search_items(&kind.attributes(id)).await? {
            item.delete().await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
