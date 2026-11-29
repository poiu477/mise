//! Single sign-on end to end. A fake OpenID Connect provider runs inside each test (discovery, signing keys and a
//! token endpoint that checks PKCE) and signs its own ID tokens with RS256, ES256 and EdDSA, independently of the
//! openidconnect crate that mise verifies them with. Each test runs on its own throwaway database (see `common`).

#[macro_use]
mod common;

use std::collections::HashMap;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use axum::{
    Form, Json, Router,
    extract::State,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::Engine;
use common::{As, HOST, TestApp};
use mise_api::auth::oidc::OidcConfig;
use openidconnect::IssuerUrl;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const CLIENT_ID: &str = "mise-test";

fn b64(bytes: impl AsRef<[u8]>) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

// --- The fake provider ----------------------------------------------------------------------------------------

/// The provider's signing keys, plus an impostor RSA key that claims the real key's id, and the RSA key the provider
/// rotates to.
struct Keys {
    rsa: rsa::PrivateKey,
    impostor: rsa::PrivateKey,
    next: rsa::PrivateKey,
    ec: p256::ecdsa::SigningKey,
    ed: ed25519_dalek::SigningKey,
}

/// RSA key generation is slow, so the keys are made once per test run.
fn keys() -> &'static Keys {
    static KEYS: OnceLock<Keys> = OnceLock::new();
    KEYS.get_or_init(|| {
        let mut rng = rand::rng();
        Keys {
            rsa: rsa::PrivateKey::new(&mut rng, 2048).unwrap(),
            impostor: rsa::PrivateKey::new(&mut rng, 2048).unwrap(),
            next: rsa::PrivateKey::new(&mut rng, 2048).unwrap(),
            // Fixed test-only keys: any 32 bytes make a valid P-256 scalar here and an Ed25519 seed.
            ec: p256::ecdsa::SigningKey::from_slice(&[7u8; 32]).unwrap(),
            ed: ed25519_dalek::SigningKey::from_bytes(&[9u8; 32]),
        }
    })
}

#[derive(Clone, Copy, Debug)]
enum Alg {
    Rs256,
    Es256,
    EdDsa,
    /// RS256 under the real key's id, signed with a key the provider never published.
    ForgedRs256,
    /// RS256 with the key the provider rotates to, under its own id.
    NextRs256,
    /// RS256 under an id the provider never published, signed with the key it rotates to.
    UnknownKid,
}

/// A signed JWT: `header.claims.signature`, each part base64url.
fn sign(alg: Alg, claims: &Value) -> String {
    let k = keys();
    let (name, kid) = match alg {
        Alg::Rs256 | Alg::ForgedRs256 => ("RS256", "rsa"),
        Alg::NextRs256 => ("RS256", "rsa-2"),
        Alg::UnknownKid => ("RS256", "nobody-knows"),
        Alg::Es256 => ("ES256", "ec"),
        Alg::EdDsa => ("EdDSA", "ed"),
    };
    let header = json!({"alg": name, "kid": kid, "typ": "JWT"});
    let input = format!("{}.{}", b64(header.to_string()), b64(claims.to_string()));
    let signature: Vec<u8> = match alg {
        Alg::Rs256 | Alg::ForgedRs256 | Alg::NextRs256 | Alg::UnknownKid => {
            use rsa::signature::{SignatureEncoding, Signer};
            let key = match alg {
                Alg::Rs256 => &k.rsa,
                Alg::ForgedRs256 => &k.impostor,
                _ => &k.next,
            };
            rsa::pkcs1v15::SigningKey::<sha2::Sha256>::new(key.clone())
                .sign(input.as_bytes())
                .to_vec()
        }
        Alg::Es256 => {
            use p256::ecdsa::signature::Signer;
            let sig: p256::ecdsa::Signature = k.ec.sign(input.as_bytes());
            sig.to_bytes().to_vec()
        }
        Alg::EdDsa => {
            use ed25519_dalek::Signer;
            k.ed.sign(input.as_bytes()).to_bytes().to_vec()
        }
    };
    format!("{input}.{}", b64(signature))
}

/// A big-endian number as a JSON Web Key writes it: no leading zero bytes (RFC 7518, section 6.3.1).
fn unsigned(bytes: &[u8]) -> Vec<u8> {
    let first = bytes
        .iter()
        .position(|b| *b != 0)
        .unwrap_or(bytes.len() - 1);
    bytes[first..].to_vec()
}

/// The published keys: the first RSA key, or once `rotated`, the next one in its place.
fn jwks(rotated: bool) -> Value {
    use rsa::traits::PublicKeyParts;
    let k = keys();
    let (kid, rsa) = if rotated {
        ("rsa-2", &k.next)
    } else {
        ("rsa", &k.rsa)
    };
    // Uncompressed SEC1: 0x04, then x and y (32 bytes each for P-256).
    let point = k.ec.verifying_key().to_sec1_point(false);
    let (x, y) = point.as_bytes()[1..].split_at(32);
    json!({"keys": [
        {"kty": "RSA", "kid": kid, "use": "sig", "alg": "RS256",
         "n": b64(unsigned(&rsa.n().to_be_bytes())), "e": b64(unsigned(&rsa.e().to_be_bytes()))},
        {"kty": "EC", "kid": "ec", "use": "sig", "alg": "ES256", "crv": "P-256",
         "x": b64(x), "y": b64(y)},
        {"kty": "OKP", "kid": "ed", "use": "sig", "alg": "EdDSA", "crv": "Ed25519",
         "x": b64(k.ed.verifying_key().to_bytes())},
    ]})
}

/// What the provider will put in the ID token for one authorization code.
struct Grant {
    challenge: String,
    alg: Alg,
    claims: Value,
}

struct Provider {
    issuer: String,
    grants: Mutex<HashMap<String, Grant>>,
    /// The RSA key has been rotated: the next one is published in place of the first.
    rotated: AtomicBool,
    /// How many times the keys were fetched.
    jwks_fetches: AtomicUsize,
}

async fn published_keys(State(p): State<Arc<Provider>>) -> Json<Value> {
    p.jwks_fetches.fetch_add(1, Ordering::SeqCst);
    Json(jwks(p.rotated.load(Ordering::SeqCst)))
}

async fn discovery(State(p): State<Arc<Provider>>) -> Json<Value> {
    Json(json!({
        "issuer": p.issuer,
        "authorization_endpoint": format!("{}/authorize", p.issuer),
        "token_endpoint": format!("{}/token", p.issuer),
        "jwks_uri": format!("{}/jwks", p.issuer),
        "response_types_supported": ["code"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["RS256", "ES256", "EdDSA"],
    }))
}

/// Swap a code for tokens, as a real provider would: once only, and only with the PKCE verifier that matches.
async fn token(State(p): State<Arc<Provider>>, Form(f): Form<HashMap<String, String>>) -> Response {
    let refuse = |why: &str| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid_grant", "error_description": why})),
        )
            .into_response()
    };
    if f.get("grant_type").map(String::as_str) != Some("authorization_code") {
        return refuse("not an authorization code grant");
    }
    let Some(grant) = f
        .get("code")
        .and_then(|c| p.grants.lock().unwrap().remove(c))
    else {
        return refuse("unknown or used code");
    };
    let verifier = f.get("code_verifier").cloned().unwrap_or_default();
    if b64(Sha256::digest(verifier.as_bytes())) != grant.challenge {
        return refuse("PKCE verifier doesn't match the challenge");
    }
    Json(json!({
        "access_token": "test-access-token",
        "token_type": "Bearer",
        "expires_in": 3600,
        "id_token": sign(grant.alg, &grant.claims),
    }))
    .into_response()
}

async fn provider() -> Arc<Provider> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let p = Arc::new(Provider {
        issuer: format!("http://{}", listener.local_addr().unwrap()),
        grants: Mutex::default(),
        rotated: AtomicBool::new(false),
        jwks_fetches: AtomicUsize::new(0),
    });
    let app = Router::new()
        .route("/.well-known/openid-configuration", get(discovery))
        .route("/jwks", get(published_keys))
        .route("/token", post(token))
        .with_state(p.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    p
}

// --- mise, set up to use it -----------------------------------------------------------------------------------

/// The app with single sign-on through the fake provider.
struct Sso {
    app: TestApp,
    idp: Arc<Provider>,
    /// Each sign-in's state cookie, by the state it carries: what the browser that started it holds.
    browser: std::sync::Mutex<HashMap<String, String>>,
}

impl Deref for Sso {
    type Target = TestApp;

    fn deref(&self) -> &TestApp {
        &self.app
    }
}

/// One sign-in as the browser sees it: where mise sent it, and the session it got.
struct Finished {
    status: StatusCode,
    location: String,
    cookie: Option<String>,
}

impl Sso {
    /// Start the fake provider and an app that trusts it, letting anyone it signs in make an account; None when
    /// there is no database (outside CI).
    async fn new() -> Option<Sso> {
        Sso::with(None, true).await
    }

    /// As `new`, with sign-in limited to `allowed_group` and accounts made at sign-in only when `open_signup`.
    async fn with(allowed_group: Option<&str>, open_signup: bool) -> Option<Sso> {
        let idp = provider().await;
        let app = TestApp::with_oidc(OidcConfig {
            issuer: IssuerUrl::new(idp.issuer.clone()).unwrap(),
            client_id: CLIENT_ID.into(),
            client_secret: Some("test-secret".into()),
            name: "Test sign-on".into(),
            scopes: vec!["email".into(), "profile".into()],
            admin_group: Some("mise-admins".into()),
            household: None,
            allowed_group: allowed_group.map(str::to_owned),
            open_signup,
        })
        .await?;
        Some(Sso {
            app,
            idp,
            browser: Default::default(),
        })
    }

    /// Start a sign-in and check the redirect to the provider; returns the state and nonce it carries.
    async fn begin(&self, return_to: &str) -> (String, String) {
        let reply = self
            .send(
                "GET",
                &format!("/api/auth/oidc/start?return_to={return_to}"),
                As::Nobody,
                None,
            )
            .await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER);
        let cookie = reply
            .cookie("mise_oidc_state")
            .expect("starting a sign-in sets the state cookie");
        assert!(
            cookie.contains("HttpOnly") && cookie.contains("SameSite=Lax"),
            "{cookie}"
        );
        let to = url::Url::parse(reply.header(header::LOCATION).unwrap()).unwrap();
        assert_eq!(
            to.as_str().split('?').next().unwrap(),
            format!("{}/authorize", self.idp.issuer)
        );
        let q: HashMap<String, String> = to.query_pairs().into_owned().collect();
        assert_eq!(q["client_id"], CLIENT_ID);
        assert_eq!(q["response_type"], "code");
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(
            q["redirect_uri"],
            format!("http://{HOST}/api/auth/oidc/callback")
        );
        let scopes: Vec<&str> = q["scope"].split(' ').collect();
        assert!(
            ["openid", "email", "profile"]
                .iter()
                .all(|s| scopes.contains(s))
        );
        // The challenge is kept for the token endpoint to check the verifier against.
        self.idp.grants.lock().unwrap().insert(
            format!("code-for-{}", q["state"]),
            Grant {
                challenge: q["code_challenge"].clone(),
                alg: Alg::Rs256,
                claims: Value::Null,
            },
        );
        let value = format!("mise_oidc_state={}", cookie.split(';').next().unwrap());
        self.browser
            .lock()
            .unwrap()
            .insert(q["state"].clone(), value);
        (q["state"].clone(), q["nonce"].clone())
    }

    /// The provider sends the browser that started the sign-in back with a code; mise exchanges it for an ID token
    /// with these claims.
    async fn finish(&self, state: &str, alg: Alg, claims: Value) -> Finished {
        let cookie = self.browser.lock().unwrap().get(state).cloned();
        self.finish_in(cookie.as_deref(), state, alg, claims).await
    }

    /// As `finish`, in a browser holding this state cookie (`mise_oidc_state=…`), or none.
    async fn finish_in(
        &self,
        cookie: Option<&str>,
        state: &str,
        alg: Alg,
        claims: Value,
    ) -> Finished {
        let code = format!("code-for-{state}");
        if let Some(g) = self.idp.grants.lock().unwrap().get_mut(&code) {
            g.alg = alg;
            g.claims = claims;
        }
        let mut req = TestApp::request(
            "GET",
            &format!("/api/auth/oidc/callback?code={code}&state={state}"),
            As::Nobody,
        );
        if let Some(cookie) = cookie {
            req = req.header(header::COOKIE, cookie);
        }
        let reply = self
            .read(req.body(axum::body::Body::empty()).unwrap())
            .await;
        Finished {
            status: reply.status,
            location: reply
                .header(header::LOCATION)
                .unwrap_or_default()
                .to_string(),
            cookie: reply.session().filter(|v| !v.is_empty()),
        }
    }

    /// The whole round trip with the provider's usual claims for this person.
    async fn sign_in(&self, alg: Alg, person: Value) -> Finished {
        let (state, nonce) = self.begin("/plan").await;
        self.finish(&state, alg, self.claims(&nonce, person)).await
    }

    /// Standard claims for this provider and client, with the person's own on top.
    fn claims(&self, nonce: &str, person: Value) -> Value {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let mut c = json!({
            "iss": self.idp.issuer, "aud": CLIENT_ID, "iat": now, "exp": now + 300, "nonce": nonce,
        });
        c.as_object_mut()
            .unwrap()
            .extend(person.as_object().unwrap().clone());
        c
    }

    /// How many accounts exist, to check that a sign-in made one or didn't.
    async fn users(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM users")
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

fn alice(groups: &[&str]) -> Value {
    json!({
        "sub": "alice-1", "email": "Alice@Example.test", "email_verified": true,
        "name": "Alice Example", "preferred_username": "alice", "groups": groups,
    })
}

fn signed_in(f: &Finished, to: &str) -> String {
    assert_eq!(f.status, StatusCode::SEE_OTHER);
    assert_eq!(f.location, to, "should continue where the sign-in started");
    f.cookie.clone().expect("a session cookie")
}

/// Sent back to the sign-in page with this message, and no session.
fn refused(f: &Finished, message: &str) {
    assert_eq!(f.status, StatusCode::SEE_OTHER);
    let shown = f.location.strip_prefix("/login?error=").map(|e| {
        url::form_urlencoded::parse(format!("e={e}").as_bytes())
            .next()
            .unwrap()
            .1
            .into_owned()
    });
    assert_eq!(shown.as_deref(), Some(message), "went to {:?}", f.location);
    assert!(
        f.cookie.is_none(),
        "a refused sign-in must not get a session"
    );
}

const DIDNT_WORK: &str = "Single sign-on didn't work. Try again.";
const EXPIRED: &str = "That sign-in expired. Try again.";
const ANOTHER_BROWSER: &str = "That sign-in didn't start in this browser. Try again.";
const NO_ACCOUNT: &str =
    "There's no account here for you yet: ask an admin to add one with your email address.";
const NOT_LET_IN: &str = "Your account at the sign-in provider isn't one this install lets in.";

// --- The tests ------------------------------------------------------------------------------------------------

#[tokio::test]
async fn a_new_person_signs_in_and_comes_back_to_the_same_account() {
    let app = test_app!(Sso::new());
    let first = signed_in(
        &app.sign_in(Alg::Rs256, alice(&["cooks", "mise-admins"]))
            .await,
        "/plan",
    );
    let me = app.json("GET", "/api/v1/me", &first, None).await;
    assert_eq!(me["username"], "alice");
    assert_eq!(me["display_name"], "Alice Example");
    assert_eq!(
        me["email"], "alice@example.test",
        "emails are kept in lower case"
    );
    assert_eq!(
        me["is_admin"], true,
        "a member of OIDC_ADMIN_GROUP is an admin"
    );
    assert_eq!(me["household"]["name"], "Alice Example's household");
    assert_eq!(me["has_password"], false);

    // The same identity again finds the same account, and admin follows the groups at every sign-in.
    let again = signed_in(&app.sign_in(Alg::Rs256, alice(&["cooks"])).await, "/plan");
    let me2 = app.json("GET", "/api/v1/me", &again, None).await;
    assert_eq!(me2["id"], me["id"]);
    assert_eq!(me2["is_admin"], false);
    assert_eq!(app.users().await, 1);
}

#[tokio::test]
async fn tokens_signed_with_each_accepted_algorithm_verify() {
    let app = test_app!(Sso::new());
    for (alg, sub) in [(Alg::Rs256, "rs"), (Alg::Es256, "es"), (Alg::EdDsa, "ed")] {
        let person = json!({"sub": sub, "preferred_username": sub});
        let cookie = signed_in(&app.sign_in(alg, person).await, "/plan");
        let me = app.json("GET", "/api/v1/me", &cookie, None).await;
        assert_eq!(me["username"], sub, "{alg:?}");
    }
    assert_eq!(app.users().await, 3);
}

#[tokio::test]
async fn only_a_verified_email_links_to_an_existing_account() {
    let app = test_app!(Sso::new());
    // An admin made through first-run setup adds Bea, who has a local password and an email.
    let admin = app.setup_owner().await;
    let bea = app
        .json(
            "POST",
            "/api/v1/users",
            &admin,
            Some(json!({"username": "bea", "password": "bea's long password", "email": "bea@example.test"})),
        )
        .await;

    // An unverified email proves nothing: a new account, without the email.
    let unverified = json!({"sub": "bea-x", "email": "bea@example.test", "email_verified": false, "preferred_username": "bea"});
    let cookie = signed_in(&app.sign_in(Alg::Es256, unverified).await, "/plan");
    let me = app.json("GET", "/api/v1/me", &cookie, None).await;
    assert_ne!(me["id"], bea["id"]);
    assert_eq!(me["username"], "bea2", "a taken username gets a number");
    assert_eq!(me["email"], Value::Null);

    // A verified one links to Bea's own account.
    let verified = json!({"sub": "bea-1", "email": "BEA@example.test", "email_verified": true});
    let cookie = signed_in(&app.sign_in(Alg::Es256, verified).await, "/plan");
    let me = app.json("GET", "/api/v1/me", &cookie, None).await;
    assert_eq!(me["id"], bea["id"]);
    assert_eq!(me["has_password"], true, "linking keeps the local password");
}

#[tokio::test]
async fn forged_or_mismatched_tokens_are_refused() {
    let app = test_app!(Sso::new());
    let person = || json!({"sub": "mallory", "preferred_username": "mallory"});

    // Signed with a key the provider never published, under the real key's id.
    refused(&app.sign_in(Alg::ForgedRs256, person()).await, DIDNT_WORK);

    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    // Each case: what's wrong, and the claims that make it so (laid over an otherwise good token).
    let cases = [
        ("another sign-in's nonce", json!({"nonce": "not-the-nonce"})),
        ("another client's token", json!({"aud": "someone-else"})),
        (
            "another issuer's token",
            json!({"iss": "https://elsewhere.example"}),
        ),
        (
            "an expired token",
            json!({"iat": now - 7200, "exp": now - 3600}),
        ),
    ];
    for (what, wrong) in cases {
        let (state, nonce) = app.begin("/plan").await;
        let mut claims = app.claims(&nonce, person());
        claims
            .as_object_mut()
            .unwrap()
            .extend(wrong.as_object().unwrap().clone());
        let f = app.finish(&state, Alg::Rs256, claims).await;
        assert!(f.cookie.is_none(), "{what} must not sign in");
        refused(&f, DIDNT_WORK);
    }
    assert_eq!(app.users().await, 0);
}

#[tokio::test]
async fn a_sign_in_finishes_once_and_only_with_its_own_state() {
    let app = test_app!(Sso::new());
    let (state, nonce) = app.begin("/dishes/x").await;
    let claims = app.claims(&nonce, alice(&[]));
    signed_in(
        &app.finish(&state, Alg::Rs256, claims.clone()).await,
        "/dishes/x",
    );
    // Replaying the same reply (code and state) is refused: the state was used up.
    refused(&app.finish(&state, Alg::Rs256, claims).await, EXPIRED);
    // So is a state mise never issued (no browser started it).
    refused(
        &app.finish("made-up-state", Alg::Rs256, alice(&[])).await,
        ANOTHER_BROWSER,
    );
    // And a reply with no code.
    let reply = app
        .send(
            "GET",
            &format!("/api/auth/oidc/callback?state={state}"),
            As::Nobody,
            None,
        )
        .await;
    assert_eq!(
        reply.header(header::LOCATION).unwrap(),
        "/login?error=The+sign-in+reply+was+incomplete."
    );
}

#[tokio::test]
async fn a_turned_off_account_cannot_sign_in() {
    let app = test_app!(Sso::new());
    signed_in(&app.sign_in(Alg::EdDsa, alice(&[])).await, "/plan");
    sqlx::query("UPDATE users SET disabled = true")
        .execute(&app.pool)
        .await
        .unwrap();
    refused(
        &app.sign_in(Alg::EdDsa, alice(&[])).await,
        "This account is turned off.",
    );
}

#[tokio::test]
async fn a_sign_in_finishes_only_in_the_browser_that_started_it() {
    // Mallory starts a sign-in to her own account, then gets Bob's browser to open the reply: without the cookie
    // her browser holds, Bob's browser is refused, and isn't signed in to her account.
    let app = test_app!(Sso::new());
    let (state, nonce) = app.begin("/plan").await;
    let mallory = json!({"sub": "mallory", "preferred_username": "mallory"});
    let claims = app.claims(&nonce, mallory);
    refused(
        &app.finish_in(None, &state, Alg::Rs256, claims.clone())
            .await,
        ANOTHER_BROWSER,
    );
    // Another sign-in's cookie is no better.
    let (other, _) = app.begin("/plan").await;
    let others = app.browser.lock().unwrap()[&other].clone();
    refused(
        &app.finish_in(Some(&others), &state, Alg::Rs256, claims.clone())
            .await,
        ANOTHER_BROWSER,
    );
    assert_eq!(app.users().await, 0);
    // Her own browser still finishes it.
    signed_in(&app.finish(&state, Alg::Rs256, claims).await, "/plan");
}

#[tokio::test]
async fn by_default_only_people_with_an_account_sign_in() {
    let app = test_app!(Sso::with(None, false));
    // A stranger the provider vouches for gets no account.
    refused(&app.sign_in(Alg::Rs256, alice(&[])).await, NO_ACCOUNT);
    assert_eq!(app.users().await, 0);

    // One an admin added, by the email the provider vouches for, signs in to it.
    let admin = app.setup_owner().await;
    let cook = app
        .json(
            "POST",
            "/api/v1/users",
            &admin,
            Some(json!({"username": "alice", "email": "alice@example.test"})),
        )
        .await;
    let cookie = signed_in(&app.sign_in(Alg::Rs256, alice(&[])).await, "/plan");
    let me = app.json("GET", "/api/v1/me", &cookie, None).await;
    assert_eq!(me["id"], cook["id"]);
}

#[tokio::test]
async fn an_allowed_group_decides_who_signs_in() {
    let app = test_app!(Sso::with(Some("mise-users"), false));
    refused(
        &app.sign_in(Alg::Rs256, alice(&["cooks"])).await,
        NOT_LET_IN,
    );
    assert_eq!(app.users().await, 0);
    // A member gets an account; so does an admin-group member.
    signed_in(
        &app.sign_in(Alg::Rs256, alice(&["mise-users"])).await,
        "/plan",
    );
    let bea = json!({"sub": "bea-1", "preferred_username": "bea", "groups": ["mise-admins"]});
    signed_in(&app.sign_in(Alg::Rs256, bea).await, "/plan");
    assert_eq!(app.users().await, 2);
    // Leaving the group at the provider ends signing in.
    refused(&app.sign_in(Alg::Rs256, alice(&[])).await, NOT_LET_IN);
}

#[tokio::test]
async fn an_admins_email_never_links_to_a_sign_on() {
    let app = test_app!(Sso::new());
    app.setup_owner().await;
    sqlx::query("UPDATE users SET email = 'owner@example.test' WHERE is_admin")
        .execute(&app.pool)
        .await
        .unwrap();
    let claimant = json!({"sub": "x-1", "email": "owner@example.test", "email_verified": true, "preferred_username": "owner"});
    refused(
        &app.sign_in(Alg::Rs256, claimant).await,
        "That email address belongs to an admin account, which single sign-on doesn't take over: sign in with its password.",
    );
    assert_eq!(app.users().await, 1);
}

#[tokio::test]
async fn a_provider_that_rotates_its_key_still_signs_people_in() {
    let app = test_app!(Sso::new());
    signed_in(&app.sign_in(Alg::Rs256, alice(&[])).await, "/plan");
    assert_eq!(app.idp.jwks_fetches.load(Ordering::SeqCst), 1);

    // The provider swaps its RSA key for a new one, under a new id: mise fetches the keys again, once.
    app.idp.rotated.store(true, Ordering::SeqCst);
    let cookie = signed_in(&app.sign_in(Alg::NextRs256, alice(&[])).await, "/plan");
    assert_eq!(
        app.json("GET", "/api/v1/me", &cookie, None).await["username"],
        "alice"
    );
    signed_in(&app.sign_in(Alg::NextRs256, alice(&[])).await, "/plan");
    assert_eq!(app.idp.jwks_fetches.load(Ordering::SeqCst), 2);

    // A token under the old key, or one the provider never published, is refused; and right after fetching them,
    // mise doesn't fetch the keys again for an id it doesn't know.
    refused(&app.sign_in(Alg::Rs256, alice(&[])).await, DIDNT_WORK);
    refused(&app.sign_in(Alg::UnknownKid, alice(&[])).await, DIDNT_WORK);
    assert_eq!(app.idp.jwks_fetches.load(Ordering::SeqCst), 2);
}
