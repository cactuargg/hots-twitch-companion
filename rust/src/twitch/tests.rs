use super::*;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

fn reply(status: u16, body: Value) -> Reply {
    Reply {
        status,
        retry_at: if status == 429 {
            Utc::now().timestamp_millis() + 90_000
        } else {
            0
        },
        body: Zeroizing::new(serde_json::to_vec(&body).unwrap()),
    }
}

fn identity(channel: &str) -> Reply {
    reply(
        200,
        json!({
            "user_id": channel, "login": channel, "client_id": "app", "scopes": [SCOPE]
        }),
    )
}

fn opened(points: Value) -> Reply {
    reply(
        200,
        json!({"data": [{
            "id":"p", "broadcaster_id":"A", "status":"ACTIVE",
            "outcomes":[
                {"id":"l", "title":"Loss", "channel_points":points},
                {"id":"w", "title":"Win", "channel_points":120}
            ]
        }]}),
    )
}

fn resolved(winner: &str) -> Reply {
    reply(
        200,
        json!({"data": [{
            "id":"p", "broadcaster_id":"A", "status":"RESOLVED", "winning_outcome_id":winner
        }]}),
    )
}

type Calls = Arc<Mutex<Vec<(String, Value)>>>;

fn client(dir: &Path, responses: Vec<Reply>) -> (Twitch, Calls) {
    let calls = Calls::default();
    let mut t = Twitch::open(dir, "app").unwrap();
    t.token = Some(Token {
        access_token: "mock-access".into(),
        refresh_token: "mock-refresh".into(),
        expires_in: 14_400,
        saved_at: Utc::now().timestamp(),
    });
    t.login = "A".into();
    t.channel = "A".into();
    let recorded = calls.clone();
    let mut replies = VecDeque::from(responses);
    t.transport.mock = Some(Box::new(move |request| {
        let body = request
            .body()
            .and_then(|b| b.as_bytes())
            .and_then(|b| serde_json::from_slice::<Value>(b).ok())
            .unwrap_or_default();
        recorded
            .lock()
            .unwrap()
            .push((request.method().to_string(), body));
        Ok(replies.pop_front().expect("unexpected Twitch request"))
    }));
    (t, calls)
}

#[test]
fn ambiguous_creation_does_not_repeat_post() {
    let dir = tempfile::tempdir().unwrap();
    let (mut t, calls) = client(
        dir.path(),
        vec![
            identity("A"),
            reply(200, json!({"data":[]})),
            reply(503, json!({"error":"private test value"})),
        ],
    );
    assert_eq!(t.preflight().unwrap(), "A");
    let err = t.create("A", 120, "Result?", "Win", "Loss").unwrap_err();
    assert!(!err.to_string().contains("private test value"));
    assert_eq!(calls.lock().unwrap().len(), 3);
}

#[test]
fn creation_checks_ids_not_outcome_order() {
    let dir = tempfile::tempdir().unwrap();
    let (mut t, calls) = client(dir.path(), vec![opened(json!(0))]);
    assert!(t.create("A", 120, "Result?", "Win", "WIN").is_err());
    let result = t.create("A", 120, "Result?", "Win", "Loss").unwrap();
    assert_eq!(result, ("p".to_owned(), "w".to_owned(), "l".to_owned()));
    assert_eq!(calls.lock().unwrap()[0].1["prediction_window"], 120);
}

#[test]
fn missing_history_and_open_predictions_block_creation() {
    let dir = tempfile::tempdir().unwrap();
    for history in [
        reply(200, json!({})),
        reply(200, json!({"data":null})),
        opened(json!(0)),
    ] {
        let (mut t, _) = client(dir.path(), vec![identity("A"), history]);
        assert!(t.preflight().is_err());
    }
}

#[test]
fn read_only_sync_and_zero_points_do_not_patch() {
    let dir = tempfile::tempdir().unwrap();
    let (mut t, calls) = client(
        dir.path(),
        vec![
            opened(json!(0)),
            opened(Value::Null),
            opened(json!(1)),
            resolved("l"),
            resolved("other"),
        ],
    );
    assert_eq!(t.finish("A", "p", "w", "l", "win").unwrap(), "zero_points");
    assert!(t.finish("A", "p", "w", "l", "loss").is_err());
    assert!(t.finish("A", "p", "w", "l", "sync").is_err());
    assert_eq!(t.finish("A", "p", "w", "l", "sync").unwrap(), "loss");
    assert_eq!(t.finish("A", "p", "w", "l", "win").unwrap(), "external");
    assert!(calls.lock().unwrap().iter().all(|(m, _)| m == "GET"));
}

#[test]
fn malformed_or_wrong_identity_cannot_pay_points() {
    let dir = tempfile::tempdir().unwrap();
    let (mut t, calls) = client(dir.path(), vec![opened(json!(10)), opened(json!(10))]);
    assert!(t.finish("B", "p", "w", "l", "win").is_err());
    assert!(t.finish("A", "wrong", "w", "l", "win").is_err());
    assert!(t.finish("A", "p", "w", "w", "win").is_err());
    assert_eq!(calls.lock().unwrap().len(), 2);
}

#[test]
fn unexpected_patch_is_reconciled_by_get() {
    let dir = tempfile::tempdir().unwrap();
    for response in [
        reply(502, json!({})),
        resolved("l"),
        reply(200, json!({"data":[]})),
    ] {
        let (mut t, calls) = client(dir.path(), vec![opened(json!(42)), response, resolved("w")]);
        assert_eq!(t.finish("A", "p", "w", "l", "win").unwrap(), "win");
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[1].0, "PATCH");
        assert_eq!(calls[1].1["winning_outcome_id"], "w");
        assert_eq!(calls[2].0, "GET");
    }
}

#[test]
fn refund_and_cooldown() {
    let dir = tempfile::tempdir().unwrap();
    let (mut t, calls) = client(dir.path(), vec![opened(json!(0)), reply(429, json!({}))]);
    assert!(t.finish("A", "p", "w", "l", "cancel").is_err());
    assert!(t.retry_at() > Utc::now().timestamp_millis());
    assert!(t.preflight().is_err());
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1].1["status"], "CANCELED");
    assert!(calls[1].1.get("winning_outcome_id").is_none());
}

#[test]
fn device_flow_enforces_interval_and_channel_ownership() {
    let dir = tempfile::tempdir().unwrap();
    let (mut t, calls) = client(
        dir.path(),
        vec![
            reply(
                200,
                json!({"user_code":"PUBLIC","device_code":"PRIVATE","interval":1,
            "expires_in":600,"verification_uri":"https://example.test/activate"}),
            ),
            reply(400, json!({"message":"authorization_pending"})),
            reply(400, json!({"error":"slow_down"})),
            reply(
                200,
                json!({"access_token":"new","refresh_token":"refresh","expires_in":14400}),
            ),
            identity("B"),
        ],
    );
    let code = t.start_auth().unwrap();
    assert_eq!(code, json!({"code":"PUBLIC","verificationUri":ACTIVATE}));
    t.poll_auth(Some("A")).unwrap();
    assert_eq!(calls.lock().unwrap().len(), 1);
    for expected in [5, 10] {
        t.pending.as_mut().unwrap().next_poll = Instant::now();
        t.poll_auth(Some("A")).unwrap();
        assert_eq!(t.pending.as_ref().unwrap().device.interval, expected);
    }
    t.pending.as_mut().unwrap().next_poll = Instant::now();
    assert!(t.poll_auth(Some("A")).is_err());
    assert_eq!(t.auth_code(), "");
    assert_eq!(t.login(), "A");
    assert_eq!(t.token().unwrap().access_token, "mock-access");
    assert!(!t.path.exists());
}

#[test]
fn refresh_retries_disk_before_network() {
    let dir = tempfile::tempdir().unwrap();
    let (mut t, calls) = client(
        dir.path(),
        vec![
            reply(401, json!({})),
            reply(
                200,
                json!({"access_token":"rotated","refresh_token":"next","expires_in":14400}),
            ),
            identity("A"),
        ],
    );
    t.path = dir.path().to_owned(); // Cannot replace a directory with a token file.
    assert!(t.validate().is_err());
    assert!(t.validate().is_err());
    assert_eq!(t.login(), "");
    assert_eq!(calls.lock().unwrap().len(), 2);
    #[cfg(windows)]
    {
        t.path = dir.path().join("tokens.dpapi");
        assert_eq!(t.validate().unwrap(), "A");
        assert_eq!(calls.lock().unwrap().len(), 3);
        assert_eq!(Token::load(&t.path).unwrap().unwrap().refresh_token, "next");
    }
}

#[test]
fn zero_points_latches_refund_before_patch_and_survives_restart() {
    use crate::{
        load_json,
        prediction::{Monitor, State},
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.json");
    let state: State = serde_json::from_value(json!({"active":{
        "id":"p","broadcasterId":"A","winId":"w","lossId":"l","startedAt":1
    }}))
    .unwrap();
    let mut monitor = Monitor::new(state);
    let (mut t, _) = client(dir.path(), vec![]);
    let persisted = path.clone();
    let mut step = 0;
    t.transport.mock = Some(Box::new(move |request| {
        let saved: Value = load_json(&persisted).unwrap();
        let intent = &saved["active"]["settlement"]["outcome"];
        step += 1;
        match step {
            1 => {
                assert_eq!(intent, "win");
                assert_eq!(request.method().as_str(), "GET");
                Ok(opened(json!(0)))
            }
            2 => {
                assert_eq!(intent, "cancel");
                assert_eq!(request.method().as_str(), "GET");
                Ok(opened(json!(0)))
            }
            3 => {
                assert_eq!(intent, "cancel");
                assert_eq!(request.method().as_str(), "PATCH");
                Ok(reply(429, json!({})))
            }
            _ => panic!("cooldown ignored"),
        }
    }));
    assert!(monitor.settle(&path, &mut t, "win", "manual").is_err());
    let saved: Value = load_json(&path).unwrap();
    assert_eq!(saved["active"]["settlement"]["outcome"], "cancel");
    assert!(saved["active"]["settlement"]["retryAt"].as_i64().unwrap() >= t.retry_at());
    let mut restored = Monitor::new(load_json(&path).unwrap());
    assert!(restored.settle(&path, &mut t, "loss", "manual").is_err());
    let (mut joined, calls) = client(
        dir.path(),
        vec![reply(
            200,
            json!({"data":[
                {"id":"p", "broadcaster_id":"A", "status":"CANCELED"}
            ]}),
        )],
    );
    restored
        .settle(&path, &mut joined, "sync", "manual")
        .unwrap();
    assert!(restored.state.active.is_none());
    assert_eq!(restored.state.last_result, "cancel (Twitch)");
    assert_eq!(calls.lock().unwrap()[0].0, "GET");
}
