//! Spotify authorization for OxyTune.
//!
//! OxyTune uses the OAuth 2.0 Authorization Code flow with PKCE for the Spotify
//! Web API, so no client secret or Spotify password is stored. Playback is
//! delegated to official Spotify Soloist via the generic
//! [`crate::player::PlaybackBackend`] and [`crate::soloist::SoloistBackend`].
//! A single JSON token cache for the Web API is owned by this module.

use std::{
    collections::HashSet,
    fmt, fs,
    io::Write,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use directories::BaseDirs;
use reqwest::{Client, StatusCode};
use rspotify::{
    AuthCodePkceSpotify, Config as RSpotifyConfig, Credentials, OAuth as RSpotifyOAuth, Token,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Mutex,
    time::Instant,
};
use url::{Host, Url};

use crate::rate_limit::{
    from_headers, is_quota_exceeded, parse_api_error, RetryAfter, MAX_RATE_LIMIT_RETRIES,
};

/// Environment variable holding the Spotify Developer Dashboard Client ID.
pub const CLIENT_ID_ENV: &str = "OXYTUNE_CLIENT_ID";
/// Environment variable overriding the directory that holds OxyTune's config.
pub const CONFIG_DIR_ENV: &str = "OXYTUNE_CONFIG_DIR";
/// Environment variable overriding the OAuth redirect URI.
pub const REDIRECT_URI_ENV: &str = "OXYTUNE_REDIRECT_URI";

/// Default loopback redirect URI. It must be registered verbatim in the app.
pub const DEFAULT_REDIRECT_URI: &str = "http://127.0.0.1:8888/callback";
/// OAuth scope needed for playlist loading through the Web API.
///
/// Playback does not reuse this Web API token: official Spotify Soloist has
/// its own API key and paired Spotify Connect session.
pub const REQUIRED_SCOPES: &[&str] = &["playlist-read-private"];

/// Spotify accounts base URL.
pub const DEFAULT_AUTH_BASE_URL: &str = "https://accounts.spotify.com/";
/// Spotify Web API base URL.
pub const DEFAULT_API_BASE_URL: &str = "https://api.spotify.com/v1/";
/// Refresh this long before the access token expires.
pub const REFRESH_MARGIN: Duration = Duration::from_secs(60);
/// Default time allowed for the browser sign-in callback.
pub const DEFAULT_LOGIN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

const CACHE_VERSION: u32 = 1;
const TOKEN_HTTP_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_CALLBACK_HEAD: usize = 16 * 1024;
const CALLBACK_CONNECTION_TIMEOUT: Duration = Duration::from_secs(3);

const SUCCESS_PAGE: &str = "<!doctype html>\
<html lang=\"en\"><head><meta charset=\"utf-8\"><title>OxyTune sign-in</title></head>\
<body><h1>OxyTune is authorized</h1><p>You can close this tab and return to the terminal.</p></body></html>";
const FAILED_PAGE: &str = "<!doctype html>\
<html lang=\"en\"><head><meta charset=\"utf-8\"><title>OxyTune sign-in</title></head>\
<body><h1>OxyTune sign-in failed</h1><p>You can close this tab and return to the terminal.</p></body></html>";
const NOT_FOUND_PAGE: &str = "<!doctype html>\
<html lang=\"en\"><head><meta charset=\"utf-8\"><title>OxyTune sign-in</title></head>\
<body><h1>Not found</h1><p>This is not the OxyTune sign-in callback.</p></body></html>";

/// Authorization settings shared by the CLI and, later, the desktop app.
#[derive(Debug, Clone)]
pub struct AuthConfig {
    client_id: String,
    redirect_uri: String,
    cache_path: PathBuf,
    login_timeout: Duration,
    auth_base_url: String,
    api_base_url: String,
}

impl AuthConfig {
    /// Creates a configuration using Spotify's production endpoints.
    pub fn new(
        client_id: impl Into<String>,
        redirect_uri: impl Into<String>,
        cache_path: impl Into<PathBuf>,
    ) -> Self {
        Self {
            client_id: client_id.into(),
            redirect_uri: redirect_uri.into(),
            cache_path: cache_path.into(),
            login_timeout: DEFAULT_LOGIN_TIMEOUT,
            auth_base_url: DEFAULT_AUTH_BASE_URL.to_owned(),
            api_base_url: DEFAULT_API_BASE_URL.to_owned(),
        }
    }

    /// Changes how long [`Authenticator::start_login`] keeps its loopback listener alive.
    pub fn with_login_timeout(mut self, timeout: Duration) -> Self {
        self.login_timeout = timeout;
        self
    }

    /// Overrides the Spotify endpoints. This is primarily useful for local tests.
    pub fn with_endpoints(
        mut self,
        auth_base_url: impl Into<String>,
        api_base_url: impl Into<String>,
    ) -> Self {
        self.auth_base_url = auth_base_url.into();
        self.api_base_url = api_base_url.into();
        self
    }

    /// The configured Spotify application Client ID.
    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    /// The configured redirect URI.
    pub fn redirect_uri(&self) -> &str {
        &self.redirect_uri
    }

    /// The JSON token cache path.
    pub fn cache_path(&self) -> &Path {
        &self.cache_path
    }
}

/// Returns OxyTune's per-user configuration directory.
///
/// `OXYTUNE_CONFIG_DIR` takes precedence; otherwise the platform's normal
/// per-user configuration location is used.
pub fn default_config_dir() -> Result<PathBuf, AuthError> {
    if let Some(dir) = std::env::var_os(CONFIG_DIR_ENV).filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(dir));
    }

    BaseDirs::new()
        .map(|dirs| dirs.config_dir().join("OxyTune"))
        .ok_or(AuthError::Configuration(
            "could not determine the current user's configuration directory".to_owned(),
        ))
}

/// Returns the default token cache path, `<config dir>/token.json`.
pub fn default_token_cache_path() -> Result<PathBuf, AuthError> {
    Ok(default_config_dir()?.join("token.json"))
}

/// A Spotify user access token.
///
/// The value is deliberately hidden from `Debug` formatting so it cannot leak
/// through a tracing field or an error report.
#[derive(Clone, PartialEq, Eq)]
pub struct AccessToken(String);

impl AccessToken {
    /// Exposes the bearer token for the Spotify transport layer.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for AccessToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("AccessToken([REDACTED])")
    }
}

/// A JSON-safe representation of the token returned by Spotify.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
struct CachedToken {
    version: u32,
    client_id: String,
    access_token: String,
    refresh_token: Option<String>,
    expires_at_unix_secs: i64,
    scopes: Vec<String>,
}

impl CachedToken {
    fn is_within_refresh_margin(&self, now_unix_secs: i64) -> bool {
        self.expires_at_unix_secs <= now_unix_secs.saturating_add(REFRESH_MARGIN.as_secs() as i64)
    }

    fn missing_required_scopes(&self) -> Vec<&'static str> {
        missing_required_scopes(&self.scopes)
    }
}

impl fmt::Debug for CachedToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CachedToken")
            .field("version", &self.version)
            .field("client_id", &self.client_id)
            .field("access_token", &"[REDACTED]")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("expires_at_unix_secs", &self.expires_at_unix_secs)
            .field("scopes", &self.scopes)
            .finish()
    }
}

/// Errors produced while signing in, caching tokens, or refreshing them.
#[derive(Debug, Error)]
pub enum AuthError {
    /// No cached authorization exists.
    #[error("No cached Spotify authorization was found. Sign in first.")]
    NotAuthenticated,
    /// The cache was created for another Spotify application.
    #[error("The cached Spotify authorization belongs to a different Client ID. Sign in again.")]
    ClientIdMismatch,
    /// The token lacks a scope needed by OxyTune.
    #[error("The cached Spotify authorization is missing required permissions: {missing}. Sign in again.")]
    MissingScopes { missing: String },
    /// The refresh token was rejected or is absent.
    #[error("The Spotify authorization is no longer valid. Sign in again.")]
    ReauthenticationRequired,
    /// An OAuth or endpoint setting is unusable.
    #[error("Invalid OxyTune authorization configuration: {0}")]
    Configuration(String),
    /// A token cache file could not be read, written, or removed.
    #[error("Could not access the token cache at {path}: {source}")]
    CacheIo {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// A cache file did not contain OxyTune's token JSON.
    #[error("The token cache at {path} is invalid: {reason}. Sign in again with --force.")]
    InvalidCache { path: PathBuf, reason: String },
    /// The loopback listener could not bind its redirect address.
    #[error("Could not start the local sign-in listener on {address}: {source}")]
    CallbackBind {
        address: SocketAddr,
        #[source]
        source: std::io::Error,
    },
    /// The loopback callback was malformed or unrelated to this sign-in.
    #[error("The sign-in callback failed: {0}")]
    Callback(String),
    /// No valid callback arrived in time.
    #[error("Sign-in timed out while waiting for the browser callback. Try again.")]
    LoginTimedOut,
    /// Spotify returned an OAuth error to the browser callback.
    #[error("Spotify refused the sign-in request: {0}")]
    AuthorizationDenied(String),
    /// A callback carried a different OAuth state value.
    #[error("The sign-in callback did not match this OxyTune sign-in session.")]
    StateMismatch,
    /// Spotify rejected a token exchange or refresh request.
    #[error("Spotify rejected the token request: {0}")]
    TokenRequestRejected(String),
    /// Spotify's token service could not be reached or is temporarily unavailable.
    #[error("Spotify's token service is unavailable: {0}")]
    TokenServiceUnavailable(String),
    /// A non-quota HTTP 429 persisted after the automatic retry budget.
    #[error("Spotify rate-limited the token request (HTTP 429), and the automatic retry budget is exhausted. Wait for the Retry-After period ({0}), then try again.")]
    RateLimited(RetryAfter),
    /// The Personal API quota for the developer account is exhausted.
    #[error("This feature is temporarily unavailable: Spotify's Personal API quota is exhausted for this developer account. Do not retry automatically; wait for the Retry-After period ({0}) and try again later.")]
    QuotaExceeded(RetryAfter),
    /// Spotify returned a malformed token response.
    #[error("Spotify's token response was invalid: {0}")]
    InvalidTokenResponse(String),
}

/// A successful sign-in, safe to display or log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginSummary {
    /// Where the token was saved.
    pub cache_path: PathBuf,
    /// The access token expiry as a Unix timestamp in seconds.
    pub expires_at_unix_secs: i64,
    /// Permissions Spotify granted.
    pub scopes: Vec<String>,
}

/// Owns Spotify sign-in, refresh, and the on-disk token cache.
#[derive(Clone)]
pub struct Authenticator {
    config: AuthConfig,
    http: Client,
    refresh_lock: Arc<Mutex<()>>,
}

impl Authenticator {
    /// Builds an authenticator from the supplied configuration.
    pub fn new(mut config: AuthConfig) -> Result<Self, AuthError> {
        config.client_id = config.client_id.trim().to_owned();
        config.redirect_uri = config.redirect_uri.trim().to_owned();
        config.auth_base_url = with_trailing_slash(config.auth_base_url.trim());
        config.api_base_url = with_trailing_slash(config.api_base_url.trim());

        if config.client_id.is_empty() {
            return Err(AuthError::Configuration(
                "the Spotify Client ID is empty".to_owned(),
            ));
        }
        if config.redirect_uri.is_empty() {
            return Err(AuthError::Configuration(
                "the redirect URI is empty".to_owned(),
            ));
        }
        RedirectTarget::parse(&config.redirect_uri)?;

        let http = Client::builder()
            .timeout(TOKEN_HTTP_TIMEOUT)
            .user_agent(concat!("OxyTune/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|error| {
                AuthError::Configuration(format!("could not create the HTTP client: {error}"))
            })?;

        Ok(Self {
            config,
            http,
            refresh_lock: Arc::new(Mutex::new(())),
        })
    }

    /// The token cache path used by this authenticator.
    pub fn cache_path(&self) -> &Path {
        &self.config.cache_path
    }

    /// The configured Spotify Web API base URL, including its trailing slash.
    pub fn api_base_url(&self) -> &str {
        &self.config.api_base_url
    }

    /// Shared HTTP client for small Web API requests: connection pooling and
    /// the configured timeout/user-agent without constructing a new client.
    pub(crate) fn http_client(&self) -> &Client {
        &self.http
    }

    /// The configured Spotify application Client ID.
    pub fn client_id(&self) -> &str {
        &self.config.client_id
    }

    /// Creates a loopback listener and the authorization URL for a new sign-in.
    ///
    /// The returned [`PendingLogin`] owns the listener. Its
    /// [`PendingLogin::authorization_url`] should be opened in a browser before
    /// awaiting [`PendingLogin::wait_for_authorization`].
    pub async fn start_login(&self) -> Result<PendingLogin, AuthError> {
        let redirect = RedirectTarget::parse(&self.config.redirect_uri)?;
        let oauth = RSpotifyOAuth {
            redirect_uri: self.config.redirect_uri.clone(),
            scopes: required_scopes(),
            ..Default::default()
        };
        let mut client = AuthCodePkceSpotify::with_config(
            Credentials::new_pkce(&self.config.client_id),
            oauth,
            self.rspotify_config(),
        );
        let authorization_url = client.get_authorize_url(None).map_err(|error| {
            AuthError::Configuration(format!("could not build the authorization URL: {error}"))
        })?;
        let state = client.oauth.state.clone();
        let verifier = client.verifier.clone().ok_or_else(|| {
            AuthError::Configuration("rspotify did not generate a PKCE verifier".to_owned())
        })?;

        let listener = TcpListener::bind(redirect.socket_addr)
            .await
            .map_err(|source| AuthError::CallbackBind {
                address: redirect.socket_addr,
                source,
            })?;

        Ok(PendingLogin {
            authenticator: self.clone(),
            listener,
            redirect,
            state,
            verifier,
            authorization_url,
        })
    }

    /// Loads a valid access token, refreshing it shortly before expiry.
    ///
    /// Refresh is serialized within the process and the updated token is saved
    /// before it is returned.
    pub async fn access_token(&self) -> Result<AccessToken, AuthError> {
        let cached = self.load_validated_token()?;
        if !cached.is_within_refresh_margin(now_unix_secs()) {
            return Ok(AccessToken(cached.access_token));
        }

        let _guard = self.refresh_lock.lock().await;
        // Another caller may have refreshed while this caller waited for the lock.
        let cached = self.load_validated_token()?;
        if !cached.is_within_refresh_margin(now_unix_secs()) {
            return Ok(AccessToken(cached.access_token));
        }

        let refreshed = self.refresh(&cached).await?;
        Ok(AccessToken(refreshed.access_token))
    }

    /// Forces a refresh, even when the cached access token has not expired yet.
    ///
    /// This is used once after a Spotify Web API `401 Unauthorized` response.
    pub async fn refresh_after_unauthorized(&self) -> Result<AccessToken, AuthError> {
        let _guard = self.refresh_lock.lock().await;
        let cached = self.load_validated_token()?;
        let refreshed = self.refresh(&cached).await?;
        Ok(AccessToken(refreshed.access_token))
    }

    /// Builds an rspotify Web API client carrying the given access token.
    pub(crate) fn api_client(&self, access_token: &AccessToken) -> AuthCodePkceSpotify {
        let token = Token {
            access_token: access_token.0.clone(),
            expires_at: None,
            ..Default::default()
        };
        let oauth = RSpotifyOAuth {
            redirect_uri: self.config.redirect_uri.clone(),
            ..Default::default()
        };
        AuthCodePkceSpotify::from_token_with_config(
            token,
            Credentials::new_pkce(&self.config.client_id),
            oauth,
            self.rspotify_config(),
        )
    }

    fn rspotify_config(&self) -> RSpotifyConfig {
        RSpotifyConfig {
            api_base_url: self.config.api_base_url.clone(),
            auth_base_url: self.config.auth_base_url.clone(),
            token_cached: false,
            token_refreshing: false,
            ..Default::default()
        }
    }

    fn token_url(&self) -> String {
        format!("{}api/token", self.config.auth_base_url)
    }

    fn load_validated_token(&self) -> Result<CachedToken, AuthError> {
        let token = self
            .load_cached_token()?
            .ok_or(AuthError::NotAuthenticated)?;
        if token.version != CACHE_VERSION {
            return Err(AuthError::InvalidCache {
                path: self.config.cache_path.clone(),
                reason: format!("unsupported cache version {}", token.version),
            });
        }
        if token.client_id != self.config.client_id {
            return Err(AuthError::ClientIdMismatch);
        }
        let missing = token.missing_required_scopes();
        if !missing.is_empty() {
            return Err(AuthError::MissingScopes {
                missing: missing.join(", "),
            });
        }
        Ok(token)
    }

    fn load_cached_token(&self) -> Result<Option<CachedToken>, AuthError> {
        let bytes = match fs::read(&self.config.cache_path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(AuthError::CacheIo {
                    path: self.config.cache_path.clone(),
                    source,
                })
            }
        };

        let decoded = decode_token_cache(&bytes).map_err(|reason| AuthError::InvalidCache {
            path: self.config.cache_path.clone(),
            reason,
        })?;
        serde_json::from_slice(&decoded)
            .map(Some)
            .map_err(|error| AuthError::InvalidCache {
                path: self.config.cache_path.clone(),
                reason: error.to_string(),
            })
    }

    fn save_cached_token(&self, token: &CachedToken) -> Result<(), AuthError> {
        let path = &self.config.cache_path;
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        #[cfg(unix)]
        let parent_existed = parent.exists();
        fs::create_dir_all(parent).map_err(|source| AuthError::CacheIo {
            path: path.clone(),
            source,
        })?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // Tighten the directory only when OxyTune created it. Do not change
            // permissions on a pre-existing directory chosen by the user.
            if !parent_existed {
                fs::set_permissions(parent, fs::Permissions::from_mode(0o700)).map_err(
                    |source| AuthError::CacheIo {
                        path: path.clone(),
                        source,
                    },
                )?;
            }
        }

        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("token.json");
        let temp_path = parent.join(format!(".{file_name}.{}.tmp", std::process::id()));
        if temp_path.exists() {
            let _ = fs::remove_file(&temp_path);
        }

        let serialized =
            serde_json::to_vec_pretty(token).map_err(|error| AuthError::InvalidCache {
                path: path.clone(),
                reason: format!("could not serialize the token cache: {error}"),
            })?;
        let serialized =
            encode_token_cache(&serialized).map_err(|reason| AuthError::InvalidCache {
                path: path.clone(),
                reason,
            })?;

        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&temp_path)
            .map_err(|source| AuthError::CacheIo {
                path: temp_path.clone(),
                source,
            })?;
        let write_result = file
            .write_all(&serialized)
            .and_then(|_| file.write_all(b"\n"))
            .and_then(|_| file.sync_all());
        drop(file);
        if let Err(source) = write_result {
            let _ = fs::remove_file(&temp_path);
            return Err(AuthError::CacheIo {
                path: path.clone(),
                source,
            });
        }

        replace_file(&temp_path, path).map_err(|source| {
            let _ = fs::remove_file(&temp_path);
            AuthError::CacheIo {
                path: path.clone(),
                source,
            }
        })
    }

    fn remove_cached_token(&self) {
        match fs::remove_file(&self.config.cache_path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => tracing::warn!(
                path = %self.config.cache_path.display(),
                error = %error,
                "Could not remove an invalid token cache"
            ),
        }
    }

    async fn exchange_code(&self, code: &str, verifier: &str) -> Result<LoginSummary, AuthError> {
        let _guard = self.refresh_lock.lock().await;
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &self.config.redirect_uri),
            ("client_id", &self.config.client_id),
            ("code_verifier", verifier),
        ];
        let response = match self.request_token(&form).await {
            Ok(response) => response,
            Err(AuthError::ReauthenticationRequired) => {
                return Err(AuthError::TokenRequestRejected(
                    "the authorization code was rejected (invalid_grant); start sign-in again"
                        .to_owned(),
                ))
            }
            Err(error) => return Err(error),
        };

        let expires_in = validated_expiry(&response)?;
        let access_token = response.access_token.ok_or_else(|| {
            AuthError::InvalidTokenResponse("the access_token field is missing".to_owned())
        })?;
        let refresh_token = response
            .refresh_token
            .filter(|token| !token.is_empty())
            .ok_or_else(|| {
                AuthError::InvalidTokenResponse(
                    "the token response did not include a refresh token".to_owned(),
                )
            })?;
        let scopes = normalize_scopes(
            response
                .scope
                .as_deref()
                .map(split_scopes)
                .filter(|scopes| !scopes.is_empty())
                .unwrap_or_else(|| {
                    REQUIRED_SCOPES
                        .iter()
                        .map(|scope| (*scope).to_owned())
                        .collect()
                }),
        );
        let missing = missing_required_scopes(&scopes);
        if !missing.is_empty() {
            return Err(AuthError::MissingScopes {
                missing: missing.join(", "),
            });
        }

        let expires_at_unix_secs = now_unix_secs().saturating_add(expires_in);
        let token = CachedToken {
            version: CACHE_VERSION,
            client_id: self.config.client_id.clone(),
            access_token,
            refresh_token: Some(refresh_token),
            expires_at_unix_secs,
            scopes,
        };
        self.save_cached_token(&token)?;

        Ok(LoginSummary {
            cache_path: self.config.cache_path.clone(),
            expires_at_unix_secs,
            scopes: token.scopes,
        })
    }

    async fn refresh(&self, current: &CachedToken) -> Result<CachedToken, AuthError> {
        let refresh_token = current
            .refresh_token
            .as_deref()
            .filter(|token| !token.is_empty())
            .ok_or(AuthError::ReauthenticationRequired)?;
        let form = [
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", &self.config.client_id),
        ];
        let response = match self.request_token(&form).await {
            Ok(response) => response,
            Err(AuthError::ReauthenticationRequired) => {
                // Spotify explicitly rejected the refresh token. Keeping it would
                // only make every future launch fail the same way.
                self.remove_cached_token();
                return Err(AuthError::ReauthenticationRequired);
            }
            Err(error) => return Err(error),
        };

        let expires_in = validated_expiry(&response)?;
        let access_token = response.access_token.ok_or_else(|| {
            AuthError::InvalidTokenResponse("the access_token field is missing".to_owned())
        })?;
        let rotated_refresh_token = response.refresh_token.filter(|token| !token.is_empty());
        let scopes = match response.scope.as_deref().map(split_scopes) {
            Some(scopes) if !scopes.is_empty() => normalize_scopes(scopes),
            _ => current.scopes.clone(),
        };
        let missing = missing_required_scopes(&scopes);
        if !missing.is_empty() {
            self.remove_cached_token();
            return Err(AuthError::MissingScopes {
                missing: missing.join(", "),
            });
        }

        let refreshed = CachedToken {
            version: CACHE_VERSION,
            client_id: self.config.client_id.clone(),
            access_token,
            refresh_token: rotated_refresh_token.or_else(|| current.refresh_token.clone()),
            expires_at_unix_secs: now_unix_secs().saturating_add(expires_in),
            scopes,
        };
        self.save_cached_token(&refreshed)?;
        Ok(refreshed)
    }

    async fn request_token(&self, form: &[(&str, &str)]) -> Result<TokenResponse, AuthError> {
        let mut rate_limit_retries = 0_u32;

        loop {
            let response = self
                .http
                .post(self.token_url())
                .form(form)
                .send()
                .await
                .map_err(|error| AuthError::TokenServiceUnavailable(error.to_string()))?;
            let status = response.status();
            let retry_after = from_headers(response.headers());
            let body = response
                .text()
                .await
                .map_err(|error| AuthError::TokenServiceUnavailable(error.to_string()))?;

            if status == StatusCode::TOO_MANY_REQUESTS {
                let parsed_error = parse_api_error(&body);
                if is_quota_exceeded(&parsed_error) {
                    return Err(AuthError::QuotaExceeded(retry_after));
                }
                if rate_limit_retries < MAX_RATE_LIMIT_RETRIES {
                    let delay = retry_after.delay();
                    rate_limit_retries += 1;
                    tracing::warn!(
                        retry = rate_limit_retries,
                        delay_seconds = delay.as_secs(),
                        "Spotify rate-limited the token request; waiting before retrying"
                    );
                    tokio::time::sleep(delay).await;
                    continue;
                }
                return Err(AuthError::RateLimited(retry_after));
            }

            if !status.is_success() {
                let error_body = serde_json::from_str::<TokenErrorBody>(&body).unwrap_or_default();
                let code = error_body
                    .error
                    .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
                if code == "invalid_grant" {
                    return Err(AuthError::ReauthenticationRequired);
                }
                let detail = match error_body.error_description {
                    Some(description) if !description.is_empty() => {
                        format!("{code}: {description}")
                    }
                    _ => code,
                };
                if status.is_server_error() {
                    return Err(AuthError::TokenServiceUnavailable(detail));
                }
                return Err(AuthError::TokenRequestRejected(detail));
            }

            return serde_json::from_str::<TokenResponse>(&body).map_err(|error| {
                AuthError::InvalidTokenResponse(format!(
                    "could not parse the JSON response: {error}"
                ))
            });
        }
    }
}

/// A started browser sign-in whose loopback callback listener is bound.
///
/// Dropping this value closes the listener without exchanging a token.
pub struct PendingLogin {
    authenticator: Authenticator,
    listener: TcpListener,
    redirect: RedirectTarget,
    state: String,
    verifier: String,
    authorization_url: String,
}

impl PendingLogin {
    /// The Spotify authorization URL to open in the user's browser.
    pub fn authorization_url(&self) -> &str {
        &self.authorization_url
    }

    /// The exact redirect URI this sign-in expects.
    pub fn redirect_uri(&self) -> &str {
        &self.authenticator.config.redirect_uri
    }

    /// Waits for the browser callback, exchanges the code, and saves the token.
    pub async fn wait_for_authorization(self) -> Result<LoginSummary, AuthError> {
        let code = receive_callback(
            self.listener,
            &self.redirect,
            &self.state,
            self.authenticator.config.login_timeout,
        )
        .await?;
        self.authenticator
            .exchange_code(&code, &self.verifier)
            .await
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    token_type: Option<String>,
    scope: Option<String>,
    expires_in: Option<i64>,
    refresh_token: Option<String>,
}

#[derive(Default, Deserialize)]
struct TokenErrorBody {
    error: Option<String>,
    error_description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RedirectTarget {
    socket_addr: SocketAddr,
    path: String,
}

/// Checks that a redirect URI is an HTTP loopback address with an explicit port.
pub fn validate_redirect_uri(redirect_uri: &str) -> Result<(), AuthError> {
    RedirectTarget::parse(redirect_uri).map(|_| ())
}

impl RedirectTarget {
    fn parse(redirect_uri: &str) -> Result<Self, AuthError> {
        let url = Url::parse(redirect_uri).map_err(|error| {
            AuthError::Configuration(format!("the redirect URI is not a valid URL: {error}"))
        })?;
        if url.scheme() != "http" {
            return Err(AuthError::Configuration(
                "the redirect URI must use http on a loopback address".to_owned(),
            ));
        }
        if !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(AuthError::Configuration(
                "the redirect URI must not contain credentials, a query, or a fragment".to_owned(),
            ));
        }

        let ip =
            match url.host() {
                Some(Host::Ipv4(ip)) => IpAddr::V4(ip),
                Some(Host::Ipv6(ip)) => IpAddr::V6(ip),
                _ => return Err(AuthError::Configuration(
                    "the redirect URI must use an explicit loopback IP address such as 127.0.0.1"
                        .to_owned(),
                )),
            };
        if !ip.is_loopback() {
            return Err(AuthError::Configuration(
                "the redirect URI must point to a loopback address".to_owned(),
            ));
        }
        let port = url.port().ok_or_else(|| {
            AuthError::Configuration(
                "the redirect URI must include an explicit port, for example ".to_owned()
                    + DEFAULT_REDIRECT_URI,
            )
        })?;

        Ok(Self {
            socket_addr: SocketAddr::new(ip, port),
            path: url.path().to_owned(),
        })
    }
}

async fn receive_callback(
    listener: TcpListener,
    redirect: &RedirectTarget,
    expected_state: &str,
    timeout: Duration,
) -> Result<String, AuthError> {
    let deadline = Instant::now() + timeout;

    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(AuthError::LoginTimedOut);
        }
        let (mut stream, _) = match tokio::time::timeout(remaining, listener.accept()).await {
            Ok(Ok(connection)) => connection,
            Ok(Err(error)) => return Err(AuthError::Callback(error.to_string())),
            Err(_) => return Err(AuthError::LoginTimedOut),
        };

        let request_deadline = deadline.min(Instant::now() + CALLBACK_CONNECTION_TIMEOUT);
        let request = match read_callback_request(&mut stream, request_deadline).await {
            Ok(request) => request,
            Err(_) => {
                let _ = write_callback_response(&mut stream, 400, FAILED_PAGE).await;
                continue;
            }
        };

        let callback = interpret_callback_request(&request, redirect, expected_state);
        let _ = write_callback_response(&mut stream, callback.status, callback.page).await;
        match callback.outcome {
            CallbackOutcome::Finished(result) => return result,
            CallbackOutcome::Ignore => continue,
        }
    }
}

struct CallbackRequest {
    method: String,
    target: String,
}

async fn read_callback_request(
    stream: &mut TcpStream,
    deadline: Instant,
) -> Result<CallbackRequest, AuthError> {
    let mut buffer = Vec::with_capacity(1024);
    let mut chunk = [0_u8; 1024];
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(AuthError::LoginTimedOut);
        }
        let read = tokio::time::timeout(remaining, stream.read(&mut chunk))
            .await
            .map_err(|_| AuthError::LoginTimedOut)?
            .map_err(|error| AuthError::Callback(error.to_string()))?;
        if read == 0 {
            return Err(AuthError::Callback(
                "the browser closed the callback connection before sending a request".to_owned(),
            ));
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.windows(4).any(|window| window == b"\r\n\r\n")
            || buffer.windows(2).any(|window| window == b"\n\n")
        {
            break;
        }
        if buffer.len() > MAX_CALLBACK_HEAD {
            return Err(AuthError::Callback(
                "the browser callback headers were too large".to_owned(),
            ));
        }
    }

    let head = String::from_utf8_lossy(&buffer);
    let mut parts = head.lines().next().unwrap_or_default().split_whitespace();
    let method = parts
        .next()
        .ok_or_else(|| AuthError::Callback("the callback request line was empty".to_owned()))?
        .to_owned();
    let target = parts
        .next()
        .ok_or_else(|| AuthError::Callback("the callback request had no target".to_owned()))?
        .to_owned();
    Ok(CallbackRequest { method, target })
}

struct CallbackInterpretation {
    status: u16,
    page: &'static str,
    outcome: CallbackOutcome,
}

enum CallbackOutcome {
    Finished(Result<String, AuthError>),
    Ignore,
}

fn interpret_callback_request(
    request: &CallbackRequest,
    redirect: &RedirectTarget,
    expected_state: &str,
) -> CallbackInterpretation {
    if request.method != "GET" {
        return CallbackInterpretation {
            status: 405,
            page: FAILED_PAGE,
            outcome: CallbackOutcome::Ignore,
        };
    }

    let parsed = Url::parse(&format!("http://127.0.0.1{}", request.target));
    let Ok(parsed) = parsed else {
        return CallbackInterpretation {
            status: 400,
            page: FAILED_PAGE,
            outcome: CallbackOutcome::Ignore,
        };
    };

    if parsed.path() != redirect.path {
        // Browsers may request /favicon.ico after the callback. Leave the
        // listener open for the real redirect.
        return CallbackInterpretation {
            status: 404,
            page: NOT_FOUND_PAGE,
            outcome: CallbackOutcome::Ignore,
        };
    }

    let parameters: Vec<(String, String)> = parsed.query_pairs().into_owned().collect();
    let parameter = |name: &str| {
        parameters
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    };

    if parameter("state") != Some(expected_state) {
        // Ignore a mismatched callback so another local process cannot abort
        // the in-progress login. CSRF is still rejected.
        return CallbackInterpretation {
            status: 400,
            page: FAILED_PAGE,
            outcome: CallbackOutcome::Ignore,
        };
    }

    if let Some(error) = parameter("error") {
        let description = parameter("error_description")
            .filter(|description| !description.is_empty())
            .map(|description| format!("{error}: {description}"))
            .unwrap_or_else(|| error.to_owned());
        return CallbackInterpretation {
            status: 400,
            page: FAILED_PAGE,
            outcome: CallbackOutcome::Finished(Err(AuthError::AuthorizationDenied(description))),
        };
    }

    match parameter("code").filter(|code| !code.is_empty()) {
        Some(code) => CallbackInterpretation {
            status: 200,
            page: SUCCESS_PAGE,
            outcome: CallbackOutcome::Finished(Ok(code.to_owned())),
        },
        None => CallbackInterpretation {
            status: 400,
            page: FAILED_PAGE,
            outcome: CallbackOutcome::Finished(Err(AuthError::Callback(
                "the Spotify redirect did not include an authorization code".to_owned(),
            ))),
        },
    }
}

async fn write_callback_response(
    stream: &mut TcpStream,
    status: u16,
    page: &'static str,
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Internal Server Error",
    };
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         Referrer-Policy: no-referrer\r\n\
         Connection: close\r\n\r\n{page}",
        page.len()
    );
    stream.write_all(response.as_bytes()).await?;
    stream.shutdown().await
}

fn required_scopes() -> HashSet<String> {
    REQUIRED_SCOPES
        .iter()
        .map(|scope| (*scope).to_owned())
        .collect()
}

fn missing_required_scopes(scopes: &[String]) -> Vec<&'static str> {
    REQUIRED_SCOPES
        .iter()
        .copied()
        .filter(|required| !scopes.iter().any(|granted| granted == required))
        .collect()
}

fn split_scopes(scope: &str) -> Vec<String> {
    scope.split_whitespace().map(str::to_owned).collect()
}

fn normalize_scopes(mut scopes: Vec<String>) -> Vec<String> {
    scopes.sort_unstable();
    scopes.dedup();
    scopes
}

fn validated_expiry(response: &TokenResponse) -> Result<i64, AuthError> {
    if let Some(token_type) = &response.token_type {
        if !token_type.eq_ignore_ascii_case("bearer") {
            return Err(AuthError::InvalidTokenResponse(format!(
                "unexpected token type {token_type:?}"
            )));
        }
    }
    let expires_in = response.expires_in.unwrap_or(3600);
    if expires_in <= 0 {
        return Err(AuthError::InvalidTokenResponse(
            "expires_in must be a positive number of seconds".to_owned(),
        ));
    }
    Ok(expires_in)
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

fn with_trailing_slash(value: &str) -> String {
    if value.ends_with('/') {
        value.to_owned()
    } else {
        format!("{value}/")
    }
}

const TOKEN_CACHE_MAGIC: &[u8] = b"OXYTUNE1";

fn encode_token_cache(plain: &[u8]) -> Result<Vec<u8>, String> {
    #[cfg(windows)]
    {
        let protected = dpapi_protect(plain)?;
        let mut encoded = TOKEN_CACHE_MAGIC.to_vec();
        encoded.extend_from_slice(&protected);
        Ok(encoded)
    }
    #[cfg(not(windows))]
    {
        Ok(plain.to_vec())
    }
}

fn decode_token_cache(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if let Some(protected) = bytes.strip_prefix(TOKEN_CACHE_MAGIC) {
        #[cfg(windows)]
        {
            return dpapi_unprotect(protected);
        }
        #[cfg(not(windows))]
        {
            let _ = protected;
            return Err("this token cache was protected on Windows".to_owned());
        }
    }
    Ok(bytes.to_vec())
}

fn replace_file(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        if to.exists() {
            let backup = to.with_extension("json.bak");
            let _ = fs::remove_file(&backup);
            fs::rename(to, &backup)?;
            match fs::rename(from, to) {
                Ok(()) => {
                    let _ = fs::remove_file(&backup);
                    Ok(())
                }
                Err(error) => {
                    let _ = fs::rename(&backup, to);
                    Err(error)
                }
            }
        } else {
            fs::rename(from, to)
        }
    }
    #[cfg(not(windows))]
    {
        fs::rename(from, to)
    }
}

#[cfg(windows)]
fn dpapi_protect(plain: &[u8]) -> Result<Vec<u8>, String> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: plain.len() as u32,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        // SAFETY: `plain` stays alive for the call; DPAPI allocates `output`
        // with LocalAlloc and we copy then LocalFree it.
        CryptProtectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .map_err(|error| format!("could not protect the token cache: {error}"))?;
        let protected = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as _)));
        Ok(protected)
    }
}

#[cfg(windows)]
fn dpapi_unprotect(protected: &[u8]) -> Result<Vec<u8>, String> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: protected.len() as u32,
        pbData: protected.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        // SAFETY: `protected` stays alive for the call; DPAPI allocates
        // `output` with LocalAlloc and we copy then LocalFree it.
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .map_err(|error| format!("could not unprotect the token cache: {error}"))?;
        let plain = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as _)));
        Ok(plain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{MockResponse, MockServer};
    use serde_json::json;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use tempfile::TempDir;

    struct Fixture {
        _temp: TempDir,
        config: AuthConfig,
        cache_path: PathBuf,
    }

    fn fixture() -> Fixture {
        let temp = tempfile::tempdir().expect("temporary directory");
        let cache_path = temp.path().join("nested").join("token.json");
        let config = AuthConfig::new(
            "test-client-id",
            "http://127.0.0.1:8888/callback",
            &cache_path,
        )
        .with_login_timeout(Duration::from_secs(5));
        Fixture {
            _temp: temp,
            config,
            cache_path,
        }
    }

    fn cached_token(expires_at_unix_secs: i64, refresh_token: Option<&str>) -> CachedToken {
        CachedToken {
            version: CACHE_VERSION,
            client_id: "test-client-id".to_owned(),
            access_token: "old-access-token".to_owned(),
            refresh_token: refresh_token.map(str::to_owned),
            expires_at_unix_secs,
            scopes: REQUIRED_SCOPES
                .iter()
                .map(|scope| (*scope).to_owned())
                .collect(),
        }
    }

    #[test]
    fn redirect_target_requires_an_explicit_loopback_port() {
        let target = RedirectTarget::parse("http://127.0.0.1:8888/callback").unwrap();
        assert_eq!(target.socket_addr, "127.0.0.1:8888".parse().unwrap());
        assert_eq!(target.path, "/callback");

        for invalid in [
            "https://127.0.0.1:8888/callback",
            "http://localhost:8888/callback",
            "http://127.0.0.1/callback",
            "http://192.168.1.2:8888/callback",
            "http://127.0.0.1:8888/callback?code=injected",
        ] {
            assert!(RedirectTarget::parse(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn callback_request_validation_handles_success_errors_and_noise() {
        let redirect = RedirectTarget::parse("http://127.0.0.1:8888/callback").unwrap();
        let request = |target: &str| CallbackRequest {
            method: "GET".to_owned(),
            target: target.to_owned(),
        };

        let success = interpret_callback_request(
            &request("/callback?code=abc123&state=expected"),
            &redirect,
            "expected",
        );
        assert_eq!(success.status, 200);
        let code = match success.outcome {
            CallbackOutcome::Finished(Ok(code)) => code,
            _ => panic!("expected authorization code"),
        };
        assert_eq!(code, "abc123");

        let denied = interpret_callback_request(
            &request(
                "/callback?error=access_denied&error_description=User%20refused&state=expected",
            ),
            &redirect,
            "expected",
        );
        assert!(matches!(
            denied.outcome,
            CallbackOutcome::Finished(Err(AuthError::AuthorizationDenied(_)))
        ));

        let wrong_state = interpret_callback_request(
            &request("/callback?code=abc123&state=wrong"),
            &redirect,
            "expected",
        );
        assert!(matches!(wrong_state.outcome, CallbackOutcome::Ignore));

        let favicon = interpret_callback_request(&request("/favicon.ico"), &redirect, "expected");
        assert_eq!(favicon.status, 404);
        assert!(matches!(favicon.outcome, CallbackOutcome::Ignore));
    }

    #[test]
    fn cache_round_trip_redacts_secrets_and_never_writes_a_plaintext_debug_value() {
        let fixture = fixture();
        let auth = Authenticator::new(fixture.config).unwrap();
        let token = cached_token(now_unix_secs() + 3600, Some("refresh-secret"));
        auth.save_cached_token(&token).unwrap();
        let loaded = auth.load_cached_token().unwrap().unwrap();
        assert_eq!(loaded, token);

        let debug = format!("{loaded:?}");
        assert!(!debug.contains("old-access-token"));
        assert!(!debug.contains("refresh-secret"));
        assert!(debug.contains("[REDACTED]"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&fixture.cache_path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[tokio::test]
    async fn interactive_login_exchanges_pkce_code_and_caches_the_token() {
        let fixture = fixture();
        let server = MockServer::start(|request| {
            assert_eq!(request.method, "POST");
            assert_eq!(request.path, "/api/token");
            assert!(request.body.contains("grant_type=authorization_code"));
            assert!(request.body.contains("code=good-code"));
            assert!(request.body.contains("client_id=test-client-id"));
            assert!(request.body.contains("code_verifier="));
            assert!(!request.body.contains("client_secret"));
            MockResponse::json(
                200,
                json!({
                    "access_token": "access-1",
                    "token_type": "Bearer",
                    "scope": "streaming playlist-read-private",
                    "expires_in": 3600,
                    "refresh_token": "refresh-1"
                }),
            )
        })
        .await;
        // Find an available loopback port, then build a config whose redirect
        // target and callback both use it.
        let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);
        let redirect_uri = format!("http://127.0.0.1:{port}/callback");
        let auth_config = AuthConfig::new("test-client-id", &redirect_uri, &fixture.cache_path)
            .with_login_timeout(Duration::from_secs(5))
            .with_endpoints(server.base_url(), config_api_url(&server));
        let auth = Authenticator::new(auth_config).unwrap();

        let pending = auth.start_login().await.unwrap();
        let url = Url::parse(pending.authorization_url()).unwrap();
        let query: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(
            url.origin().ascii_serialization(),
            server.base_url().trim_end_matches('/')
        );
        assert_eq!(
            query.get("client_id").map(String::as_str),
            Some("test-client-id")
        );
        assert_eq!(query.get("response_type").map(String::as_str), Some("code"));
        assert_eq!(
            query.get("code_challenge_method").map(String::as_str),
            Some("S256")
        );
        assert!(query
            .get("code_challenge")
            .is_some_and(|value| !value.is_empty()));
        let scope = query.get("scope").unwrap();
        for required in REQUIRED_SCOPES {
            assert!(scope.split(' ').any(|candidate| candidate == *required));
        }
        let state = query.get("state").cloned().unwrap();
        assert_eq!(
            query.get("redirect_uri").map(String::as_str),
            Some(redirect_uri.as_str())
        );

        let callback_url = format!("{redirect_uri}?code=good-code&state={state}");
        let callback_client = reqwest::Client::new();
        let (summary, page) = tokio::join!(
            pending.wait_for_authorization(),
            callback_client.get(callback_url).send()
        );
        let summary = summary.unwrap();
        let page = page.unwrap();
        assert_eq!(page.status(), 200);
        assert!(page.text().await.unwrap().contains("OxyTune is authorized"));
        assert!(summary.cache_path.ends_with("token.json"));
        assert!(summary.scopes.contains(&"streaming".to_owned()));

        let cache: serde_json::Value = serde_json::from_slice(
            &decode_token_cache(&fs::read(&fixture.cache_path).unwrap()).unwrap(),
        )
        .unwrap();
        assert_eq!(cache["access_token"], "access-1");
        assert_eq!(cache["refresh_token"], "refresh-1");
        assert_eq!(cache["client_id"], "test-client-id");
    }

    #[tokio::test]
    async fn refresh_keeps_the_old_refresh_token_when_spotify_omits_a_replacement() {
        let fixture = fixture();
        let server = MockServer::start(|request| {
            assert_eq!(request.path, "/api/token");
            assert!(request.body.contains("grant_type=refresh_token"));
            assert!(request.body.contains("refresh_token=refresh-old"));
            assert!(request.body.contains("client_id=test-client-id"));
            assert!(!request.body.contains("client_secret"));
            MockResponse::json(
                200,
                json!({
                    "access_token": "access-new",
                    "token_type": "Bearer",
                    "expires_in": 3600
                }),
            )
        })
        .await;
        let auth =
            Authenticator::new(with_mock_endpoints(fixture.config.clone(), &server)).unwrap();
        auth.save_cached_token(&cached_token(now_unix_secs() + 10, Some("refresh-old")))
            .unwrap();

        let access = auth.access_token().await.unwrap();
        assert_eq!(access.expose(), "access-new");
        let saved = auth.load_cached_token().unwrap().unwrap();
        assert_eq!(saved.refresh_token.as_deref(), Some("refresh-old"));
        assert_eq!(saved.scopes.len(), REQUIRED_SCOPES.len());
        assert!(saved.expires_at_unix_secs > now_unix_secs() + 3000);
    }

    #[tokio::test]
    async fn refresh_stores_a_rotated_refresh_token() {
        let fixture = fixture();
        let server = MockServer::start(|_| {
            MockResponse::json(
                200,
                json!({
                    "access_token": "access-rotated",
                    "token_type": "Bearer",
                    "expires_in": 3600,
                    "scope": "playlist-read-private streaming",
                    "refresh_token": "refresh-new"
                }),
            )
        })
        .await;
        let auth =
            Authenticator::new(with_mock_endpoints(fixture.config.clone(), &server)).unwrap();
        auth.save_cached_token(&cached_token(now_unix_secs() + 10, Some("refresh-old")))
            .unwrap();

        auth.access_token().await.unwrap();
        let saved = auth.load_cached_token().unwrap().unwrap();
        assert_eq!(saved.refresh_token.as_deref(), Some("refresh-new"));
        assert_eq!(saved.access_token, "access-rotated");
    }

    #[tokio::test]
    async fn invalid_grant_removes_the_cache_and_asks_for_a_new_sign_in() {
        let fixture = fixture();
        let server = MockServer::start(|_| {
            MockResponse::json(
                400,
                json!({"error": "invalid_grant", "error_description": "Refresh token revoked"}),
            )
        })
        .await;
        let auth =
            Authenticator::new(with_mock_endpoints(fixture.config.clone(), &server)).unwrap();
        auth.save_cached_token(&cached_token(now_unix_secs() + 10, Some("refresh-old")))
            .unwrap();

        let error = auth.access_token().await.unwrap_err();
        assert!(matches!(error, AuthError::ReauthenticationRequired));
        assert!(!fixture.cache_path.exists());
    }

    #[tokio::test]
    async fn temporary_token_service_failure_preserves_the_cache() {
        let fixture = fixture();
        let server =
            MockServer::start(|_| MockResponse::json(503, json!({"error": "temporary"}))).await;
        let auth =
            Authenticator::new(with_mock_endpoints(fixture.config.clone(), &server)).unwrap();
        let cached = cached_token(now_unix_secs() + 10, Some("refresh-old"));
        auth.save_cached_token(&cached).unwrap();

        let error = auth.access_token().await.unwrap_err();
        assert!(matches!(error, AuthError::TokenServiceUnavailable(_)));
        assert_eq!(auth.load_cached_token().unwrap().unwrap(), cached);
    }

    #[tokio::test]
    async fn rate_limited_token_request_honors_retry_after_and_retries() {
        let fixture = fixture();
        let attempts = Arc::new(AtomicUsize::new(0));
        let attempts_for_server = Arc::clone(&attempts);
        let server = MockServer::start(move |_| {
            let attempt = attempts_for_server.fetch_add(1, Ordering::SeqCst);
            if attempt == 0 {
                MockResponse::json(
                    429,
                    json!({"error": {"status": 429, "message": "Too many requests"}}),
                )
                .header("Retry-After", "0")
            } else {
                MockResponse::json(
                    200,
                    json!({
                        "access_token": "access-after-rate-limit",
                        "token_type": "Bearer",
                        "expires_in": 3600
                    }),
                )
            }
        })
        .await;
        let auth =
            Authenticator::new(with_mock_endpoints(fixture.config.clone(), &server)).unwrap();
        auth.save_cached_token(&cached_token(now_unix_secs() + 10, Some("refresh-old")))
            .unwrap();

        let access = auth.access_token().await.unwrap();
        assert_eq!(access.expose(), "access-after-rate-limit");
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn token_quota_exceeded_stops_without_retry_and_preserves_the_cache() {
        let fixture = fixture();
        let server = MockServer::start(|_| {
            MockResponse::json(
                429,
                json!({
                    "error": {
                        "status": 429,
                        "message": "Too many requests",
                        "reason": "QUOTA_EXCEEDED"
                    }
                }),
            )
            .header("Retry-After", "120")
        })
        .await;
        let auth =
            Authenticator::new(with_mock_endpoints(fixture.config.clone(), &server)).unwrap();
        let cached = cached_token(now_unix_secs() + 10, Some("refresh-old"));
        auth.save_cached_token(&cached).unwrap();

        let error = auth.access_token().await.unwrap_err();
        assert!(
            matches!(error, AuthError::QuotaExceeded(RetryAfter(Some(120)))),
            "unexpected error: {error}"
        );
        assert_eq!(
            server.requests().len(),
            1,
            "QUOTA_EXCEEDED must never be retried automatically"
        );
        assert_eq!(auth.load_cached_token().unwrap().unwrap(), cached);
    }

    #[tokio::test]
    async fn a_fresh_cached_token_is_used_without_a_network_request() {
        let fixture = fixture();
        let server = MockServer::start(|_| -> MockResponse {
            panic!("a fresh token must not call the token endpoint")
        })
        .await;
        let auth =
            Authenticator::new(with_mock_endpoints(fixture.config.clone(), &server)).unwrap();
        auth.save_cached_token(&cached_token(now_unix_secs() + 3600, Some("refresh-old")))
            .unwrap();

        let access = auth.access_token().await.unwrap();
        assert_eq!(access.expose(), "old-access-token");
        assert_eq!(format!("{access:?}"), "AccessToken([REDACTED])");
    }

    #[tokio::test]
    async fn login_callback_times_out_without_a_visit() {
        let fixture = fixture();
        let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);
        let redirect_uri = format!("http://127.0.0.1:{port}/callback");
        let config = AuthConfig::new("test-client-id", redirect_uri, &fixture.cache_path)
            .with_login_timeout(Duration::from_millis(80));
        let auth = Authenticator::new(config).unwrap();
        let pending = auth.start_login().await.unwrap();
        let error = pending.wait_for_authorization().await.unwrap_err();
        assert!(matches!(error, AuthError::LoginTimedOut));
    }

    fn with_mock_endpoints(config: AuthConfig, server: &MockServer) -> AuthConfig {
        config.with_endpoints(server.base_url(), config_api_url(server))
    }

    fn config_api_url(server: &MockServer) -> String {
        format!("{}v1/", server.base_url())
    }

    #[test]
    fn auth_error_is_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<AuthError>();
    }
}
