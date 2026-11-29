//! Food swaps: versions of several dishes that swap one food for another (green beans for broccoli) are raised as
//! one `food_swap` item, listed with the dishes that make the swap. Each of its three answers is kept the way the
//! `mise` curation commands keep theirs, so a rebuilt database keeps it and a pair once answered isn't asked again:
//! `alias` folds the food swapped in into the usual one, `substitute` links the two both ways, and `keep` says they
//! are unrelated, by name.

#[macro_use]
mod common;

use axum::http::StatusCode;
use common::{As, TestApp};
use mise_ingest::{curate, dishes, foods, options};
use serde_json::{Value, json};
use sqlx::PgPool;

const QUEUE: &str = "/api/v1/review-items";

/// Two dishes of three versions each: two with Broccoli, and one with Green Beans in its place.
async fn import(pool: &PgPool) {
    let dir = tempfile::tempdir().unwrap();
    let manifest = json!({
        "format": "mise-seed/1",
        "source": {"key": "seed:swap-test", "name": "Recipes the swap tests swap foods in"},
        "created": "2026-11-29T00:00:00Z",
        "media_root": ".",
    });
    std::fs::write(dir.path().join("manifest.json"), manifest.to_string()).unwrap();
    let recipe = |id: &str, title: &str, day: u32, names: &[&str]| {
        json!({
            "external_id": id,
            "title": title,
            "content_type": "recipe",
            "published_at": format!("2026-11-{day:02}T12:00:00Z"),
            "yields": [2],
            "ingredients": names.iter().map(|n| json!({"key": n, "name": n, "shipped": true, "allergens": []})).collect::<Vec<_>>(),
            "amounts": names.iter().map(|n| json!({"key": n, "servings": 2, "amount": 1, "unit": "unit"})).collect::<Vec<_>>(),
            "steps": [{"index": 1, "text": "Cook everything."}],
        })
    };
    let stir_fry = ["Jasmine Rice", "Soy Sauce", "Garlic"];
    let noodles = ["Udon Noodles", "Ginger", "Scallions"];
    let with = |base: &[&'static str], food: &'static str| {
        let mut names = base.to_vec();
        names.push(food);
        names
    };
    let lines = [
        recipe("fry-1", "Sesame Stir Fry", 1, &with(&stir_fry, "Broccoli")),
        recipe("fry-2", "Sesame Stir Fry", 2, &with(&stir_fry, "Broccoli")),
        recipe(
            "fry-3",
            "Sesame Stir Fry",
            3,
            &with(&stir_fry, "Green Beans"),
        ),
        recipe(
            "bowl-1",
            "Ginger Noodle Bowl",
            4,
            &with(&noodles, "Broccoli"),
        ),
        recipe(
            "bowl-2",
            "Ginger Noodle Bowl",
            5,
            &with(&noodles, "Broccoli"),
        ),
        recipe(
            "bowl-3",
            "Ginger Noodle Bowl",
            6,
            &with(&noodles, "Green Beans"),
        ),
    ];
    let ndjson: String = lines.iter().map(|l| format!("{l}\n")).collect();
    std::fs::write(dir.path().join("variants.ndjson"), ndjson).unwrap();
    mise_ingest::bundle::import_bundle(pool, dir.path())
        .await
        .unwrap();
}

/// The pipeline as `mise` runs it after an import: match foods, group dishes, derive their options.
async fn pipeline(pool: &PgPool) {
    foods::match_foods(pool).await.unwrap();
    dishes::group_dishes(pool).await.unwrap();
    options::derive_options(pool).await.unwrap();
}

/// Matching from scratch, as `mise match-foods --reset` does, and the stages after it.
async fn rebuild(pool: &PgPool) {
    foods::reset_matching(pool).await.unwrap();
    pipeline(pool).await;
}

async fn with_a_swap() -> Option<(TestApp, String)> {
    let app = TestApp::new().await?;
    import(&app.pool).await;
    pipeline(&app.pool).await;
    let owner = app.setup_owner().await;
    Some((app, owner))
}

/// The open `food_swap` items, as the queue lists them.
async fn items(app: &TestApp, owner: &str) -> Vec<Value> {
    let queue = app
        .json("GET", &format!("{QUEUE}?kind=food_swap"), owner, None)
        .await;
    queue["items"].as_array().unwrap().clone()
}

/// Answers one item.
async fn decide(app: &TestApp, owner: &str, item: &Value, answer: &str) {
    let path = format!("{QUEUE}/{}/decision", item["id"].as_str().unwrap());
    app.json("POST", &path, owner, Some(json!({"decision": answer})))
        .await;
}

/// How many open `food_swap` items there are, straight from the table.
async fn open(pool: &PgPool) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM review_items WHERE kind = 'food_swap' AND status = 'open'",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

/// The substitute links between the two foods, as "from → to" by name.
async fn substitutes(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT a.name || ' → ' || b.name FROM food_relations r
         JOIN foods a ON a.id = r.from_food JOIN foods b ON b.id = r.to_food
         WHERE r.kind = 'substitute' ORDER BY 1",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

/// The foods the Broccoli and Green Beans lines point at, by name.
async fn swapped_foods(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT DISTINCT f.name FROM ingredient_lines il JOIN foods f ON f.id = il.food_id
         WHERE il.raw_name IN ('Broccoli', 'Green Beans') ORDER BY 1",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn a_swap_is_listed_with_the_dishes_that_make_it() {
    let (app, owner) = test_app!(with_a_swap());
    let raised = items(&app, &owner).await;
    assert_eq!(raised.len(), 1, "{raised:#?}");
    let item = &raised[0];
    // The usual food first, then the one swapped in for it.
    assert_eq!(item["subject"], "Green Beans for Broccoli");
    assert_eq!(item["proposal"], "Green Beans can stand in for Broccoli");
    assert_eq!(item["note"], "Swapped in 2 versions of 2 dishes");
    let swap = &item["swap"];
    assert_eq!(swap["from"], "Broccoli");
    assert_eq!(swap["to"], "Green Beans");
    assert_eq!(swap["suggestion"], "substitute");
    assert_eq!(swap["variants"], 2);
    // The suggestion is the first answer.
    assert_eq!(item["verdicts"], json!(["substitute", "alias", "keep"]));
    let dishes: Vec<(&str, &str)> = swap["dishes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (d["title"].as_str().unwrap(), d["version"].as_str().unwrap()))
        .collect();
    assert_eq!(
        dishes,
        [
            ("Ginger Noodle Bowl", "with Green Beans instead of Broccoli"),
            ("Sesame Stir Fry", "with Green Beans instead of Broccoli"),
        ]
    );
    for d in swap["dishes"].as_array().unwrap() {
        let slug = d["dish_slug"].as_str().unwrap();
        app.json("GET", &format!("/api/v1/dishes/{slug}"), &owner, None)
            .await;
    }
}

#[tokio::test]
async fn substitutes_are_linked_both_ways_and_survive_a_rebuild() {
    let (app, owner) = test_app!(with_a_swap());
    let item = items(&app, &owner).await.remove(0);
    decide(&app, &owner, &item, "substitute").await;

    let both_ways = ["Broccoli → Green Beans", "Green Beans → Broccoli"];
    assert_eq!(substitutes(&app.pool).await, both_ways);
    assert_eq!(open(&app.pool).await, 0);
    let status: String =
        sqlx::query_scalar("SELECT status FROM review_items WHERE kind = 'food_swap'")
            .fetch_one(&app.pool)
            .await
            .unwrap();
    assert_eq!(status, "accepted", "the answer it suggested");

    // Deriving options again doesn't ask again, nor does matching from scratch: both foods are someone's now.
    options::derive_options(&app.pool).await.unwrap();
    assert_eq!(open(&app.pool).await, 0);
    rebuild(&app.pool).await;
    assert_eq!(substitutes(&app.pool).await, both_ways);
    assert_eq!(open(&app.pool).await, 0, "the pair was answered");

    // And the export writes the link once, for a database rebuilt from nothing.
    let ops: Vec<Value> = curate::export(&app.pool)
        .await
        .unwrap()
        .iter()
        .map(|op| json!(op))
        .filter(|op| op["op"] == "substitute")
        .collect();
    assert_eq!(
        ops,
        [json!({"op": "substitute", "food": "Broccoli", "other": "Green Beans"})]
    );
}

#[tokio::test]
async fn an_alias_folds_the_food_swapped_in_into_the_usual_one() {
    let (app, owner) = test_app!(with_a_swap());
    let item = items(&app, &owner).await.remove(0);
    decide(&app, &owner, &item, "alias").await;

    // One food covers both names, so the versions are the same and nothing is swapped.
    assert_eq!(swapped_foods(&app.pool).await, ["Broccoli"]);
    let status: String =
        sqlx::query_scalar("SELECT status FROM review_items WHERE kind = 'food_swap'")
            .fetch_one(&app.pool)
            .await
            .unwrap();
    assert_eq!(status, "edited", "not the answer it suggested");
    rebuild(&app.pool).await;
    assert_eq!(swapped_foods(&app.pool).await, ["Broccoli"]);
    assert_eq!(open(&app.pool).await, 0);
}

#[tokio::test]
async fn an_unrelated_pair_is_kept_by_name_and_not_raised_again() {
    let (app, owner) = test_app!(with_a_swap());
    let item = items(&app, &owner).await.remove(0);
    decide(&app, &owner, &item, "keep").await;

    let kept: Vec<(String, String)> = sqlx::query_as("SELECT a_name, b_name FROM unrelated_foods")
        .fetch_all(&app.pool)
        .await
        .unwrap();
    assert_eq!(kept, [("broccoli".into(), "green bean".into())]);
    assert!(substitutes(&app.pool).await.is_empty());
    assert_eq!(open(&app.pool).await, 0);

    // Matching from scratch makes both foods afresh, with new ids, and still the swap isn't asked about.
    rebuild(&app.pool).await;
    assert_eq!(swapped_foods(&app.pool).await, ["Broccoli", "Green Beans"]);
    assert_eq!(open(&app.pool).await, 0, "the pair was answered");
    let ops: Vec<Value> = curate::export(&app.pool)
        .await
        .unwrap()
        .iter()
        .map(|op| json!(op))
        .filter(|op| op["op"] == "unrelated")
        .collect();
    assert_eq!(
        ops,
        [json!({"op": "unrelated", "a": "broccoli", "b": "green bean"})]
    );
}

#[tokio::test]
async fn a_later_answer_replaces_an_earlier_one() {
    let (app, _owner) = test_app!(with_a_swap());
    // By hand, as `mise food unrelated` and `mise food substitute` do: each undoes the other.
    let apply = |op: Value| {
        let pool = app.pool.clone();
        async move {
            curate::apply(&pool, &serde_json::from_value(op).unwrap())
                .await
                .unwrap()
        }
    };
    apply(json!({"op": "unrelated", "a": "Broccoli", "b": "Green Beans"})).await;
    apply(json!({"op": "substitute", "food": "Green Beans", "other": "Broccoli"})).await;
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM unrelated_foods")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(kept, 0);
    assert_eq!(substitutes(&app.pool).await.len(), 2);

    apply(json!({"op": "unrelated", "a": "Green Beans", "b": "Broccoli"})).await;
    assert!(substitutes(&app.pool).await.is_empty());
}

#[tokio::test]
async fn a_swap_takes_only_its_own_answers() {
    let (app, owner) = test_app!(with_a_swap());
    let item = items(&app, &owner).await.remove(0);
    let path = format!("{QUEUE}/{}/decision", item["id"].as_str().unwrap());
    let reply = app
        .send(
            "POST",
            &path,
            As::Cookie(&owner),
            Some(json!({"decision": "accept"})),
        )
        .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.body);
    assert!(
        reply.body["error"]
            .as_str()
            .unwrap()
            .contains("alias, substitute or keep"),
        "{}",
        reply.body
    );
    assert_eq!(open(&app.pool).await, 1);
}
