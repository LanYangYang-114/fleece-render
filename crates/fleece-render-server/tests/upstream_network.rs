use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::body::to_bytes;
use axum::extract::Request;
use axum::http::{Method, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use base64::Engine as _;
use fleece_render_server::{AppConfig, AppState, ProfileSource};
use serde_json::{Value, json};
use tokio::net::TcpListener;

const NAME: &str = "TestPlayer";
const UUID: &str = "cd78ace69f64479182d3718446d09157";
const SKIN: &[u8] = include_bytes!("fixtures/source_skin.png");
const TEST_ORIGIN: &str = "FLEECE_RENDER_TEST_PROFILE_ORIGIN";
const TEST_BYPASS: &str = "FLEECE_RENDER_TEST_PROFILE_BYPASS";

async fn mock_response(request: Request, origin: String) -> Response {
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let authorization = request.headers().get(header::AUTHORIZATION);
    let profile = || {
        let textures = json!({"textures": {"SKIN": {"url": format!("{origin}/skin.png")}}});
        let encoded = base64::engine::general_purpose::STANDARD.encode(textures.to_string());
        Json(json!({
            "id": UUID,
            "name": NAME,
            "properties": [{"name": "textures", "value": encoded}],
        }))
        .into_response()
    };
    if path.starts_with("/mojang/") {
        assert_eq!(authorization.unwrap(), "Bearer mojang-secret");
    } else if path.starts_with("/mcskin/") {
        assert_eq!(authorization.unwrap(), "Bearer mcskin-secret");
    } else {
        assert!(authorization.is_none());
    }
    match (method, path.as_str()) {
        (Method::GET, "/mojang/users/profiles/minecraft/TestPlayer") => {
            Json(json!({ "id": UUID })).into_response()
        }
        (Method::POST, "/mcskin/api/profiles/minecraft") => {
            let body = to_bytes(request.into_body(), 1024).await.unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&body).unwrap(),
                json!([NAME])
            );
            Json(json!([{ "id": UUID }])).into_response()
        }
        (Method::GET, path)
            if path == format!("/mojang/session/minecraft/profile/{UUID}")
                || path == format!("/mcskin/sessionserver/session/minecraft/profile/{UUID}") =>
        {
            profile()
        }
        (Method::GET, "/skin.png") => ([(header::CONTENT_TYPE, "image/png")], SKIN).into_response(),
        (method, path) => panic!("unexpected upstream request: {method} {path}"),
    }
}

fn serve_mock(listener: TcpListener, origin: &str) -> Arc<AtomicUsize> {
    let hits = Arc::new(AtomicUsize::new(0));
    let handler_hits = hits.clone();
    let origin = origin.to_owned();
    let router = Router::new().fallback(move |request: Request| {
        handler_hits.fetch_add(1, Ordering::Relaxed);
        mock_response(request, origin.clone())
    });
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    hits
}

async fn exercise_upstreams(origin: &str, bypass: bool) {
    // Leave the flag omitted on one run to verify the default, not just explicit false.
    let bypass_setting = if bypass {
        "bypass_http_proxy = true"
    } else {
        ""
    };
    let config: AppConfig = toml::from_str(&format!(
        "[render]\nbackend = 'cpu'\n[network]\n{bypass_setting}\n\
         profile_timeout_seconds = 3.0\ntexture_timeout_seconds = 3.0\n\
         mojang_api_url = '{origin}/mojang/'\nmojang_api_token = 'mojang-secret'\n\
         mcskin_api_url = '{origin}/mcskin'\nmcskin_api_token = 'mcskin-secret'"
    ))
    .unwrap();
    let state = AppState::new(config).unwrap();
    for source in [ProfileSource::Mojang, ProfileSource::LittleSkin] {
        let by_name = state.profile(source, NAME).await.unwrap();
        let by_uuid = state.profile(source, UUID).await.unwrap();
        assert_eq!(by_name.uuid, UUID);
        assert_eq!(by_uuid.name, NAME);
        assert_eq!(by_name.skin_url, format!("{origin}/skin.png"));
        assert_eq!(by_uuid.skin_url, by_name.skin_url);
    }
    let texture = state
        .texture(&format!("{origin}/skin.png"), "skin")
        .await
        .unwrap();
    assert_eq!((texture.width(), texture.height()), (64, 64));
}

#[tokio::test]
async fn proxy_bypass_applies_to_profile_queries_and_texture_downloads() {
    // A test subprocess lets reqwest read real proxy variables without mutating
    // the parallel test runner's environment.
    if let Ok(origin) = std::env::var(TEST_ORIGIN) {
        exercise_upstreams(&origin, std::env::var(TEST_BYPASS).unwrap() == "1").await;
        return;
    }

    let direct = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", direct.local_addr().unwrap());
    let proxy_url = format!("http://{}", proxy.local_addr().unwrap());
    let direct_hits = serve_mock(direct, &origin);
    let proxy_hits = serve_mock(proxy, &origin);
    for bypass in [false, true] {
        let origin = origin.clone();
        let proxy_url = proxy_url.clone();
        let output = tokio::task::spawn_blocking(move || {
            Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "proxy_bypass_applies_to_profile_queries_and_texture_downloads",
                    "--nocapture",
                ])
                .env(TEST_ORIGIN, origin)
                .env(TEST_BYPASS, if bypass { "1" } else { "0" })
                .env("HTTP_PROXY", proxy_url)
                .env_remove("NO_PROXY")
                .env_remove("no_proxy")
                .env_remove("REQUEST_METHOD")
                .output()
                .unwrap()
        })
        .await
        .unwrap();
        assert!(
            output.status.success(),
            "bypass={bypass}\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        // Two name lookups, four profile lookups, and one texture download.
        assert_eq!(
            direct_hits.load(Ordering::Relaxed),
            if bypass { 7 } else { 0 }
        );
        assert_eq!(proxy_hits.load(Ordering::Relaxed), 7);
    }
}
