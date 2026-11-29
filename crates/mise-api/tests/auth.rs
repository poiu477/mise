//! Sign-in end to end through the router, each test on its own throwaway database (see `common`).

#[macro_use]
mod common;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use common::{As, OWNER, OWNER_PASSWORD, Reply, TestApp};
use serde_json::json;
use tower::ServiceExt;

#[tokio::test]
async fn fresh_install_is_locked_until_setup() {
    let app = test_app!();
    assert_eq!(
        app.send("GET", "/api/v1/health", As::Nobody, None)
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        app.send("GET", "/api/v1/dishes", As::Nobody, None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.send(
            "GET",
            "/api/v1/media/00000000-0000-0000-0000-000000000000/400",
            As::Nobody,
            None
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );
    let cfg = app
        .send("GET", "/api/v1/auth/config", As::Nobody, None)
        .await
        .body;
    assert_eq!(cfg["setup_required"], true);
    assert_eq!(cfg["local"], true);

    let cookie = app.setup_owner().await;
    let me = app.json("GET", "/api/v1/me", &cookie, None).await;
    assert_eq!(me["is_admin"], true);
    assert_eq!(me["household"]["name"], "Home");
    app.json("GET", "/api/v1/dishes", &cookie, None).await;

    // Setup only once.
    let reply = app
        .send(
            "POST",
            "/api/v1/auth/setup",
            As::Nobody,
            Some(json!({"username": "eve", "password": "another password"})),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(
        app.send("GET", "/api/v1/auth/config", As::Nobody, None)
            .await
            .body["setup_required"],
        false
    );
}

#[tokio::test]
async fn login_logout_and_lockout() {
    let app = test_app!();
    app.setup_owner().await;
    let creds = |p: &str| Some(json!({"username": "PAUL", "password": p}));
    let reply = app
        .send(
            "POST",
            "/api/v1/auth/login",
            As::Nobody,
            creds(OWNER_PASSWORD),
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "usernames are case-insensitive"
    );
    let cookie = reply.session().unwrap();
    app.json("GET", "/api/v1/me", &cookie, None).await;

    let reply = app
        .send("POST", "/api/v1/auth/logout", As::Cookie(&cookie), None)
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    assert_eq!(
        reply.session().as_deref(),
        Some(""),
        "the cookie is cleared"
    );
    assert_eq!(
        app.send("GET", "/api/v1/me", As::Cookie(&cookie), None)
            .await
            .status,
        StatusCode::UNAUTHORIZED,
        "the session is gone"
    );

    for _ in 0..5 {
        assert_eq!(
            app.send(
                "POST",
                "/api/v1/auth/login",
                As::Nobody,
                creds("wrong password")
            )
            .await
            .status,
            StatusCode::UNAUTHORIZED
        );
    }
    let reply = app
        .send(
            "POST",
            "/api/v1/auth/login",
            As::Nobody,
            creds(OWNER_PASSWORD),
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::TOO_MANY_REQUESTS,
        "locked even with the right password"
    );
    assert!(
        reply
            .header(header::RETRY_AFTER)
            .is_some_and(|r| r.parse::<u64>().unwrap() > 0)
    );
    assert_eq!(
        app.send(
            "POST",
            "/api/v1/auth/login",
            As::Nobody,
            Some(json!({"username": "nobody", "password": "whatever123"}))
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn forms_from_other_sites_are_refused() {
    let app = test_app!();
    app.setup_owner().await;
    let req = TestApp::request("POST", "/api/v1/auth/login", As::Nobody)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from("username=paul&password=a+long+password"))
        .unwrap();
    assert_eq!(
        app.oneshot(req).await.status(),
        StatusCode::BAD_REQUEST,
        "only JSON bodies are accepted"
    );
}

#[tokio::test]
async fn api_tokens_and_their_scopes() {
    let app = test_app!();
    let cookie = app.setup_owner().await;
    let read = app
        .json(
            "POST",
            "/api/v1/me/tokens",
            &cookie,
            Some(json!({"name": "grocy", "scope": "read"})),
        )
        .await;
    // Times are RFC 3339 in UTC, as the API document says (`date-time`), down to the database's microseconds.
    let created = read["info"]["created_at"].as_str().unwrap();
    assert!(created.ends_with('Z'), "{created}");
    time::OffsetDateTime::parse(created, &time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|e| panic!("{created}: {e}"));
    let read = read["token"].as_str().unwrap().to_string();
    assert!(read.starts_with("mise_"));
    let rw = app
        .send(
            "POST",
            "/api/v1/me/tokens",
            As::Cookie(&cookie),
            Some(json!({"name": "script", "scope": "read_write"})),
        )
        .await
        .body;
    let rw = rw["token"].as_str().unwrap().to_string();

    assert_eq!(
        app.send("GET", "/api/v1/me", As::Bearer(&read), None)
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        app.send(
            "POST",
            "/api/v1/households",
            As::Bearer(&read),
            Some(json!({"name": "x"}))
        )
        .await
        .status,
        StatusCode::FORBIDDEN,
        "read tokens only read"
    );
    assert_eq!(
        app.send(
            "POST",
            "/api/v1/households",
            As::Bearer(&rw),
            Some(json!({"name": "Neighbours"}))
        )
        .await
        .status,
        StatusCode::OK
    );
    assert_eq!(
        app.send(
            "POST",
            "/api/v1/me/tokens",
            As::Bearer(&rw),
            Some(json!({"name": "y", "scope": "read"}))
        )
        .await
        .status,
        StatusCode::FORBIDDEN,
        "tokens can't mint tokens"
    );
    assert_eq!(
        app.send(
            "GET",
            "/api/v1/me",
            As::Bearer("mise_not-a-real-token"),
            None
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.send("GET", "/api/v1/me", As::Bearer("garbage"), None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );

    let list = app.json("GET", "/api/v1/me/tokens", &cookie, None).await;
    let id = list
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "grocy")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        !list.to_string().contains("mise_"),
        "listing never shows a token"
    );
    assert_eq!(
        app.send(
            "DELETE",
            &format!("/api/v1/me/tokens/{id}"),
            As::Cookie(&cookie),
            None
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.send("GET", "/api/v1/me", As::Bearer(&read), None)
            .await
            .status,
        StatusCode::UNAUTHORIZED,
        "revoked"
    );
}

#[tokio::test]
async fn admins_manage_accounts() {
    let app = test_app!();
    let admin = app.setup_owner().await;
    let me = app.json("GET", "/api/v1/me", &admin, None).await;
    let home = me["household"]["id"].as_str().unwrap().to_string();
    let admin_id = me["id"].as_str().unwrap().to_string();

    let kid = app
        .json(
            "POST",
            "/api/v1/users",
            &admin,
            Some(json!({"username": "sam", "password": "sams password", "household_id": home})),
        )
        .await;
    assert_eq!(kid["household"]["id"], home.as_str());
    let kid_id = kid["id"].as_str().unwrap().to_string();
    assert_eq!(
        app.send(
            "POST",
            "/api/v1/users",
            As::Cookie(&admin),
            Some(json!({"username": "SAM", "password": "whatever12"}))
        )
        .await
        .status,
        StatusCode::CONFLICT
    );

    let sam = app.sign_in("sam", "sams password").await;
    assert_eq!(
        app.send("GET", "/api/v1/users", As::Cookie(&sam), None)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.json("GET", "/api/v1/users", &admin, None)
            .await
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // The last admin stays an admin, and nobody turns off their own account.
    let reply = app
        .send(
            "PATCH",
            &format!("/api/v1/users/{admin_id}"),
            As::Cookie(&admin),
            Some(json!({"is_admin": false})),
        )
        .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.body);
    assert_eq!(
        app.send(
            "PATCH",
            &format!("/api/v1/users/{admin_id}"),
            As::Cookie(&admin),
            Some(json!({"disabled": true}))
        )
        .await
        .status,
        StatusCode::BAD_REQUEST
    );

    // Turning an account off signs it out.
    app.json(
        "PATCH",
        &format!("/api/v1/users/{kid_id}"),
        &admin,
        Some(json!({"disabled": true})),
    )
    .await;
    assert_eq!(
        app.send("GET", "/api/v1/me", As::Cookie(&sam), None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.send(
            "POST",
            "/api/v1/auth/login",
            As::Nobody,
            Some(json!({"username": "sam", "password": "sams password"}))
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn changing_the_password_signs_out_other_browsers() {
    let app = test_app!();
    let first = app.setup_owner().await;
    let second = app.sign_in(OWNER, OWNER_PASSWORD).await;
    assert_eq!(
        app.send(
            "POST",
            "/api/v1/me/password",
            As::Cookie(&first),
            Some(json!({"current": "wrong", "new": "brand new password"}))
        )
        .await
        .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        app.send(
            "POST",
            "/api/v1/me/password",
            As::Cookie(&first),
            Some(json!({"current": OWNER_PASSWORD, "new": "brand new password"}))
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.send("GET", "/api/v1/me", As::Cookie(&first), None)
            .await
            .status,
        StatusCode::OK,
        "this browser stays in"
    );
    assert_eq!(
        app.send("GET", "/api/v1/me", As::Cookie(&second), None)
            .await
            .status,
        StatusCode::UNAUTHORIZED,
        "others are out"
    );
    app.sign_in(OWNER, "brand new password").await;
}

#[tokio::test]
async fn work_meant_for_another_account_is_refused() {
    let app = test_app!();
    let cookie = app.setup_owner().await;
    let me = app.json("GET", "/api/v1/me", &cookie, None).await;
    let me = me["id"].as_str().unwrap().to_string();
    let as_account = |account: &str| {
        TestApp::request("GET", "/api/v1/me", As::Cookie(&cookie))
            .header("x-mise-account", account)
            .body(Body::empty())
            .unwrap()
    };
    let status = |req: Request<Body>| async { app.oneshot(req).await.status() };
    // The page's account is the one signed in: fine.
    assert_eq!(status(as_account(&me)).await, StatusCode::OK);
    // Someone else signed in since (in another tab, with the shared cookie), or the header is nonsense: refused.
    assert_eq!(
        status(as_account(&uuid::Uuid::now_v7().to_string())).await,
        StatusCode::PRECONDITION_FAILED
    );
    assert_eq!(
        status(as_account("not-an-id")).await,
        StatusCode::PRECONDITION_FAILED
    );
    // Without the header (scripts, integrations) nothing changes.
    app.json("GET", "/api/v1/me", &cookie, None).await;
}

/// Seconds in a day.
const DAY: i64 = 24 * 60 * 60;

/// Moves every session `days` into the past, as if that long had gone by since it started and was last used.
async fn days_pass(app: &TestApp, days: i32) {
    sqlx::query(
        "UPDATE sessions SET created_at = created_at - make_interval(days => $1),
                             last_seen_at = last_seen_at - make_interval(days => $1),
                             expires_at = expires_at - make_interval(days => $1)",
    )
    .bind(days)
    .execute(&app.pool)
    .await
    .unwrap();
}

/// The seconds a renewed session cookie tells the browser to keep it, checking it is the same session.
fn kept_for(reply: &Reply, cookie: &str) -> i64 {
    let set = reply
        .cookie("mise_session")
        .expect("using the session renews its cookie");
    assert!(set.starts_with(&format!("{cookie};")), "{set}");
    set.split("; ")
        .find_map(|a| a.strip_prefix("Max-Age="))
        .expect("a lasting cookie")
        .parse()
        .unwrap()
}

/// `/me` as the browser with this session cookie.
async fn me(app: &TestApp, cookie: &str) -> Reply {
    app.send("GET", "/api/v1/me", As::Cookie(cookie), None)
        .await
}

#[tokio::test]
async fn a_session_lasts_while_it_is_used_up_to_its_limit() {
    let app = test_app!();
    let used = app.setup_owner().await;
    let idle = app.sign_in(OWNER, OWNER_PASSWORD).await;

    // Used on day 29, it lasts 30 days from then, and the browser keeps the cookie that long too.
    days_pass(&app, 29).await;
    let reply = me(&app, &used).await;
    assert_eq!(reply.status, StatusCode::OK);
    let kept = kept_for(&reply, &used);
    assert!((30 * DAY - 60..=30 * DAY).contains(&kept), "{kept}");
    // Renewal is written at most hourly, so the next use sets no cookie.
    assert_eq!(me(&app, &used).await.cookie("mise_session"), None);

    // Day 31: still signed in; the one left unused since day 0 isn't.
    days_pass(&app, 2).await;
    assert_eq!(me(&app, &used).await.status, StatusCode::OK);
    assert_eq!(me(&app, &idle).await.status, StatusCode::UNAUTHORIZED);

    // However often it is used, it ends 90 days after signing in.
    days_pass(&app, 29).await;
    assert_eq!(me(&app, &used).await.status, StatusCode::OK, "day 60");
    days_pass(&app, 29).await;
    let reply = me(&app, &used).await;
    assert_eq!(reply.status, StatusCode::OK, "day 89");
    let kept = kept_for(&reply, &used);
    assert!((DAY - 60..=DAY).contains(&kept), "a day left: {kept}");
    days_pass(&app, 2).await;
    assert_eq!(
        me(&app, &used).await.status,
        StatusCode::UNAUTHORIZED,
        "day 91"
    );
}

#[tokio::test]
async fn signing_out_is_not_undone_by_renewing_the_session() {
    let app = test_app!();
    let cookie = app.setup_owner().await;
    // A day unused, so this request would renew the session's cookie.
    days_pass(&app, 1).await;
    let reply = app
        .send("POST", "/api/v1/auth/logout", As::Cookie(&cookie), None)
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    let set: Vec<_> = reply
        .headers
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .filter(|c| c.starts_with("mise_session="))
        .collect();
    assert_eq!(set.len(), 1, "only the cookie that clears it: {set:?}");
    assert_eq!(reply.session().as_deref(), Some(""));
}

#[tokio::test]
async fn only_a_browser_session_sets_a_password() {
    let app = test_app!();
    let cookie = app.setup_owner().await;
    let own = app.json("GET", "/api/v1/me", &cookie, None).await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let bea = app
        .json(
            "POST",
            "/api/v1/users",
            &cookie,
            Some(json!({"username": "bea", "password": "bea's long password"})),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let token = app
        .json(
            "POST",
            "/api/v1/me/tokens",
            &cookie,
            Some(json!({"name": "script", "scope": "read_write"})),
        )
        .await["token"]
        .as_str()
        .unwrap()
        .to_string();

    // An admin's read-write token can't set its own account's password, nor anyone else's.
    for id in [&own, &bea] {
        let reply = app
            .send(
                "PATCH",
                &format!("/api/v1/users/{id}"),
                As::Bearer(&token),
                Some(json!({"password": "taken over now"})),
            )
            .await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", reply.body);
    }
    app.sign_in(OWNER, OWNER_PASSWORD).await;
    app.sign_in("bea", "bea's long password").await;
    // It still makes other changes.
    let reply = app
        .send(
            "PATCH",
            &format!("/api/v1/users/{bea}"),
            As::Bearer(&token),
            Some(json!({"is_admin": true})),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);

    // From a browser, it can.
    app.json(
        "PATCH",
        &format!("/api/v1/users/{bea}"),
        &cookie,
        Some(json!({"password": "bea's new password"})),
    )
    .await;
    app.sign_in("bea", "bea's new password").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bad_sign_ins_sent_at_once_lock_the_account_at_five() {
    let app = test_app!();
    app.setup_owner().await;
    let login = |password: &str| {
        TestApp::request("POST", "/api/v1/auth/login", As::Nobody)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"username": OWNER, "password": password}).to_string(),
            ))
            .unwrap()
    };
    let mut attempts = tokio::task::JoinSet::new();
    for _ in 0..12 {
        let (router, req) = (app.router.clone(), login("wrong password"));
        attempts.spawn(async move { router.oneshot(req).await.unwrap().status() });
    }
    let statuses = attempts.join_all().await;
    let count = |s: StatusCode| statuses.iter().filter(|r| **r == s).count();
    assert_eq!(
        (
            count(StatusCode::UNAUTHORIZED),
            count(StatusCode::TOO_MANY_REQUESTS)
        ),
        (5, 7),
        "five passwords checked, the rest refused: {statuses:?}"
    );
    assert_eq!(
        app.read(login(OWNER_PASSWORD)).await.status,
        StatusCode::TOO_MANY_REQUESTS,
        "locked even with the right password"
    );
}

#[tokio::test]
async fn the_right_password_on_a_turned_off_account_still_counts_toward_the_lock() {
    let app = test_app!();
    let admin = app.setup_owner().await;
    let bea = app
        .json(
            "POST",
            "/api/v1/users",
            &admin,
            Some(json!({"username": "bea", "password": "bea's long password"})),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    app.json(
        "PATCH",
        &format!("/api/v1/users/{bea}"),
        &admin,
        Some(json!({"disabled": true})),
    )
    .await;
    let login = |password: &'static str| {
        app.send(
            "POST",
            "/api/v1/auth/login",
            As::Nobody,
            Some(json!({"username": "bea", "password": password})),
        )
    };
    for _ in 0..4 {
        assert_eq!(
            login("wrong password").await.status,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        login("bea's long password").await.status,
        StatusCode::FORBIDDEN,
        "the fifth attempt, with the right password, is refused as turned off"
    );
    assert_eq!(
        login("bea's long password").await.status,
        StatusCode::TOO_MANY_REQUESTS,
        "and it counted: the account is locked at five"
    );
}
