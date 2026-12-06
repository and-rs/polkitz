use std::path::Path;

use eyre::{Result, WrapErr};
use serde::Deserialize;

#[derive(Deserialize, Debug, Clone)]
pub struct SystemConfig {
    pub(crate) helper_path: String,
    pub(crate) socket_path: String,
}

impl SystemConfig {
    pub fn from_file() -> Result<Self> {
        // Prioritize XDG_CONFIG_HOME (user config), defaulting to $HOME/.config
        let xdg_config_home = std::env::var_os("XDG_CONFIG_HOME")
            .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".config").into()));
        let xdg_path = xdg_config_home.map(|c| Path::new(&c).join("polkitz/config.toml"));

        let path = xdg_path
            .into_iter()
            .chain([
                "/usr/local/etc/polkitz/config.toml".into(),
                "/etc/polkitz/config.toml".into(),
            ])
            .find(|path| path.exists());

        if let Some(path) = path {
            tracing::info!("using configuration file found at {}", path.display());
            let contents = std::fs::read_to_string(&path)
                .wrap_err_with(|| format!("failed to read {}", path.display()))?;
            toml::from_str(&contents)
                .wrap_err_with(|| format!("failed to parse {}", path.display()))
        } else {
            tracing::info!("no configuration file found, using default configuration instead");
            Ok(Self::default())
        }
    }
}

impl Default for SystemConfig {
    fn default() -> Self {
        Self {
            helper_path: env!("POLKIT_AGENT_HELPER_PATH").into(),
            socket_path: env!("POLKIT_AGENT_SOCKET_PATH").into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_requires_both_paths() {
        let config: SystemConfig =
            toml::from_str("helper_path = '/helper'\nsocket_path = '/socket'").unwrap();
        assert_eq!(config.helper_path, "/helper");
        assert_eq!(config.socket_path, "/socket");
        assert!(toml::from_str::<SystemConfig>("helper_path = '/helper'").is_err());
        assert!(toml::from_str::<SystemConfig>("not valid toml =").is_err());
    }
}
