//! Synchronous public-client OAuth and Helix. The engine is the sole writer.
//! API calls never start monitoring or infer a local outcome from a remote title.
mod credentials;
mod predictions;
#[cfg(test)]
mod tests;
mod transport;

use anyhow::{anyhow, bail, ensure, Result};
use chrono::Utc;
use credentials::Token;
use reqwest::Url;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use transport::{Reply, Transport};
use zeroize::Zeroize;

const AUTH: &str = "https://id.twitch.tv/oauth2";
const SCOPE: &str = "channel:manage:predictions";
const ACTIVATE: &str = "https://www.twitch.tv/activate";

#[derive(Deserialize)]
struct Identity {
    client_id: String,
    user_id: String,
    login: String,
    scopes: Vec<String>,
}

#[derive(Deserialize)]
struct Device {
    device_code: String,
    user_code: String,
    expires_in: u32,
    interval: u32,
    #[serde(default)]
    verification_uri: String,
}

impl Drop for Device {
    fn drop(&mut self) {
        self.device_code.zeroize();
        self.user_code.zeroize();
    }
}

struct Pending {
    device: Device,
    expires: Instant,
    next_poll: Instant,
}

impl Pending {
    fn public_code(&self) -> Value {
        let uri = Url::parse(&self.device.verification_uri)
            .ok()
            .filter(|url| {
                url.scheme() == "https"
                    && matches!(url.host_str(), Some("www.twitch.tv" | "twitch.tv"))
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.port().is_none()
                    && url.path() == "/activate"
            });
        json!({
            "code": self.device.user_code,
            "verificationUri": uri.as_ref().map(Url::as_str).unwrap_or(ACTIVATE)
        })
    }

    fn reschedule(&mut self, response: &Reply) -> bool {
        if response.status != 400 {
            return false;
        }
        let Ok(body) = serde_json::from_slice::<Value>(&response.body) else {
            return false;
        };
        match body["message"].as_str().or_else(|| body["error"].as_str()) {
            Some("authorization_pending") => {}
            Some("slow_down") => self.device.interval = self.device.interval.saturating_add(5),
            _ => return false,
        }
        self.next_poll = Instant::now() + Duration::from_secs(self.device.interval.into());
        true
    }
}

pub struct Twitch {
    transport: Transport,
    client_id: String,
    path: PathBuf,
    token: Option<Token>,
    rotated: Option<Token>,
    pending: Option<Pending>,
    login: String,
    channel: String,
    retry_at: i64,
}

impl Twitch {
    pub fn open(dir: &Path, client_id: &str) -> Result<Self> {
        let path = dir.join("tokens.dpapi");
        Ok(Self {
            transport: Transport::new()?,
            client_id: client_id.trim().into(),
            token: Token::load(&path)?,
            path,
            rotated: None,
            pending: None,
            login: String::new(),
            channel: String::new(),
            retry_at: 0,
        })
    }

    pub fn has_token(&self) -> bool {
        self.token.is_some()
    }

    pub fn login(&self) -> &str {
        &self.login
    }

    // Keep the last confirmed ID even when verification fails. An empty login
    // indicates an unverified connection, but the monitor still owns its channel.
    pub fn broadcaster_id(&self) -> &str {
        &self.channel
    }

    pub fn auth_code(&self) -> &str {
        self.pending
            .as_ref()
            .map(|p| p.device.user_code.as_str())
            .unwrap_or("")
    }

    pub fn retry_at(&self) -> i64 {
        self.retry_at
    }

    pub fn start_auth(&mut self) -> Result<Value> {
        ensure!(
            !self.client_id.is_empty(),
            "Set the public Twitch Client ID first"
        );
        if let Some(p) = &self.pending {
            if Instant::now() < p.expires {
                return Ok(p.public_code());
            }
        }
        self.pending = None;
        let request = self
            .transport
            .client
            .post(format!("{AUTH}/device"))
            .form(&[("client_id", self.client_id.as_str()), ("scopes", SCOPE)]);
        let mut device: Device = self.transport.send(request)?.decode()?;
        ensure!(
            !device.user_code.trim().is_empty()
                && !device.device_code.is_empty()
                && device.expires_in > 0,
            "Twitch did not return a valid device code"
        );
        device.interval = device.interval.max(5);
        let now = Instant::now();
        let pending = Pending {
            expires: now + Duration::from_secs(device.expires_in.into()),
            next_poll: now + Duration::from_secs(device.interval.into()),
            device,
        };
        let code = pending.public_code();
        self.pending = Some(pending);
        Ok(code)
    }

    pub fn poll_auth(&mut self, required_channel: Option<&str>) -> Result<()> {
        // Only a pending or throttled response reinstalls this flow. Every
        // terminal error clears the displayed code without replacing the login.
        let Some(mut pending) = self.pending.take() else {
            return Ok(());
        };
        let now = Instant::now();
        ensure!(
            now < pending.expires,
            "Twitch code expired. Request a new code"
        );
        if now < pending.next_poll {
            self.pending = Some(pending);
            return Ok(());
        }
        let request = self.transport.client.post(format!("{AUTH}/token")).form(&[
            ("client_id", self.client_id.as_str()),
            ("device_code", pending.device.device_code.as_str()),
            ("scopes", SCOPE),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ]);
        let response = self.transport.send(request)?;
        if pending.reschedule(&response) {
            self.pending = Some(pending);
            return Ok(());
        }
        let token = Self::new_token(response)?;
        let response = self.validation_request(Some(&token.access_token))?;
        let identity = self.identity(response)?;
        if let Some(id) = required_channel {
            ensure!(
                id == identity.user_id,
                "Reconnect the same Twitch channel first"
            );
        }
        token.save(&self.path)?;
        self.rotated = None;
        self.token = Some(token);
        if self.channel != identity.user_id {
            self.retry_at = 0;
        }
        self.login = identity.login;
        self.channel = identity.user_id;
        Ok(())
    }

    fn new_token(response: Reply) -> Result<Token> {
        let mut token: Token = response.decode()?;
        token.check()?;
        token.saved_at = Utc::now().timestamp();
        Ok(token)
    }

    fn token(&self) -> Result<&Token> {
        self.token
            .as_ref()
            .ok_or_else(|| anyhow!("Connect Twitch first"))
    }

    fn persist_rotation(&mut self) -> Result<()> {
        if let Some(next) = &self.rotated {
            next.save(&self.path)?;
            self.token = self.rotated.take();
        }
        Ok(())
    }

    fn renew(&mut self) -> Result<()> {
        self.login.clear();
        // Device Flow refresh tokens are single-use. A failed disk write must
        // retry persistence before any use of the newly issued credentials.
        if self.rotated.is_none() {
            let request = self.transport.client.post(format!("{AUTH}/token")).form(&[
                ("client_id", self.client_id.as_str()),
                ("grant_type", "refresh_token"),
                ("refresh_token", self.token()?.refresh_token.as_str()),
            ]);
            self.rotated = Some(Self::new_token(self.transport.send(request)?)?);
        }
        self.persist_rotation()
    }

    fn validation_request(&mut self, candidate: Option<&str>) -> Result<Reply> {
        let access = match candidate {
            Some(value) => value,
            None => &self.token()?.access_token,
        };
        let request = self
            .transport
            .client
            .get(format!("{AUTH}/validate"))
            .header("Authorization", format!("OAuth {access}"));
        self.transport.send(request)
    }

    fn identity(&self, response: Reply) -> Result<Identity> {
        let identity: Identity = response.decode()?;
        ensure!(
            identity.client_id == self.client_id,
            "Twitch Client ID mismatch. Reconnect Twitch"
        );
        ensure!(
            identity.scopes.iter().any(|s| s == SCOPE),
            "Missing Twitch Predictions permission"
        );
        ensure!(
            !identity.user_id.is_empty() && !identity.login.is_empty(),
            "Missing Twitch channel"
        );
        Ok(identity)
    }

    pub fn validate(&mut self) -> Result<String> {
        self.login.clear();
        ensure!(
            !self.client_id.is_empty(),
            "Set the public Twitch Client ID first"
        );
        self.persist_rotation()?;
        let token = self.token()?;
        let expires = token.saved_at.saturating_add(token.expires_in);
        let renewed = expires <= Utc::now().timestamp() + 300;
        if renewed {
            self.renew()?;
        }
        let mut reply = self.validation_request(None)?;
        if reply.status == 401 && !renewed {
            self.renew()?;
            reply = self.validation_request(None)?;
        }
        let identity = self.identity(reply)?;
        if !self.channel.is_empty() && self.channel != identity.user_id {
            bail!("The Twitch channel changed. Reconnect Twitch");
        }
        self.login = identity.login;
        self.channel = identity.user_id;
        Ok(self.channel.clone())
    }
}
