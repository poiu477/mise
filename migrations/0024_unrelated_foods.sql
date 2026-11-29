-- Pairs of foods one version of a dish swaps for the other that a person said are unrelated: neither another name
-- for one food nor a substitute for it, so the review queue stops asking about the swap (T38). Kept by name, not by
-- food id, for the reason `food_distinctions` is: `match-foods --reset` deletes the foods matching made, and a
-- database rebuilt from the same recipes makes them afresh with new ids.
CREATE TABLE unrelated_foods (
    -- Each name as `food_names::singular_key` writes it (the last word folded to its singular), as
    -- `food_distinctions` keeps its names: "Green Beans" coming back as "Green Bean" is still the same pair.
    a_name text NOT NULL CHECK (a_name <> ''),
    b_name text NOT NULL CHECK (b_name <> ''),
    -- Who said so: "user", or "claude" when decided on their behalf.
    decided_by text NOT NULL DEFAULT 'user',
    -- Why, in a few words: "different dishes call for each".
    note text,
    decided_at timestamptz NOT NULL DEFAULT now(),
    -- One row per pair whichever way round it was answered.
    CHECK (a_name < b_name),
    PRIMARY KEY (a_name, b_name)
);
