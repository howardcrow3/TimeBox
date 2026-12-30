use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use lambda_http::{run, service_fn, Body, Error};
use timebox_service::{Db, Request, Response, Service, SignInWith};

fn set(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn now() -> i64 {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    since.as_secs().cast_signed()
}

async fn answer(service: &Service, parts: axum::http::request::Parts, body: Vec<u8>) -> Response {
    let headers = parts.headers.iter();
    let request = Request {
        method: parts.method.to_string(),
        path: parts.uri.path().into(),
        query: parts.uri.query().unwrap_or_default().into(),
        headers: headers
            .filter_map(|(n, v)| Some((n.as_str().into(), v.to_str().ok()?.into())))
            .collect(),
        body,
    };
    service.answer(&request, now()).await
}

fn send<B: From<Vec<u8>>>(r: Response) -> axum::http::Result<axum::http::Response<B>> {
    let mut out = axum::http::Response::builder().status(r.status);
    for (name, value) in r.headers {
        out = out.header(name, value);
    }
    out.body(r.body.into())
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    let db = match (set("TABLE"), set("BUCKET")) {
        (Some(table), Some(bucket)) => Db::aws(table, bucket).await,
        _ => Db::memory(),
    };
    let on_aws = set("AWS_LAMBDA_RUNTIME_API").is_some();
    let secret = set("ORIGIN_SECRET");
    if on_aws && secret.is_none() {
        return Err("ORIGIN_SECRET is not set".into());
    }
    let service = Arc::new(Service {
        db,
        site: set("SITE").unwrap_or_else(|| "http://localhost:8787".into()),
        secret: secret.unwrap_or_default(),
        with: SignInWith::new(
            set("GOOGLE_CLIENT"),
            set("APPLE_CLIENT"),
            // For tests. On AWS only the real ones will do.
            set("SIGN_IN_STAND_IN").filter(|_| !on_aws),
        ),
    });
    if on_aws {
        return run(service_fn(|r: lambda_http::Request| {
            let service = service.clone();
            async move {
                let (parts, body) = r.into_parts();
                let out = answer(&service, parts, body.to_vec()).await;
                send::<Body>(out).map_err(Error::from)
            }
        }))
        .await;
    }
    let app = axum::Router::new().fallback(move |r: axum::extract::Request| {
        let service = service.clone();
        async move {
            let (parts, body) = r.into_parts();
            let body = axum::body::to_bytes(body, 6_000_000)
                .await
                .unwrap_or_default();
            send::<axum::body::Body>(answer(&service, parts, body.into()).await)
                .map_err(|e| e.to_string())
        }
    });
    let at = set("LISTEN").unwrap_or_else(|| "127.0.0.1:8787".into());
    println!("TimeBox sync on http://{at}");
    axum::serve(tokio::net::TcpListener::bind(at).await?, app).await?;
    Ok(())
}
