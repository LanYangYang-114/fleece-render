use std::fmt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use fleece_render_core::{BackendKind, RenderOptions};
use serde::Deserialize;
use url::Url;

const MOJANG_NAME_API: &str = "https://api.mojang.com";
const MOJANG_SESSION_API: &str = "https://sessionserver.mojang.com";
const MCSKIN_API: &str = "https://littleskin.cn/api/yggdrasil";

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub server: ServerConfig,
    pub render: RenderConfig,
    pub network: NetworkConfig,
}

#[derive(Clone, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub allow_cors: bool,
    pub auth_token: String,
    pub render_concurrency: usize,
    pub log_filter: String,
    pub log_file: Option<String>,
    pub log_max_files: usize,
    pub body_limit_bytes: usize,
}

impl fmt::Debug for ServerConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("allow_cors", &self.allow_cors)
            .field("auth_token", &"[redacted]")
            .field("render_concurrency", &self.render_concurrency)
            .field("log_filter", &self.log_filter)
            .field("log_file", &self.log_file)
            .field("log_max_files", &self.log_max_files)
            .field("body_limit_bytes", &self.body_limit_bytes)
            .finish()
    }
}

impl ServerConfig {
    pub(crate) fn validate_auth_token(&self) -> Result<()> {
        if self.auth_token.is_empty() {
            return Ok(());
        }
        if !valid_bearer_token(&self.auth_token) {
            anyhow::bail!("server.auth_token must be empty or a valid Bearer token");
        }
        Ok(())
    }
}

fn valid_bearer_token(token: &str) -> bool {
    // RFC 6750 b64token: one or more token characters, then optional '=' padding.
    let unpadded = token.trim_end_matches('=');
    !unpadded.is_empty()
        && unpadded
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~+/".contains(&b))
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_owned(),
            port: 57680,
            allow_cors: false,
            auth_token: String::new(),
            render_concurrency: 4,
            log_filter:
                "fleece_render=info,fleece_render_server=info,fleece_render_core=info,tower_http=info"
                    .to_owned(),
            log_file: Some("logs/fleece-render.log".to_owned()),
            log_max_files: 30,
            body_limit_bytes: 16 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct RenderConfig {
    pub backend: String,
    pub definition: f32,
    pub transparent: bool,
    pub emulate_glitch_column: bool,
    pub panel_width: u32,
    pub panel_height: u32,
    pub fov: f32,
    pub zoom: f32,
    pub target_y: f32,
    pub name_tag_height: f32,
    pub name_tag_y: f32,
    pub name_tag_max_width_ratio: f32,
    pub shadow: bool,
    pub supersample: u32,
    pub timeout_seconds: f64,
    pub max_texture_bytes: usize,
}

impl Default for RenderConfig {
    fn default() -> Self {
        let options = RenderOptions::default();
        Self {
            backend: "auto".to_owned(),
            definition: 1.5,
            transparent: false,
            emulate_glitch_column: options.emulate_glitch_column,
            panel_width: 350,
            panel_height: 670,
            fov: 70.0,
            zoom: 1.0,
            target_y: options.target_y,
            name_tag_height: options.name_tag_height,
            name_tag_y: options.name_tag_y,
            name_tag_max_width_ratio: options.name_tag_max_width_ratio,
            shadow: true,
            supersample: options.supersample,
            timeout_seconds: 30.0,
            max_texture_bytes: 8 * 1024 * 1024,
        }
    }
}

impl RenderConfig {
    pub fn backend_kind(&self) -> Result<BackendKind> {
        self.backend
            .parse()
            .map_err(|error| anyhow::anyhow!("invalid render.backend: {error}"))
    }

    pub fn default_options(&self) -> RenderOptions {
        RenderOptions {
            definition: self.definition,
            transparent: self.transparent,
            emulate_glitch_column: self.emulate_glitch_column,
            panel_width: self.panel_width,
            panel_height: self.panel_height,
            fov: self.fov,
            zoom: self.zoom,
            target_y: self.target_y,
            name_tag_height: self.name_tag_height,
            name_tag_y: self.name_tag_y,
            name_tag_max_width_ratio: self.name_tag_max_width_ratio,
            shadow: self.shadow,
            supersample: self.supersample,
            ..RenderOptions::default()
        }
    }
}

#[derive(Clone, Deserialize)]
#[serde(default)]
pub struct NetworkConfig {
    pub profile_timeout_seconds: f64,
    pub texture_timeout_seconds: f64,
    pub user_agent: String,
    pub bypass_http_proxy: bool,
    pub mojang_api_url: Option<String>,
    pub mojang_api_token: Option<String>,
    pub mcskin_api_url: Option<String>,
    pub mcskin_api_token: Option<String>,
}

impl fmt::Debug for NetworkConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NetworkConfig")
            .field("profile_timeout_seconds", &self.profile_timeout_seconds)
            .field("texture_timeout_seconds", &self.texture_timeout_seconds)
            .field("user_agent", &self.user_agent)
            .field("bypass_http_proxy", &self.bypass_http_proxy)
            .field("mojang_api_url", &self.mojang_api_url)
            .field("mojang_api_token", &"[redacted]")
            .field("mcskin_api_url", &self.mcskin_api_url)
            .field("mcskin_api_token", &"[redacted]")
            .finish()
    }
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            profile_timeout_seconds: 15.0,
            texture_timeout_seconds: 20.0,
            user_agent: format!("fleece-render/{}", env!("CARGO_PKG_VERSION")),
            bypass_http_proxy: false,
            mojang_api_url: None,
            mojang_api_token: None,
            mcskin_api_url: None,
            mcskin_api_token: None,
        }
    }
}

impl NetworkConfig {
    pub(crate) fn mojang_name_base(&self) -> &str {
        self.mojang_api_url.as_deref().unwrap_or(MOJANG_NAME_API)
    }

    pub(crate) fn mojang_session_base(&self) -> &str {
        self.mojang_api_url.as_deref().unwrap_or(MOJANG_SESSION_API)
    }

    pub(crate) fn mcskin_base(&self) -> &str {
        self.mcskin_api_url.as_deref().unwrap_or(MCSKIN_API)
    }

    pub(crate) fn validate_profile_upstreams(&self) -> Result<()> {
        for (prefix, url, token) in [
            ("mojang", &self.mojang_api_url, &self.mojang_api_token),
            ("mcskin", &self.mcskin_api_url, &self.mcskin_api_token),
        ] {
            let url = url
                .as_deref()
                .map(|value| {
                    Url::parse(value)
                        .ok()
                        .filter(|url| {
                            value == value.trim()
                                && !value.chars().any(char::is_control)
                                && matches!(url.scheme(), "http" | "https")
                                && url.host().is_some()
                                && url.username().is_empty()
                                && url.password().is_none()
                                && url.query().is_none()
                                && url.fragment().is_none()
                        })
                        .ok_or_else(|| {
                            anyhow::anyhow!(
                                "network.{prefix}_api_url must be an HTTP(S) base URL without credentials, query, or fragment"
                            )
                        })
                })
                .transpose()?;
            if let Some(token) = token.as_deref().filter(|token| !token.is_empty()) {
                if !valid_bearer_token(token) {
                    anyhow::bail!("network.{prefix}_api_token must be a valid Bearer token");
                }
                if url.as_ref().and_then(Url::host_str).is_none_or(|host| {
                    matches!(
                        host.trim_end_matches('.'),
                        "api.mojang.com" | "sessionserver.mojang.com" | "littleskin.cn"
                    )
                }) {
                    anyhow::bail!(
                        "network.{prefix}_api_token requires a third-party network.{prefix}_api_url"
                    );
                }
            }
        }
        Ok(())
    }
}

impl AppConfig {
    pub fn load(path: Option<&Path>) -> Result<Self> {
        let mut config = match path {
            Some(path) if path.exists() => {
                let text = std::fs::read_to_string(path)
                    .with_context(|| format!("failed to read config {}", path.display()))?;
                toml::from_str(&text)
                    .with_context(|| format!("failed to parse config {}", path.display()))?
            }
            Some(path) => {
                anyhow::bail!("config file does not exist: {}", path.display());
            }
            None => Self::default(),
        };
        config.apply_env();
        config.validate()?;
        Ok(config)
    }

    fn apply_env(&mut self) {
        if let Ok(value) = std::env::var("FLEECE_RENDER_HOST") {
            self.server.host = value;
        }
        if let Ok(value) = std::env::var("FLEECE_RENDER_PORT")
            && let Ok(port) = value.parse()
        {
            self.server.port = port;
        }
        if let Ok(value) = std::env::var("FLEECE_RENDER_BACKEND") {
            self.render.backend = value;
        }
        if let Ok(value) = std::env::var("FLEECE_RENDER_LOG") {
            self.server.log_filter = value;
        }
        if let Ok(value) = std::env::var("FLEECE_RENDER_LOG_FILE") {
            self.server.log_file = (!value.trim().is_empty()).then_some(value);
        }
    }

    fn validate(&self) -> Result<()> {
        self.server.validate_auth_token()?;
        self.network.validate_profile_upstreams()?;
        if self.server.port == 0 {
            anyhow::bail!("server.port must be non-zero");
        }
        if self.server.render_concurrency == 0 {
            anyhow::bail!("server.render_concurrency must be positive");
        }
        if self.server.log_max_files == 0 {
            anyhow::bail!("server.log_max_files must be positive");
        }
        if self.render.panel_width == 0 || self.render.panel_height == 0 {
            anyhow::bail!("panel dimensions must be positive");
        }
        if !(0.25..=5.0).contains(&self.render.definition) {
            anyhow::bail!("render.definition must be between 0.25 and 5.0");
        }
        if self.render.timeout_seconds <= 0.0 {
            anyhow::bail!("render.timeout_seconds must be positive");
        }
        self.render.backend_kind()?;
        self.render
            .default_options()
            .validate()
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        Ok(())
    }

    pub fn config_path() -> Option<PathBuf> {
        std::env::var_os("FLEECE_RENDER_CONFIG").map(PathBuf::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bearer_token_defaults_to_empty_and_is_redacted_in_debug_output() {
        let defaults: AppConfig = toml::from_str("").unwrap();
        assert!(defaults.server.auth_token.is_empty());
        let config: AppConfig =
            toml::from_str("[server]\nauth_token = 'my-Secret_123+/=='").unwrap();
        assert_eq!(config.server.auth_token, "my-Secret_123+/==");
        config.validate().unwrap();
        assert!(!format!("{config:?}").contains("my-Secret_123+/=="));
    }

    #[test]
    fn invalid_bearer_tokens_are_rejected() {
        let mut config = AppConfig::default();
        for token in [" ", "secret value", "secret\t", "secret=more", "=", "令牌"] {
            config.server.auth_token = token.to_owned();
            let error = config.validate().unwrap_err().to_string();
            assert_eq!(
                error,
                "server.auth_token must be empty or a valid Bearer token"
            );
        }
    }

    #[test]
    fn profile_upstreams_default_to_original_endpoints_without_tokens() {
        let config: AppConfig = toml::from_str("").unwrap();
        let network = &config.network;
        assert!(!network.bypass_http_proxy);
        assert_eq!(network.mojang_name_base(), MOJANG_NAME_API);
        assert_eq!(network.mojang_session_base(), MOJANG_SESSION_API);
        assert_eq!(network.mcskin_base(), MCSKIN_API);
        assert!(network.mojang_api_token.is_none());
        assert!(network.mcskin_api_token.is_none());
        config.validate().unwrap();
    }

    #[test]
    fn upstream_tokens_require_third_party_base_urls_and_are_redacted() {
        for (provider, official) in [("mojang", MOJANG_SESSION_API), ("mcskin", MCSKIN_API)] {
            let token = format!("{provider}_api_token = 'my-upstream-secret'");
            for url in [None, Some(official)] {
                let base = url
                    .map(|url| format!("{provider}_api_url = '{url}'"))
                    .unwrap_or_default();
                let config: AppConfig =
                    toml::from_str(&format!("[network]\n{base}\n{token}")).unwrap();
                let error = config.validate().unwrap_err().to_string();
                assert!(error.contains(&format!("{provider}_api_token")));
                assert!(!error.contains("my-upstream-secret"));
                assert!(!format!("{config:?}").contains("my-upstream-secret"));
            }
        }
        let config: AppConfig = toml::from_str(
            "[network]\nmcskin_api_url = 'https://example.test/yggdrasil'\nmcskin_api_token = 'not valid'",
        )
        .unwrap();
        assert!(
            config
                .validate()
                .unwrap_err()
                .to_string()
                .contains("Bearer")
        );
    }

    #[test]
    fn invalid_profile_base_urls_are_rejected() {
        for url in [
            "",
            "/relative/path",
            "ftp://example.test/api",
            "https://user:secret@example.test/api",
            "https://example.test/api?token=secret",
            "https://example.test/api#path",
            "https://example.test/api ",
        ] {
            let config: AppConfig =
                toml::from_str(&format!("[network]\nmojang_api_url = '{url}'")).unwrap();
            assert!(
                config
                    .validate()
                    .unwrap_err()
                    .to_string()
                    .contains("mojang_api_url")
            );
        }
    }

    #[test]
    fn log_retention_defaults_to_thirty_and_accepts_positive_overrides() {
        let default: AppConfig = toml::from_str("").unwrap();
        assert_eq!(default.server.log_max_files, 30);
        for limit in [1, 2, 30, 100] {
            let config: AppConfig =
                toml::from_str(&format!("[server]\nlog_max_files = {limit}")).unwrap();
            assert_eq!(config.server.log_max_files, limit);
            config.validate().unwrap();
        }
    }

    #[test]
    fn zero_log_retention_is_rejected() {
        let config: AppConfig = toml::from_str("[server]\nlog_max_files = 0").unwrap();
        assert!(
            config
                .validate()
                .unwrap_err()
                .to_string()
                .contains("log_max_files")
        );
        assert!(toml::from_str::<AppConfig>("[server]\nlog_max_files = -1").is_err());
    }
}
