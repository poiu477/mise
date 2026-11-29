-- A dish's address is unique in the database, not only by grouping's and the recipe editor's care (T42). Grouping
-- deletes the dishes it made before it inserts new ones and skips every slug still held, and the editor checks
-- `taken_slugs`, so no data in use breaks this; two recipes saved at once with one title now fail rather than share
-- an address. The constraint's index replaces the plain one on the column.
ALTER TABLE dishes ADD CONSTRAINT dishes_slug_key UNIQUE (slug);
DROP INDEX dishes_slug;

-- Every foreign key column gets an index that starts with it. Postgres indexes the referenced side (a primary key)
-- but not the referencing one, so deleting a user, a household, a food or a version, and the lookups that go the
-- same way ("this user's tokens", "the plans that name this version"), read the whole referencing table. The schema
-- test in crates/mise-api/tests/schema.rs keeps it so for every key added later.
CREATE INDEX api_tokens_user ON api_tokens (user_id);
CREATE INDEX dishes_default_variant ON dishes (default_variant_id);
CREATE INDEX food_aliases_food ON food_aliases (food_id);
CREATE INDEX food_relations_to ON food_relations (to_food);
CREATE INDEX food_weight_units_food ON food_weight_units (food_id);
CREATE INDEX kitchen_tokens_created_by ON kitchen_tokens (created_by);
CREATE INDEX pantry_staples_food ON pantry_staples (food_id);
CREATE INDEX plan_entries_added_by ON plan_entries (added_by);
CREATE INDEX plan_entries_variant ON plan_entries (variant_id);
CREATE INDEX source_records_household ON source_records (household_id);
CREATE INDEX user_identities_user ON user_identities (user_id);
CREATE INDEX users_household ON users (household_id);
