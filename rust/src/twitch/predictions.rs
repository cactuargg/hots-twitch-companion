//! Helix Predictions. The engine persists the creation marker and settlement
//! intent before calling this module. Ambiguous writes are reconciled by ID.
use super::{Reply, Twitch};
use anyhow::{anyhow, bail, ensure, Result};
use chrono::Utc;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{json, Value};

const PREDICTIONS: &str = "https://api.twitch.tv/helix/predictions";

#[derive(Deserialize)]
struct Predictions {
    // Missing or null data cannot prove that the channel is idle.
    data: Vec<Prediction>,
}

#[derive(Deserialize)]
struct Prediction {
    id: String,
    broadcaster_id: String,
    status: String,
    winning_outcome_id: Option<String>,
    #[serde(default)]
    outcomes: Vec<Outcome>,
}

#[derive(Deserialize)]
struct Outcome {
    id: String,
    #[serde(default)]
    title: String,
    channel_points: Option<u64>,
}

impl Predictions {
    fn exact(mut self, channel: &str, id: Option<&str>) -> Result<Prediction> {
        ensure!(
            self.data.len() == 1,
            "Twitch did not return exactly one prediction"
        );
        let p = self.data.remove(0);
        ensure!(
            !p.id.is_empty() && p.broadcaster_id == channel && id.is_none_or(|id| id == p.id),
            "Twitch prediction or channel mismatch"
        );
        Ok(p)
    }
}

impl Prediction {
    fn terminal(&self, win: &str, loss: &str) -> Result<Option<&'static str>> {
        match self.status.as_str() {
            "ACTIVE" | "LOCKED" => Ok(None),
            "CANCELED" => Ok(Some("cancel")),
            "RESOLVED" => {
                let winner = self.winning_outcome_id.as_deref().unwrap_or("");
                ensure!(
                    !winner.is_empty(),
                    "Twitch has not confirmed the winning outcome"
                );
                Ok(Some(if win == loss {
                    "external"
                } else if winner == win {
                    "win"
                } else if winner == loss {
                    "loss"
                } else {
                    "external"
                }))
            }
            _ => bail!("Unknown Twitch prediction status"),
        }
    }

    fn points(&self, id: &str) -> Result<u64> {
        self.outcomes
            .iter()
            .find(|o| o.id == id)
            .and_then(|o| o.channel_points)
            .ok_or_else(|| anyhow!("Twitch did not report both outcome point totals"))
    }

    fn outcome_id(&self, title: &str) -> Result<String> {
        self.outcomes
            .iter()
            .find(|o| o.title == title && !o.id.is_empty())
            .map(|o| o.id.clone())
            .ok_or_else(|| anyhow!("Twitch did not confirm both outcome IDs"))
    }
}

impl Twitch {
    fn send_prediction(
        &mut self,
        channel: &str,
        method: Method,
        id: Option<&str>,
        body: Option<&Value>,
    ) -> Result<Reply> {
        let mut request = self
            .transport
            .client
            .request(method, PREDICTIONS)
            .header("Client-Id", self.client_id.as_str())
            .bearer_auth(&self.token()?.access_token);
        if let Some(payload) = body {
            request = request.json(payload);
        } else {
            let filter = id.map(|id| ("id", id)).unwrap_or(("first", "5"));
            request = request.query(&[("broadcaster_id", channel), filter]);
        }
        let response = self.transport.send(request)?;
        if response.status == 429 {
            self.retry_at = self.retry_at.max(response.retry_at);
        }
        Ok(response)
    }

    fn helix(
        &mut self,
        channel: &str,
        method: Method,
        id: Option<&str>,
        body: Option<&Value>,
    ) -> Result<Predictions> {
        ensure!(
            self.retry_at <= Utc::now().timestamp_millis(),
            "Twitch rate limit reached"
        );
        ensure!(!channel.is_empty(), "Missing Twitch channel ID");
        if self.login.is_empty()
            || self.rotated.is_some()
            || self
                .token()?
                .saved_at
                .saturating_add(self.token()?.expires_in)
                <= Utc::now().timestamp() + 300
        {
            self.validate()?;
        }
        ensure!(
            self.broadcaster_id() == channel,
            "Reconnect the original Twitch channel"
        );
        let mut reply = self.send_prediction(channel, method.clone(), id, body)?;
        // Only a definitive rejection can initiate reauthorization and retry.
        // Never repeat a POST or PATCH on timeout, an invalid body or a 5xx.
        if reply.status == 401 {
            self.renew()?;
            self.validate()?;
            ensure!(
                self.broadcaster_id() == channel,
                "Reconnect the original Twitch channel"
            );
            reply = self.send_prediction(channel, method, id, body)?;
            if reply.status == 401 {
                self.login.clear();
            }
        }
        reply.decode()
    }

    pub fn preflight(&mut self) -> Result<String> {
        ensure!(
            self.retry_at <= Utc::now().timestamp_millis(),
            "Twitch rate limit reached"
        );
        let channel = self.validate()?;
        let response = self.helix(&channel, Method::GET, None, None)?;
        for p in response.data {
            ensure!(
                !p.id.is_empty() && p.broadcaster_id == channel,
                "Invalid Twitch prediction list"
            );
            match p.status.as_str() {
                "RESOLVED" | "CANCELED" => {}
                "ACTIVE" | "LOCKED" => bail!("An open prediction already exists on Twitch"),
                _ => bail!("Unknown Twitch prediction status"),
            }
        }
        Ok(channel)
    }

    pub fn create(
        &mut self,
        channel: &str,
        seconds: i64,
        title: &str,
        win: &str,
        loss: &str,
    ) -> Result<(String, String, String)> {
        ensure!(
            (1..=1800).contains(&seconds)
                && !title.trim().is_empty()
                && title.chars().count() <= 45
                && [win, loss]
                    .iter()
                    .all(|s| !s.trim().is_empty() && s.chars().count() <= 25)
                && win.trim().to_lowercase() != loss.trim().to_lowercase(),
            "Invalid Twitch prediction title, outcomes or duration"
        );
        let body = json!({
            "broadcaster_id": channel,
            "title": title,
            "outcomes": [{"title": win}, {"title": loss}],
            "prediction_window": seconds
        });
        let p = self
            .helix(channel, Method::POST, None, Some(&body))?
            .exact(channel, None)?;
        ensure!(
            p.status == "ACTIVE" && p.outcomes.len() == 2,
            "Unconfirmed Twitch prediction"
        );
        let (win_id, loss_id) = (p.outcome_id(win)?, p.outcome_id(loss)?);
        ensure!(win_id != loss_id, "Twitch returned duplicate outcome IDs");
        Ok((p.id, win_id, loss_id))
    }

    fn read_prediction(&mut self, channel: &str, id: &str) -> Result<Prediction> {
        self.helix(channel, Method::GET, Some(id), None)?
            .exact(channel, Some(id))
    }

    /// Returns zero_points without sending a PATCH. The engine persists its
    /// refund decision before invoking finish again with outcome = cancel.
    pub fn finish(
        &mut self,
        channel: &str,
        id: &str,
        win_id: &str,
        loss_id: &str,
        outcome: &str,
    ) -> Result<String> {
        ensure!(!id.is_empty(), "Missing Twitch prediction ID");
        ensure!(
            matches!(outcome, "win" | "loss" | "cancel" | "sync"),
            "Invalid Twitch prediction action"
        );
        let p = self.read_prediction(channel, id)?;
        if let Some(result) = p.terminal(win_id, loss_id)? {
            return Ok(result.into());
        }
        ensure!(outcome != "sync", "The prediction is still open on Twitch");
        let mut body = json!({"broadcaster_id": channel, "id": id, "status": "CANCELED"});
        if outcome != "cancel" {
            ensure!(
                !win_id.is_empty()
                    && !loss_id.is_empty()
                    && win_id != loss_id
                    && p.outcomes.len() == 2,
                "Invalid Twitch prediction outcome IDs"
            );
            let (wins, losses) = (p.points(win_id)?, p.points(loss_id)?);
            if wins == 0 || losses == 0 {
                return Ok("zero_points".into());
            }
            body["status"] = json!("RESOLVED");
            body["winning_outcome_id"] = json!(if outcome == "win" { win_id } else { loss_id });
        }
        let confirmation = self
            .helix(channel, Method::PATCH, None, Some(&body))
            .and_then(|res| res.exact(channel, Some(id)))
            .and_then(|actual| actual.terminal(win_id, loss_id));
        if let Ok(Some(value)) = &confirmation {
            if *value == outcome {
                return Ok(outcome.into());
            }
        }
        // A contradictory response is not evidence that someone else settled
        // the prediction. Re-read the same ID before accepting a different result.
        let error = confirmation
            .err()
            .unwrap_or_else(|| anyhow!("Unconfirmed Twitch result"));
        if self.retry_at > Utc::now().timestamp_millis() {
            return Err(error);
        }
        let actual = self.read_prediction(channel, id)?;
        actual
            .terminal(win_id, loss_id)?
            .map(String::from)
            .ok_or(error)
    }
}
