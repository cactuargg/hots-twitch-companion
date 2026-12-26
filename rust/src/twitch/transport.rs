use anyhow::{anyhow, bail, ensure, Result};
use chrono::{DateTime, Utc};
use reqwest::{
    blocking::{Client, RequestBuilder},
    header::HeaderMap,
};
use serde::de::DeserializeOwned;
use std::{io::Read, time::Duration};
use zeroize::Zeroizing;

const MAX_BODY: u64 = 2 * 1024 * 1024;

pub(super) struct Reply {
    pub status: u16,
    pub body: Zeroizing<Vec<u8>>,
    pub retry_at: i64,
}

impl Reply {
    pub fn decode<T: DeserializeOwned>(&self) -> Result<T> {
        // Never attach a raw server body, which may contain secrets, to a UI error.
        match self.status {
            200..=299 => serde_json::from_slice(&self.body)
                .map_err(|_| anyhow!("Unexpected Twitch response")),
            401 => bail!("Twitch authorization expired. Reconnect your channel"),
            403 => bail!("Twitch denied access. Check channel permissions"),
            429 => bail!("Twitch rate limit reached. Retry after the cooldown"),
            status => bail!("Twitch request failed (HTTP {status})"),
        }
    }
}

fn retry_deadline(headers: &HeaderMap, now: i64) -> i64 {
    let get = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let retry = get("retry-after").and_then(|s| {
        if let Ok(seconds) = s.parse::<u32>() {
            return Some(now + i64::from(seconds) * 1000);
        }
        DateTime::parse_from_rfc2822(s)
            .ok()
            .map(|d| d.timestamp_millis())
    });
    let reset = get("ratelimit-reset")
        .and_then(|s| s.parse::<i64>().ok())
        .and_then(|n| n.checked_mul(1000));
    retry
        .into_iter()
        .chain(reset)
        .max()
        .filter(|t| *t > now)
        .unwrap_or(now + 10_000)
}

pub(super) struct Transport {
    pub client: Client,
    #[cfg(test)]
    pub mock: Option<Mock>,
}

#[cfg(test)]
pub(super) type Mock = Box<dyn FnMut(reqwest::blocking::Request) -> Result<Reply> + Send + Sync>;

impl Transport {
    pub fn new() -> Result<Self> {
        let client = Client::builder()
            .https_only(true)
            .http1_only()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(15))
            .connect_timeout(Duration::from_secs(5))
            .user_agent(concat!("HotS-Twitch-Companion/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            client,
            #[cfg(test)]
            mock: None,
        })
    }

    pub fn send(&mut self, builder: RequestBuilder) -> Result<Reply> {
        let request = builder
            .build()
            .map_err(|_| anyhow!("Invalid Twitch request"))?;
        #[cfg(test)]
        if let Some(mock) = self.mock.as_mut() {
            return mock(request);
        }
        let response = self.client.execute(request).map_err(|err| {
            if err.is_timeout() {
                anyhow!("Twitch request timed out")
            } else {
                anyhow!("Cannot contact Twitch")
            }
        })?;
        let status = response.status().as_u16();
        let mut body = Zeroizing::new(Vec::new());
        // Do not lose a 429 deadline because its error body was truncated.
        let retry_at = if status == 429 {
            retry_deadline(response.headers(), Utc::now().timestamp_millis())
        } else {
            response
                .take(MAX_BODY + 1)
                .read_to_end(&mut body)
                .map_err(|_| anyhow!("Cannot read Twitch response"))?;
            ensure!(body.len() as u64 <= MAX_BODY, "Twitch response too large");
            0
        };
        Ok(Reply {
            status,
            body,
            retry_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn use_later_of_rate_limit_deadlines() {
        let mut headers = HeaderMap::new();
        headers.insert("retry-after", "5".parse().unwrap());
        headers.insert("ratelimit-reset", "12".parse().unwrap());
        assert_eq!(retry_deadline(&headers, 1000), 12000);
        headers.insert(
            "retry-after",
            "Thu, 01 Jan 1970 00:01:00 GMT".parse().unwrap(),
        );
        assert_eq!(retry_deadline(&headers, 1000), 60000);
        assert!(retry_deadline(&HeaderMap::new(), 1000) > 1000);
    }
}
