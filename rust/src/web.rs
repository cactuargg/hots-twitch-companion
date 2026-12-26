//! Two separate loopback origins. Only the private dashboard accepts commands.
//! OBS receives read-only projections, never the journal, credentials or paths.
use crate::{journal::decode_image, now, secret, App, Query};
use anyhow::{bail, Context, Result};
use axum::{
    body::{to_bytes, Body}, extract::{Request, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    response::{IntoResponse,Response}, Json, Router,
};
use include_dir::{include_dir, Dir};
use serde_json::{json, Value};
use std::sync::{Arc,atomic::Ordering::SeqCst};
use tokio::net::TcpListener;

static WEB:Dir<'_>=include_dir!("$CARGO_MANIFEST_DIR/internal/dashboard/web");
const OBS:&str="127.0.0.1:18765";

#[derive(Clone)]
struct Server {
    app:Arc<App>,
    host:String,
    prefix:String,
    obs:bool,
}

fn serve(listener:TcpListener, server:Server) {
    tokio::spawn(async move {
        let router=Router::new().fallback(dispatch).with_state(server);
        let _=axum::serve(listener,router).await;
    });
}

pub async fn start(app:Arc<App>) -> Result<String> {
    let listener=TcpListener::bind("127.0.0.1:0").await?;
    let host=listener.local_addr()?.to_string();
    let prefix=format!("/{}/",secret());
    let url=format!("http://{host}{prefix}");
    let overlay=TcpListener::bind(if app.smoke {"127.0.0.1:0"} else {OBS}).await;
    match overlay {
        Ok(socket) => {
            let addr=socket.local_addr()?.to_string();
            let token=app.history.lock().unwrap().journal.token.clone();
            app.history.lock().unwrap().obs=format!("http://{addr}/{token}");
            serve(socket, Server {app:app.clone(),host:addr,prefix:format!("/{token}/"),obs:true});
        }
        Err(e) => app.history.lock().unwrap().problem=format!("OBS {OBS}: {e}"),
    }
    serve(listener,Server {app,host,prefix,obs:false});
    Ok(url)
}

fn allowed(headers:&HeaderMap,host:&str,api:bool) -> bool {
    let single=|name:&str,expected:&str,required:bool| {
        let all=headers.get_all(name);
        let mut values=all.iter();
        let first=values.next();
        first.map_or(!required,|v| v.as_bytes()==expected.as_bytes()) && values.next().is_none()
    };
    single("host",host,true) && (!api || (single("x-companion","1",true)
        && single("origin",&format!("http://{host}"),false)
        && single("sec-fetch-site","same-origin",false)))
}

fn error(status:StatusCode,message:&str) -> Response {
    (status,Json(json!({"error":message}))).into_response()
}

fn contents(mime:&'static str,data:impl Into<Body>) -> Response {
    let mut r=Response::new(data.into());
    r.headers_mut().insert(header::CONTENT_TYPE,HeaderValue::from_static(mime));
    r
}

fn file(path:&str) -> Response {
    let Some(f)=WEB.get_file(path) else {return error(StatusCode::NOT_FOUND,"Not found")};
    let mime=match path.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    };
    contents(mime,f.contents())
}

fn overlay(app:&App,path:&str,q:&Query) -> Result<Response> {
    let asset=match path {
        "score" => Some("overlay.html"),
        "mask" => Some("mask.html"),
        "lobby" => Some("assets/lobby-widget.html"),
        _ => None,
    };
    if let Some(name)=asset {return Ok(file(name));}
    if matches!(path,"overlay.js"|"overlay.css"|"lobby-widget.js"|"lobby-widget.css") {
        return Ok(file(&format!("assets/{path}")));
    }
    let cfg=app.config();
    let Ok(h)=app.history.try_lock() else {
        return Ok(error(StatusCode::SERVICE_UNAVAILABLE,"Waiting for a complete replay check"));
    };
    Ok(match path {
        "state" => Json(h.display(&cfg,q)).into_response(),
        "lobby-state" => Json(h.widget(&cfg,false)).into_response(),
        "image" => {
            let (mime,bytes)=decode_image(&h.journal.preferences.mask_image)?;
            contents(mime,bytes)
        }
        "custom.css" => contents("text/css; charset=utf-8",h.journal.preferences.css.clone()),
        _ => error(StatusCode::NOT_FOUND,"Not found"),
    })
}

fn blocking(server:Server,path:String,q:Query,post:bool,body:Value) -> Result<Response> {
    let app=&server.app;
    if server.obs {
        if matches!(path.as_str(),"state"|"lobby-state") {app.last_activity.store(now(),SeqCst);}
        return overlay(app,&path,&q);
    }
    if let Some(route)=path.strip_prefix("api/") {
        app.last_activity.store(now(),SeqCst);
        let value=if post {app.post(route,&q,&body)?} else {app.get(route,&q)?};
        return Ok(Json(value).into_response());
    }
    if path.is_empty() {return Ok(file("index.html"));}
    if !path.starts_with("assets/") {return Ok(error(StatusCode::NOT_FOUND,"Not found"));}
    Ok(file(&path))
}

async fn checked(server:Server,req:Request) -> Result<Response> {
    let Some(path)=req.uri().path().strip_prefix(&server.prefix).map(str::to_owned) else {
        return Ok(error(StatusCode::NOT_FOUND,"Not found"));
    };
    let api=!server.obs && path.starts_with("api/");
    if !allowed(req.headers(),&server.host,api) {
        return Ok(error(StatusCode::FORBIDDEN,"Request refused"));
    }
    let post=req.method()==Method::POST;
    if req.method()!=Method::GET && !(api && post) {
        return Ok(error(StatusCode::METHOD_NOT_ALLOWED,"Method not allowed"));
    }
    let preview=!server.obs && path=="assets/lobby-widget.html";
    let csp=if server.obs {
        "default-src 'none'; script-src 'self'; style-src 'self' 'sha256-qsQwJ/FwLHWS0JPE62AO6Wch3YCigNgu3zgXKYKkHms='; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'"
    } else if preview {
        "default-src 'self'; img-src 'self' data:; object-src 'none'; frame-ancestors 'self'; base-uri 'none'"
    } else {
        "default-src 'self'; img-src 'self' data:; object-src 'none'; frame-ancestors 'none'; base-uri 'none'"
    };
    let q:Query=url::form_urlencoded::parse(req.uri().query().unwrap_or("").as_bytes()).into_owned().collect();
    let body=if post {
        let limit=if path=="api/sessions/preferences" {3<<20} else {16<<10};
        let raw=tokio::time::timeout(std::time::Duration::from_secs(8),to_bytes(req.into_body(),limit))
            .await.context("Request timed out")?.context("Request too large")?;
        if raw.is_empty() {json!({})} else {serde_json::from_slice(&raw)?}
    } else {Value::Null};
    let Ok(result)=tokio::task::spawn_blocking(move ||blocking(server,path,q,post,body)).await else {
        bail!("Operation failed");
    };
    let mut r=result.unwrap_or_else(|e|error(StatusCode::BAD_REQUEST,&e.to_string()));
    let headers=r.headers_mut();
    for (name,value) in [
        ("cache-control","no-store"), ("x-content-type-options","nosniff"),
        ("referrer-policy","no-referrer"), ("content-security-policy",csp),
        ("x-frame-options",if preview {"SAMEORIGIN"} else {"DENY"}),
    ] { headers.insert(name,HeaderValue::from_static(value)); }
    Ok(r)
}

async fn dispatch(State(server):State<Server>,req:Request) -> Response {
    checked(server,req).await.unwrap_or_else(|e|error(StatusCode::BAD_REQUEST,&e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn management_requires_local_host_header_and_same_origin() {
        let mut headers=HeaderMap::new();
        headers.insert("host",HeaderValue::from_static(OBS));
        assert!(allowed(&headers,OBS,false));
        assert!(!allowed(&headers,OBS,true));
        headers.insert("x-companion",HeaderValue::from_static("1"));
        assert!(allowed(&headers,OBS,true));
        assert!(!allowed(&headers,"127.0.0.1:8123",true));
        headers.insert("origin",HeaderValue::from_static("https://example.com"));
        assert!(!allowed(&headers,OBS,true));
        headers.remove("origin");
        headers.insert("sec-fetch-site",HeaderValue::from_static("cross-site"));
        assert!(!allowed(&headers,OBS,true));
    }

    #[test]
    fn mandatory_assets_are_embedded() {
        for name in ["index.html","mask.html","overlay.html","assets/lobby-widget.html","assets/core.js"] {
            assert!(WEB.get_file(name).is_some(),"{name}");
        }
    }
}
