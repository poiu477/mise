//! What households chose for a food (a pantry staple, a weight unit, a tick on a week's list) outlives the food: a
//! merge moves it to the food merged into, and matching from scratch (`mise match-foods --reset`) moves it to the
//! food the same lines match again. Neither used to: the staples and weight units cascaded away with the food, and
//! the ticks were left naming a food that was gone.

#[macro_use]
mod common;

use common::TestApp;
use mise_ingest::{curate, foods};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

/// A week far from any real one, so nothing here meets a plan someone made.
const WEEK: &str = "2027-01-04";

/// One recipe naming red onions two ways, each of which matching makes a food of its own.
async fn import(pool: &PgPool) {
    let dir = tempfile::tempdir().unwrap();
    let manifest = json!({
        "format": "mise-seed/1",
        "source": {"key": "seed:choices-test", "name": "A recipe the household choice tests use"},
        "created": "2026-11-29T00:00:00Z",
        "media_root": ".",
    });
    std::fs::write(dir.path().join("manifest.json"), manifest.to_string()).unwrap();
    let names = ["Red Onions", "Red Onions", "Red Onion, Diced", "Garlic"];
    let recipe = json!({
        "external_id": "salsa",
        "title": "Charred Onion Salsa",
        "content_type": "recipe",
        "published_at": "2026-11-01T12:00:00Z",
        "yields": [2],
        "ingredients": names.iter().enumerate().map(|(i, n)| json!({"key": format!("{i}"), "name": n, "shipped": true, "allergens": []})).collect::<Vec<_>>(),
        "amounts": names.iter().enumerate().map(|(i, _)| json!({"key": format!("{i}"), "servings": 2, "amount": 1, "unit": "unit"})).collect::<Vec<_>>(),
        "steps": [{"index": 1, "text": "Char the onions."}],
    });
    std::fs::write(dir.path().join("variants.ndjson"), format!("{recipe}\n")).unwrap();
    mise_ingest::bundle::import_bundle(pool, dir.path())
        .await
        .unwrap();
}

async fn with_two_onions() -> Option<(TestApp, String)> {
    let app = TestApp::new().await?;
    import(&app.pool).await;
    foods::match_foods(&app.pool).await.unwrap();
    let owner = app.setup_owner().await;
    Some((app, owner))
}

async fn food(pool: &PgPool, name: &str) -> Uuid {
    sqlx::query_scalar("SELECT id FROM foods WHERE name = $1")
        .bind(name)
        .fetch_one(pool)
        .await
        .unwrap_or_else(|e| panic!("no food named {name}: {e}"))
}

/// Makes `food` a staple, reads it in `unit`, and ticks it off the week's list, as the web app does.
async fn choose(app: &TestApp, owner: &str, food: Uuid, unit: &str, ticked: bool) {
    let staple = json!({"week": WEEK, "food_id": food});
    app.json("POST", "/api/v1/pantry-staples", owner, Some(staple))
        .await;
    let weights = json!({"week": WEEK, "food_id": food, "weight_unit": unit});
    app.json("PUT", "/api/v1/shopping/food-weights", owner, Some(weights))
        .await;
    let mark = json!({"week": WEEK, "key": food.to_string(), "checked": ticked});
    app.json("PUT", "/api/v1/shopping/marks", owner, Some(mark))
        .await;
}

/// What the household chose for `food`: (staple, weight unit, ticked in WEEK).
async fn chosen(pool: &PgPool, food: Uuid) -> (bool, Option<String>, Option<bool>) {
    let staple: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pantry_staples WHERE food_id = $1)")
            .bind(food)
            .fetch_one(pool)
            .await
            .unwrap();
    let unit: Option<String> =
        sqlx::query_scalar("SELECT weight_unit FROM food_weight_units WHERE food_id = $1")
            .bind(food)
            .fetch_optional(pool)
            .await
            .unwrap();
    let ticked: Option<bool> = sqlx::query_scalar(
        "SELECT checked FROM shopping_marks WHERE item_key = $1 AND week = $2::date",
    )
    .bind(food.to_string())
    .bind(WEEK)
    .fetch_optional(pool)
    .await
    .unwrap();
    (staple, unit, ticked)
}

/// Marks that name no food there is now.
async fn orphaned_marks(pool: &PgPool) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM shopping_marks m WHERE NOT EXISTS (SELECT 1 FROM foods f WHERE f.id::text = m.item_key)",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn a_merge_moves_a_households_choices_to_the_food_merged_into() {
    let (app, owner) = test_app!(with_two_onions());
    let (onions, diced) = (
        food(&app.pool, "Red Onions").await,
        food(&app.pool, "Red Onion, Diced").await,
    );
    choose(&app, &owner, diced, "metric", true).await;

    curate::apply(
        &app.pool,
        &curate::Op::Merge {
            from: "Red Onion, Diced".into(),
            into: "Red Onions".into(),
        },
    )
    .await
    .unwrap();

    assert_eq!(
        chosen(&app.pool, onions).await,
        (true, Some("metric".into()), Some(true))
    );
    assert_eq!(orphaned_marks(&app.pool).await, 0);
}

#[tokio::test]
async fn where_both_foods_had_a_choice_the_one_merged_into_keeps_its_own() {
    let (app, owner) = test_app!(with_two_onions());
    let (onions, diced) = (
        food(&app.pool, "Red Onions").await,
        food(&app.pool, "Red Onion, Diced").await,
    );
    choose(&app, &owner, onions, "oz", false).await;
    choose(&app, &owner, diced, "metric", true).await;

    curate::apply(
        &app.pool,
        &curate::Op::Merge {
            from: "Red Onion, Diced".into(),
            into: "Red Onions".into(),
        },
    )
    .await
    .unwrap();

    assert_eq!(
        chosen(&app.pool, onions).await,
        (true, Some("oz".into()), Some(false))
    );
    assert_eq!(orphaned_marks(&app.pool).await, 0);
}

#[tokio::test]
async fn matching_from_scratch_moves_them_to_the_food_the_lines_match_again() {
    let (app, owner) = test_app!(with_two_onions());
    let before = food(&app.pool, "Red Onions").await;
    choose(&app, &owner, before, "lb", true).await;

    let stats = foods::reset_matching(&app.pool).await.unwrap();
    assert!(
        stats.lines_matched > 0,
        "the reset matched again: {stats:?}"
    );

    let after = food(&app.pool, "Red Onions").await;
    assert_ne!(before, after, "matching made the food afresh");
    assert_eq!(
        chosen(&app.pool, after).await,
        (true, Some("lb".into()), Some(true))
    );
    assert_eq!(orphaned_marks(&app.pool).await, 0);

    // A food a person made is kept by a reset, and so are the choices on it.
    let garlic = food(&app.pool, "Garlic").await;
    curate::apply(
        &app.pool,
        &curate::Op::Keep {
            food: "Garlic".into(),
        },
    )
    .await
    .unwrap();
    choose(&app, &owner, garlic, "oz", false).await;
    foods::reset_matching(&app.pool).await.unwrap();
    assert_eq!(food(&app.pool, "Garlic").await, garlic);
    assert_eq!(
        chosen(&app.pool, garlic).await,
        (true, Some("oz".into()), Some(false))
    );
}
