//! The schema's own guarantees, read from the catalog of a database migrated to the newest migration: every foreign
//! key column has an index that starts with it, and a dish's address is unique in the database itself.

#[macro_use]
mod common;

use uuid::Uuid;

#[tokio::test]
async fn every_foreign_key_has_an_index_that_starts_with_it() {
    let app = test_app!();
    // Each foreign key's columns, in order, with no index on its table whose leading columns are those. Postgres
    // indexes the referenced key but never the referencing one, so without this a delete on the referenced side, and
    // a lookup by the key, reads the whole referencing table. A partial index counts only when all it leaves out is
    // the rows whose key is null ("WHERE step_id IS NOT NULL"), which no lookup by the key asks for.
    let unindexed: Vec<String> = sqlx::query_scalar(
        "SELECT c.conrelid::regclass::text || ' (' || string_agg(a.attname, ', ' ORDER BY k.ord) || ')'
         FROM pg_constraint c
         CROSS JOIN LATERAL unnest(c.conkey) WITH ORDINALITY AS k(attnum, ord)
         JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = k.attnum
         WHERE c.contype = 'f' AND c.connamespace = 'public'::regnamespace
           AND NOT EXISTS (
             SELECT 1 FROM pg_index i
             WHERE i.indrelid = c.conrelid
               AND (i.indkey::int2[])[0:cardinality(c.conkey) - 1] = c.conkey
               AND (i.indpred IS NULL OR pg_get_expr(i.indpred, i.indrelid) = format('(%I IS NOT NULL)',
                     (SELECT attname FROM pg_attribute WHERE attrelid = c.conrelid AND attnum = c.conkey[1])))
           )
         GROUP BY c.oid, c.conrelid
         ORDER BY 1",
    )
    .fetch_all(&app.pool)
    .await
    .unwrap();
    assert!(
        unindexed.is_empty(),
        "foreign keys with no index that starts with their columns: {unindexed:#?}"
    );

    // The check reads what it should: the schema has foreign keys to check.
    let keys: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_constraint WHERE contype = 'f' AND connamespace = 'public'::regnamespace",
    )
    .fetch_one(&app.pool)
    .await
    .unwrap();
    assert!(keys > 30, "{keys} foreign keys");
}

#[tokio::test]
async fn a_second_dish_cannot_take_an_address_in_use() {
    let app = test_app!();
    let insert = |slug: &'static str| {
        let pool = app.pool.clone();
        async move {
            sqlx::query("INSERT INTO dishes (id, title, slug, origin) VALUES ($1, 'Tomato Pasta', $2, 'user')")
                .bind(Uuid::now_v7())
                .bind(slug)
                .execute(&pool)
                .await
        }
    };
    insert("tomato-pasta").await.unwrap();
    let err = insert("tomato-pasta").await.unwrap_err();
    let db = err.as_database_error().expect("refused by the database");
    assert_eq!(db.constraint(), Some("dishes_slug_key"), "{err}");
    // Another address is fine.
    insert("tomato-pasta-2").await.unwrap();
}
