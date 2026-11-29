//! Review queues: what the import pipeline left for a person to decide (`review_items`), answered from the web
//! app by an admin. Five kinds are asked here: a food matched to a name that could mean more than one food, a
//! food that may be a kind of another, two foods that may be one food written two ways, a food some versions of
//! several dishes swap for another, and a copied version too unlike its original to join its dish.
//!
//! A decision is stored exactly as the `mise` commands store it, so re-running a stage keeps it: a food decision is
//! a curation operation (`mise_ingest::curate`), which makes the food a person's own (`origin = 'user'`), and a dish
//! decision is a row in `dish_decisions` (`mise_ingest::dish_decisions`). `mise food export` and `mise dish export`
//! write them back out as curation files. The operation and the item's answer commit together.

use axum::{Extension, Json, extract::State};
use mise_ingest::curate::{self, Op, Refused};
use mise_ingest::dish_decisions::{self, Decision, Record};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Postgres, Transaction};
use std::collections::HashMap;
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    AppState,
    auth::CurrentUser,
    error::{ApiError, ApiResult},
    extract::{JsonBody, Path, Query},
};

/// What a review item asks.
#[derive(Serialize, Deserialize, ToSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReviewKind {
    /// A name that could mean more than one food was given a food of its own: is it right? ("pepper": black or
    /// bell?)
    FoodMatch,
    /// A new food may be a kind of another: "Garden Tomato" under "Tomato".
    FoodParent,
    /// Two foods may be one food written two ways: "Kale" and "Chopped Kale".
    FoodDuplicate,
    /// Versions of several dishes swap one food for another: green beans for broccoli. Another name for one food,
    /// a substitute, or unrelated?
    FoodSwap,
    /// A copied version is too unlike its original to join its dish without asking.
    DishMerge,
}

impl ReviewKind {
    /// As `review_items.kind` stores it.
    fn as_str(self) -> &'static str {
        match self {
            ReviewKind::FoodMatch => "food_match",
            ReviewKind::FoodParent => "food_parent",
            ReviewKind::FoodDuplicate => "food_duplicate",
            ReviewKind::FoodSwap => "food_swap",
            ReviewKind::DishMerge => "dish_merge",
        }
    }

    fn from_str(kind: &str) -> Option<ReviewKind> {
        EVERY_KIND.into_iter().find(|k| k.as_str() == kind)
    }

    /// The answers an item of this kind takes.
    fn verdicts(self) -> Vec<Verdict> {
        match self {
            ReviewKind::FoodMatch => vec![Verdict::Accept, Verdict::Edit],
            ReviewKind::FoodParent => vec![Verdict::Accept, Verdict::Reject, Verdict::Edit],
            // Accept folds the two into one food, reject says they are different, edit files one under the other.
            ReviewKind::FoodDuplicate => vec![Verdict::Accept, Verdict::Reject, Verdict::Edit],
            // Each item lists the one it suggests first.
            ReviewKind::FoodSwap => vec![Verdict::Alias, Verdict::Substitute, Verdict::Keep],
            ReviewKind::DishMerge => vec![Verdict::Accept, Verdict::Reject],
        }
    }
}

/// An answer to a review item.
#[derive(Serialize, Deserialize, ToSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// The proposal is right: keep the food as matched, make it a kind of the proposed food, join the two dishes.
    Accept,
    /// The proposal is wrong: the food stays where it is, the dishes stay apart (and aren't proposed again).
    Reject,
    /// Something else is right: the food is a kind of `parent`, or the same food as `same_as`.
    Edit,
    /// For a food swap: the two are one food under two names, so the one swapped in folds into the usual one.
    Alias,
    /// For a food swap: either can stand in for the other (a `substitute` link both ways).
    Substitute,
    /// For a food swap: they are unrelated, and the swap isn't asked about again.
    Keep,
}

/// One dish of a doubtful merge.
#[derive(Serialize, ToSchema)]
pub struct DishRef {
    /// The version's title, cleaned as dishes are named: "Pepper Steak Skillet".
    pub title: String,
    /// The address of the dish it is in now, when it still is in one.
    pub dish_slug: Option<String>,
}

/// The two sides of a doubtful dish merge, and how alike grouping found them.
#[derive(Serialize, ToSchema)]
pub struct DishPair {
    /// The copy.
    pub version: DishRef,
    /// The version it was copied from, and its dish.
    pub copied_from: DishRef,
    /// How alike the titles are, 0 to 1.
    pub title_similarity: f64,
    /// How many of the shipped ingredients they share, 0 to 1.
    pub shipped_overlap: f64,
}

/// A dish some of whose versions swap one food for the other.
#[derive(Serialize, ToSchema)]
pub struct SwapDish {
    /// The dish's title: "Sesame Noodle Bowl".
    pub title: String,
    /// The dish's address.
    pub dish_slug: String,
    /// The version that makes the swap, as the dish page names it: "with Green Beans instead of Broccoli".
    pub version: Option<String>,
}

/// What a food swap item asks about.
#[derive(Serialize, ToSchema)]
pub struct FoodSwap {
    /// The food the usual version has: "Broccoli".
    pub from: String,
    /// The food some versions have in its place: "Green Beans".
    pub to: String,
    /// What the pipeline suggests: `alias` when the names are alike, `substitute` otherwise.
    pub suggestion: Verdict,
    /// How many versions make the swap, in either direction.
    pub variants: i64,
    /// The dishes it was seen in, by title.
    pub dishes: Vec<SwapDish>,
}

/// One open item in the queue.
#[derive(Serialize, ToSchema)]
pub struct ReviewItem {
    /// The item's id, to answer it at `/api/v1/review-items/{id}/decision`.
    pub id: Uuid,
    /// What the item asks: a food match, a food's parent, a near-duplicate, a food swap, or a dish merge.
    pub kind: ReviewKind,
    /// What it asks about: the food's name, or the copied version's title.
    pub subject: String,
    /// What the pipeline proposes, as a sentence: "Garden Tomato is a kind of Tomato".
    pub proposal: String,
    /// Why it asks, when the pipeline said: "black pepper or bell pepper (as a pantry item it is usually black
    /// pepper)".
    pub note: Option<String>,
    /// How sure the pipeline was, 0 to 1; items it was least sure of, or that touch few recipes, are low.
    pub confidence: Option<f32>,
    /// For a food: how many recipe ingredient lines use it.
    pub recipe_uses: Option<i64>,
    /// For a dish merge: the two dishes.
    pub dishes: Option<DishPair>,
    /// For a food swap: the two foods and the dishes that swap them.
    pub swap: Option<FoodSwap>,
    /// The answers this item takes.
    pub verdicts: Vec<Verdict>,
    /// When the import pipeline raised it.
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

/// Every open item, by kind in the order of [`ReviewKind`] (dish merges last), the surest first within each.
#[derive(Serialize, ToSchema)]
pub struct ReviewQueue {
    /// The open items.
    pub items: Vec<ReviewItem>,
}

/// Which items to list.
#[derive(Deserialize, IntoParams)]
pub struct QueueParams {
    /// Only items of this kind (default: every kind).
    pub kind: Option<ReviewKind>,
}

/// A text field of a stored item's JSON.
fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

/// An id field of a stored item's JSON.
fn id(v: &Value, key: &str) -> Option<Uuid> {
    v.get(key).and_then(Value::as_str)?.parse().ok()
}

/// The open items of `kinds`, as the page shows them. Food and dish names are read as they are now, so an item
/// follows a renamed food or a regrouped dish.
async fn load(s: &AppState, kinds: &[ReviewKind]) -> ApiResult<ReviewQueue> {
    let names: Vec<String> = kinds.iter().map(|k| k.as_str().to_owned()).collect();
    let rows = sqlx::query!(
        "SELECT id, kind, subject, proposal, confidence, created_at FROM review_items
         WHERE status = 'open' AND kind = ANY($1)
         ORDER BY array_position($1, kind), confidence DESC NULLS LAST, created_at, id",
        &names
    )
    .fetch_all(&s.pool)
    .await?;

    let food_ids: Vec<Uuid> = rows
        .iter()
        .flat_map(|r| {
            [
                id(&r.subject, "food_id"),
                id(&r.subject, "from_food"),
                id(&r.subject, "to_food"),
                id(&r.proposal, "parent_id"),
                id(&r.proposal, "other_id"),
            ]
        })
        .flatten()
        .collect();
    let foods: HashMap<Uuid, String> =
        sqlx::query!("SELECT id, name FROM foods WHERE id = ANY($1)", &food_ids)
            .fetch_all(&s.pool)
            .await?
            .into_iter()
            .map(|f| (f.id, f.name))
            .collect();
    // A swap's dishes, each with the version that makes it: [{"dish_id", "version": "v2"}].
    let swap_dishes = |proposal: &Value| -> Vec<(Uuid, String)> {
        proposal
            .get("in_dishes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|d| Some((id(d, "dish_id")?, text(d, "version")?)))
            .collect()
    };
    let dish_ids: Vec<Uuid> = rows
        .iter()
        .flat_map(|r| {
            [
                id(&r.subject, "dish_id"),
                id(&r.proposal, "merge_into_dish"),
            ]
            .into_iter()
            .flatten()
            .chain(swap_dishes(&r.proposal).into_iter().map(|(d, _)| d))
        })
        .collect();
    // Each dish's address and title, and its versions' names as the dish page shows them.
    let mut dishes: HashMap<Uuid, (String, String)> = HashMap::new();
    for d in sqlx::query!(
        "SELECT id, slug, title FROM dishes WHERE id = ANY($1)",
        &dish_ids
    )
    .fetch_all(&s.pool)
    .await?
    {
        dishes.insert(d.id, (d.slug, d.title));
    }
    let mut versions: HashMap<(Uuid, String), String> = HashMap::new();
    for o in sqlx::query!(
        "SELECT dish_id, choices FROM dish_options WHERE key = 'version' AND dish_id = ANY($1)",
        &dish_ids
    )
    .fetch_all(&s.pool)
    .await?
    {
        for c in o.choices.as_array().into_iter().flatten() {
            if let (Some(value), Some(label)) = (text(c, "value"), text(c, "label")) {
                versions.insert((o.dish_id, value), label);
            }
        }
    }
    let food_name = |v: &Value, id_key: &str, name_key: &str| {
        id(v, id_key)
            .and_then(|f| foods.get(&f).cloned())
            .or_else(|| text(v, name_key))
            .unwrap_or_default()
    };

    let mut items = Vec::new();
    for row in rows {
        let (subject, proposal) = (&row.subject, &row.proposal);
        let Some(kind) = ReviewKind::from_str(&row.kind) else {
            continue;
        };
        let mut swap = None;
        let (name, sentence, note, recipe_uses, pair) = match kind {
            ReviewKind::FoodDuplicate => {
                let name = food_name(subject, "food_id", "name");
                let other = food_name(proposal, "other_id", "other_name");
                let uses = subject.get("recipe_uses").and_then(Value::as_i64);
                let other_uses = proposal.get("other_uses").and_then(Value::as_i64);
                (
                    name.clone(),
                    format!("{name} and {other} are one food"),
                    Some(match other_uses {
                        Some(1) => format!("{other} is on 1 line"),
                        Some(n) => format!("{other} is on {n} lines"),
                        None => other,
                    }),
                    uses,
                    None,
                )
            }
            ReviewKind::FoodSwap => {
                let from = food_name(subject, "from_food", "from_name");
                let to = food_name(subject, "to_food", "to_name");
                let suggestion = match text(proposal, "suggestion").as_deref() {
                    Some("alias") => Verdict::Alias,
                    _ => Verdict::Substitute,
                };
                let sentence = if suggestion == Verdict::Alias {
                    format!("{to} is another name for {from}")
                } else {
                    format!("{to} can stand in for {from}")
                };
                let mut in_dishes: Vec<SwapDish> = swap_dishes(proposal)
                    .into_iter()
                    .filter_map(|(dish, version)| {
                        let (slug, title) = dishes.get(&dish)?.clone();
                        Some(SwapDish {
                            title,
                            dish_slug: slug,
                            version: versions.get(&(dish, version)).cloned(),
                        })
                    })
                    .collect();
                in_dishes.sort_by(|a, b| a.title.cmp(&b.title).then(a.dish_slug.cmp(&b.dish_slug)));
                let variants = proposal
                    .get("variants")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let count = |n: i64, one: &str, many: &str| match n {
                    1 => format!("1 {one}"),
                    n => format!("{n} {many}"),
                };
                let note = format!(
                    "Swapped in {} of {}",
                    count(variants, "version", "versions"),
                    count(in_dishes.len() as i64, "dish", "dishes")
                );
                swap = Some(FoodSwap {
                    from: from.clone(),
                    to: to.clone(),
                    suggestion,
                    variants,
                    dishes: in_dishes,
                });
                (format!("{to} for {from}"), sentence, Some(note), None, None)
            }
            ReviewKind::FoodMatch | ReviewKind::FoodParent => {
                let name = food_name(subject, "food_id", "name");
                let sentence = if kind == ReviewKind::FoodParent {
                    let parent = food_name(proposal, "parent_id", "parent_name");
                    format!("{name} is a kind of {parent}")
                } else {
                    format!("{name} is a food of its own")
                };
                let uses = subject.get("recipe_uses").and_then(Value::as_i64);
                (name, sentence, text(proposal, "note"), uses, None)
            }
            ReviewKind::DishMerge => {
                let title = text(subject, "title").unwrap_or_default();
                let original = text(proposal, "copied_from_title").unwrap_or_default();
                let slug = |v: &Value, key: &str| {
                    id(v, key).and_then(|d| dishes.get(&d).map(|d| d.0.clone()))
                };
                let number = |key: &str| proposal.get(key).and_then(Value::as_f64).unwrap_or(0.0);
                let pair = DishPair {
                    version: DishRef {
                        title: title.clone(),
                        dish_slug: slug(subject, "dish_id"),
                    },
                    copied_from: DishRef {
                        title: original.clone(),
                        dish_slug: slug(proposal, "merge_into_dish"),
                    },
                    title_similarity: number("title_similarity"),
                    shipped_overlap: number("shipped_overlap"),
                };
                let sentence = format!("{title} is a version of {original}");
                (title, sentence, None, None, Some(pair))
            }
        };
        // The answer the pipeline suggests comes first.
        let mut verdicts = kind.verdicts();
        if let Some(s) = &swap {
            verdicts.sort_by_key(|v| *v != s.suggestion);
        }
        items.push(ReviewItem {
            id: row.id,
            kind,
            subject: name,
            proposal: sentence,
            note,
            confidence: row.confidence,
            recipe_uses,
            dishes: pair,
            swap,
            verdicts,
            created_at: row.created_at,
        });
    }
    Ok(ReviewQueue { items })
}

const EVERY_KIND: [ReviewKind; 5] = [
    ReviewKind::FoodMatch,
    ReviewKind::FoodParent,
    ReviewKind::FoodDuplicate,
    ReviewKind::FoodSwap,
    ReviewKind::DishMerge,
];

/// The open review items (admins only).
#[utoipa::path(get, path = "/api/v1/review-items", operation_id = "list_review_items", tag = "review", params(QueueParams),
    responses(
        (status = 200, description = "The open items", body = ReviewQueue),
        (status = 400, description = "`kind` isn't one of the kinds asked here", body = crate::error::ErrorBody),
        (status = 403, description = "Not an admin, or called from a kitchen device", body = crate::error::ErrorBody),
        crate::error::SignedIn
    )
)]
pub async fn list(
    State(s): State<AppState>,
    Extension(me): Extension<CurrentUser>,
    Query(p): Query<QueueParams>,
) -> ApiResult<Json<ReviewQueue>> {
    me.require_admin()?;
    let kinds = match p.kind {
        Some(k) => vec![k],
        None => EVERY_KIND.to_vec(),
    };
    Ok(Json(load(&s, &kinds).await?))
}

/// An answer to one item.
#[derive(Deserialize, ToSchema)]
pub struct ReviewDecision {
    /// The answer: one of the item's `verdicts`.
    pub decision: Verdict,
    /// With `edit` on a food: the food it is a kind of, by name ("Tomato").
    pub parent: Option<String>,
    /// With `edit` on a food: the food it is the same as, by name ("Black Pepper"); the two become one.
    pub same_as: Option<String>,
    /// Why, in a few words, kept with the decision: "renamed: same recipe".
    pub note: Option<String>,
}

/// Longest name or note a decision takes.
const MAX_TEXT: usize = 200;

/// `text` trimmed, refused when empty, too long, or holding a NUL (which Postgres can't store).
fn checked(text: Option<&str>, what: &str) -> ApiResult<Option<String>> {
    let Some(t) = text.map(str::trim) else {
        return Ok(None);
    };
    if t.is_empty() || t.chars().count() > MAX_TEXT || t.contains('\0') {
        return Err(ApiError::BadRequest(format!(
            "{what} must be 1 to {MAX_TEXT} characters"
        )));
    }
    Ok(Some(t.to_string()))
}

/// The record a version came from, as dish decisions name it; None for a version written in the app.
async fn record_of(tx: &mut Transaction<'_, Postgres>, variant: Uuid) -> ApiResult<Option<Record>> {
    Ok(sqlx::query!(
        "SELECT s.key, sr.external_id FROM variants v JOIN source_records sr ON sr.id = v.source_record_id
         JOIN sources s ON s.id = sr.source_id WHERE v.id = $1",
        variant
    )
    .fetch_optional(&mut **tx)
    .await?
    .map(|r| Record(r.key, r.external_id)))
}

/// The food a stored item names, by its slug (unique, unlike names), or refused when it is gone.
async fn food_slug(tx: &mut Transaction<'_, Postgres>, v: &Value, key: &str) -> ApiResult<String> {
    Ok(food_now(tx, v, key).await?.0)
}

/// The food a stored item names, as its slug and its name now, or refused when it is gone.
async fn food_now(
    tx: &mut Transaction<'_, Postgres>,
    v: &Value,
    key: &str,
) -> ApiResult<(String, String)> {
    let found = sqlx::query!("SELECT slug, name FROM foods WHERE id = $1", id(v, key))
        .fetch_optional(&mut **tx)
        .await?;
    found.map(|f| (f.slug, f.name)).ok_or_else(|| {
        ApiError::BadRequest("a food this item names is gone; run match-foods again".into())
    })
}

/// An answer the item's kind doesn't take, past the check against its `verdicts` that refuses it first.
fn not_asked() -> ApiError {
    ApiError::Internal(anyhow::anyhow!(
        "an answer passed the check against its item's verdicts but has no meaning for the item"
    ))
}

/// A curation operation applied inside the transaction; one refused as asked (a name that matches no food, a
/// loop) is the person's to put right.
async fn curate_in(tx: &mut Transaction<'_, Postgres>, op: &Op) -> ApiResult<String> {
    curate::apply_in(tx, op)
        .await
        .map_err(|e| match e.downcast_ref::<Refused>() {
            Some(r) => ApiError::BadRequest(r.0.clone()),
            None => ApiError::Internal(e),
        })
}

/// Answer one item (admins only), stored as the `mise` commands store it. Answers with the queue as it now stands:
/// one food decision can answer other items about the same food.
#[utoipa::path(
    post, path = "/api/v1/review-items/{id}/decision", operation_id = "decide_review_item", tag = "review",
    params(("id" = Uuid, Path)), request_body = ReviewDecision,
    responses(
        (status = 200, description = "Decided; the open items left", body = ReviewQueue),
        (status = 400, description = "The id isn't a UUID; the answer isn't one this kind of item takes; a food named doesn't exist, or the change would make a loop; or the body isn't JSON of the right shape", body = crate::error::ErrorBody),
        (status = 403, description = "Not an admin, or called with a read-only API token or from a kitchen device", body = crate::error::ErrorBody),
        (status = 404, description = "No such item", body = crate::error::ErrorBody),
        (status = 409, description = "The item was decided already", body = crate::error::ErrorBody),
        crate::error::SignedIn,
        crate::error::TooLarge
    )
)]
pub async fn decide(
    State(s): State<AppState>,
    Extension(me): Extension<CurrentUser>,
    Path(item): Path<Uuid>,
    JsonBody(d): JsonBody<ReviewDecision>,
) -> ApiResult<Json<ReviewQueue>> {
    me.require_admin()?;
    let parent = checked(d.parent.as_deref(), "the parent's name")?;
    let same_as = checked(d.same_as.as_deref(), "the food's name")?;
    let note = checked(d.note.as_deref(), "a note")?;

    let mut tx = s.pool.begin().await?;
    let row = sqlx::query!(
        "SELECT kind, status, subject, proposal FROM review_items WHERE id = $1 FOR UPDATE",
        item
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    let (kind, status, subject, proposal) = (row.kind, row.status, row.subject, row.proposal);
    let kind = ReviewKind::from_str(&kind).ok_or(ApiError::NotFound)?;
    if status != "open" {
        return Err(ApiError::Conflict("that item was decided already".into()));
    }
    if !kind.verdicts().contains(&d.decision) {
        return Err(ApiError::BadRequest(match kind {
            ReviewKind::FoodMatch if d.decision == Verdict::Reject => {
                "to say it's another food, edit it and name the food it's the same as".into()
            }
            ReviewKind::FoodMatch => "a food match is accepted or edited".into(),
            ReviewKind::FoodSwap => "a food swap is answered alias, substitute or keep".into(),
            ReviewKind::DishMerge => "a dish merge is accepted or rejected".into(),
            ReviewKind::FoodParent | ReviewKind::FoodDuplicate => {
                "this item is answered accept, reject or edit".into()
            }
        }));
    }

    // Whether the answer is the one the pipeline suggested, for the item's status.
    let mut as_suggested = true;
    let done = match kind {
        ReviewKind::FoodSwap => {
            let (from, from_name) = food_now(&mut tx, &subject, "from_food").await?;
            let (to, to_name) = food_now(&mut tx, &subject, "to_food").await?;
            as_suggested = text(&proposal, "suggestion").as_deref()
                == Some(if d.decision == Verdict::Alias {
                    "alias"
                } else {
                    "substitute"
                });
            let op = match d.decision {
                // The food swapped in folds into the one the usual version has.
                Verdict::Alias => Op::Merge {
                    from: to,
                    into: from,
                },
                Verdict::Substitute => Op::Substitute {
                    food: from_name,
                    other: to_name,
                },
                // Kept by name, so a rebuilt database doesn't ask again.
                Verdict::Keep => Op::Unrelated {
                    a: from_name,
                    b: to_name,
                },
                Verdict::Accept | Verdict::Reject | Verdict::Edit => return Err(not_asked()),
            };
            curate_in(&mut tx, &op).await?;
            json!({ "operation": op })
        }
        ReviewKind::FoodDuplicate => {
            let food = food_slug(&mut tx, &subject, "food_id").await?;
            let other = food_slug(&mut tx, &proposal, "other_id").await?;
            let op = match (d.decision, parent) {
                // The item names the more used spelling first, so the rarer one folds into it.
                (Verdict::Accept, _) => Op::Merge {
                    from: other,
                    into: food,
                },
                // Different foods: kept by name, so a rebuilt database doesn't ask again.
                (Verdict::Reject, _) => Op::Distinct {
                    a: text(&subject, "name").unwrap_or(food),
                    b: text(&proposal, "other_name").unwrap_or(other),
                },
                // One is a kind of the other: under the food named, or, said plainly, the other food becomes a
                // kind of this one, which is the plainer name of the two and the one more lines use.
                (Verdict::Edit, Some(parent)) => Op::SetParent { food, parent },
                (Verdict::Edit, None) => Op::SetParent {
                    food: other,
                    parent: food,
                },
                (Verdict::Alias | Verdict::Substitute | Verdict::Keep, _) => {
                    return Err(not_asked());
                }
            };
            curate_in(&mut tx, &op).await?;
            json!({ "operation": op })
        }
        ReviewKind::FoodMatch | ReviewKind::FoodParent => {
            let food = food_slug(&mut tx, &subject, "food_id").await?;
            let op = match (d.decision, parent, same_as) {
                (Verdict::Accept, _, _) if kind == ReviewKind::FoodParent => Op::SetParent {
                    food,
                    parent: food_slug(&mut tx, &proposal, "parent_id").await?,
                },
                (Verdict::Accept | Verdict::Reject, _, _) => Op::Keep { food },
                (Verdict::Edit, Some(parent), None) => Op::SetParent { food, parent },
                (Verdict::Edit, None, Some(into)) => Op::Merge { from: food, into },
                (Verdict::Edit, _, _) => {
                    return Err(ApiError::BadRequest(
                        "name either the food it's a kind of, or the food it's the same as".into(),
                    ));
                }
                (Verdict::Alias | Verdict::Substitute | Verdict::Keep, _, _) => {
                    return Err(not_asked());
                }
            };
            curate_in(&mut tx, &op).await?;
            json!({ "operation": op })
        }
        ReviewKind::DishMerge => {
            let (Some(copy), Some(original)) = (
                id(&subject, "variant_id"),
                id(&proposal, "copied_from_variant"),
            ) else {
                return Err(ApiError::Internal(anyhow::anyhow!(
                    "dish_merge item {item} names no versions"
                )));
            };
            let (Some(a), Some(b)) = (
                record_of(&mut tx, copy).await?,
                record_of(&mut tx, original).await?,
            ) else {
                return Err(ApiError::BadRequest(
                    "one of these versions was written in the app, and only imported versions can be decided here"
                        .into(),
                ));
            };
            let decision = Decision {
                decision: if d.decision == Verdict::Accept {
                    "merge"
                } else {
                    "keep_apart"
                }
                .into(),
                a,
                b,
                by: "user".into(),
                note: note.clone(),
            };
            dish_decisions::record(&mut tx, &decision)
                .await
                .map_err(ApiError::Internal)?;
            json!({ "dish_decision": decision })
        }
    };

    let status = match d.decision {
        Verdict::Accept => "accepted",
        Verdict::Reject | Verdict::Keep => "rejected",
        Verdict::Edit => "edited",
        Verdict::Alias | Verdict::Substitute if as_suggested => "accepted",
        Verdict::Alias | Verdict::Substitute => "edited",
    };
    let mut decision = done;
    decision["by"] = json!(me.username);
    if let Some(n) = note {
        decision["note"] = json!(n);
    }
    sqlx::query!(
        "UPDATE review_items SET status = $2, decision = $3, decided_at = now() WHERE id = $1",
        item,
        status,
        decision
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(load(&s, &EVERY_KIND).await?))
}
