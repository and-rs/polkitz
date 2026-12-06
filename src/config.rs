use std::path::Path;

use eyre::{Result, WrapErr};
use serde::{Deserialize, Deserializer, de};

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct Colors {
    #[serde(deserialize_with = "color")]
    pub background: iced::Color,
    #[serde(deserialize_with = "color")]
    pub text: iced::Color,
    #[serde(deserialize_with = "color")]
    pub secondary_text: iced::Color,
    #[serde(deserialize_with = "color")]
    pub control: iced::Color,
    #[serde(deserialize_with = "color")]
    pub border: iced::Color,
    #[serde(deserialize_with = "color")]
    pub accent: iced::Color,
    #[serde(deserialize_with = "color")]
    pub accent_text: iced::Color,
}

impl Default for Colors {
    fn default() -> Self {
        Self {
            background: iced::Color::from_rgb8(246, 246, 248),
            text: iced::Color::from_rgb8(29, 29, 31),
            secondary_text: iced::Color::from_rgb8(105, 105, 110),
            control: iced::Color::WHITE,
            border: iced::Color::from_rgb8(205, 205, 210),
            accent: iced::Color::from_rgb8(0, 113, 227),
            accent_text: iced::Color::WHITE,
        }
    }
}

fn color<'de, D: Deserializer<'de>>(deserializer: D) -> Result<iced::Color, D::Error> {
    let value = String::deserialize(deserializer)?;
    let hex = value.strip_prefix('#').unwrap_or("");
    if hex.len() != 6 || !hex.is_ascii() {
        return Err(de::Error::custom("expected a color in #RRGGBB format"));
    }
    let number = u32::from_str_radix(hex, 16)
        .map_err(|_| de::Error::custom("expected a color in #RRGGBB format"))?;
    Ok(iced::Color::from_rgb8(
        (number >> 16) as u8,
        (number >> 8) as u8,
        number as u8,
    ))
}

#[derive(Deserialize, Debug, Clone)]
#[serde(default)]
pub struct SystemConfig {
    pub(crate) helper_path: String,
    pub(crate) socket_path: String,
    #[serde(default)]
    pub(crate) colors: Colors,
}

impl SystemConfig {
    pub fn from_file() -> Result<Self> {
        let path = config_path();
        if let Some(path) = path {
            tracing::info!("using configuration file found at {}", path.display());
            read_config(&path)
        } else {
            tracing::info!("no configuration file found, using default configuration instead");
            Ok(Self::default())
        }
    }
}

fn config_path() -> Option<std::path::PathBuf> {
    // Prioritize XDG_CONFIG_HOME (user config), defaulting to $HOME/.config
    let xdg_config_home = std::env::var_os("XDG_CONFIG_HOME")
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".config").into()));
    let xdg_path = xdg_config_home.map(|c| Path::new(&c).join("polkitz/config.toml"));

    xdg_path
        .into_iter()
        .chain([
            "/usr/local/etc/polkitz/config.toml".into(),
            "/etc/polkitz/config.toml".into(),
        ])
        .find(|path| path.exists())
}

fn read_config(path: &Path) -> Result<SystemConfig> {
    let contents = std::fs::read_to_string(path)
        .wrap_err_with(|| format!("failed to read {}", path.display()))?;
    toml::from_str(&contents).wrap_err_with(|| format!("failed to parse {}", path.display()))
}

pub fn load_colors() -> Result<Colors> {
    match config_path() {
        Some(path) => Ok(read_config(&path)?.colors),
        None => Ok(Colors::default()),
    }
}

impl Default for SystemConfig {
    fn default() -> Self {
        Self {
            helper_path: env!("POLKIT_AGENT_HELPER_PATH").into(),
            socket_path: env!("POLKIT_AGENT_SOCKET_PATH").into(),
            colors: Colors::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_supports_existing_and_color_only_files() {
        let config: SystemConfig =
            toml::from_str("helper_path = '/helper'\nsocket_path = '/socket'").unwrap();
        assert_eq!(config.helper_path, "/helper");
        assert_eq!(config.socket_path, "/socket");
        assert_eq!(config.colors, Colors::default());
        let config: SystemConfig = toml::from_str("[colors]\naccent = '#123456'").unwrap();
        assert_eq!(config.helper_path, SystemConfig::default().helper_path);
        assert_eq!(
            config.colors.accent,
            iced::Color::from_rgb8(0x12, 0x34, 0x56)
        );
        assert_eq!(config.colors.text, Colors::default().text);
        assert!(toml::from_str::<SystemConfig>("not valid toml =").is_err());
        assert!(toml::from_str::<SystemConfig>("[colors]\naccent = '#xyz123'").is_err());
        assert!(toml::from_str::<SystemConfig>("[colors]\naccent = '#fff'").is_err());
    }
}
