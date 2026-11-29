# Status

As of 2026-11-22. Where things stand, known issues, open questions and the decisions made. The work still to do is in
[backlog.md](backlog.md); the maintainer's design document (private) holds the goals and the long-range roadmap. Update
both in the same merge request as the work.

## Where things stand

| Phase | State | What exists |
| --- | --- | --- |
| 1 Data core | Done; its gate (500 full-archive dishes checked by hand) was waived when the hand-trimmed launch seed took the full archive's place (see Decisions) | Seed bundle format and importer; food matching, tree and curation files; dish grouping with drift splitting, protein twins and recorded decisions; options; content-addressed media with web-size copies; grouping gate report |
| 2 Browse and cook | Done (gate passed on 60 seed recipes, 2026-11-01) | REST API under `/api/v1` with an OpenAPI document that lists every status each route can answer, one error body (`error` and a stable `code`), and the old `/api` addresses answering, deprecated, for one more release; web app (PWA) with search, dish pages, option toggles, any serving count; step text rewritten for the chosen servings; local accounts, households, OIDC single sign-on, sessions, API tokens; Docker Compose stack with nightly backups, and HTTPS behind an existing proxy or through the stack's own Caddy (the `https` profile) |
| 3 Plan and shop | Core done (gate passed in use, 2026-11-03) | Weekly household plan; shopping list worked out from it, exact totals by store section, kinds of one food on one line and amounts added up across units where the food's density or item size converts them, household and per-food weight units, pantry staples, hand-added items, ticks, printing, works offline on a phone |
| 4 Kitchen and imports | Done; its gate passes (the kitchen journey, T24, and 20 sample pages read to their records, T25) | Recipes that belong to a household: a version one household owns is invisible to every other in search, dish pages, by id, the plan and the shopping list, and grouping never puts it in a dish only another household can see (T22), and its photos are served only to households that can see it; kitchen devices: an admin issues a kitchen token whose one-time link sets a long-lived cookie that reads the household's plan and recipes and nothing else (T23); kitchen mode for a 1280 × 800 screen: the week's dishes, then one step at a time in large type with the ingredients it names at the planned servings, swipe, tap or arrow keys to move, each time in a step a button that starts a timer (a range runs to its lower end and says when to check), an alarm in the page, and the screen kept awake over HTTPS (T24); reading schema.org Recipe data (JSON-LD, microdata as a fallback) from a page or JSON file into bundle-shaped records (T25); import from a link (T26): the server fetches the page and its photo from the public internet only and makes a version of each recipe the importing household alone sees, grouped into a dish, from the web app's "Import from a link" page or `mise import url`, and an unchanged page imported again changes nothing; import from files (T27): schema.org JSON, Nextcloud Cookbook (the Recipes folder, zipped), Mealie and Tandoor export zips and Paprika exports, from the web app's import page or `mise import file` (which also reads an unzipped folder), each recipe a version the household alone sees with the photo the file holds, the shared stages run once for the whole file, what can't be read listed while the rest is imported, and an unchanged export imported again changes nothing; writing a recipe through the API (T28): ingredient lines typed as a cook writes them and read into amount, unit, name and note, each matched to a food or given one, the recipe private to its household in a dish of its own, changed in place, with a photo stored as the picture alone; the editor in the web app (T29): write a recipe with ingredients one to a line, see how each line reads and which food it counts as, pick another food, add a photo, edit it from its dish page, delete it; forks (T30): "Make my own version" on any version copies it into the household as a recipe it can change, on the same dish with the same options, opened in the editor with its lines written out, and the dish page names the original and who it is by; sharing between households (T31): each recipe or fork is private, shared with the households its household has added as partners, or with every household, by the household's default unless it says otherwise, set from the account page and the editor; others read and fork a shared recipe but can't change it, the dish page names who shares it, a withdrawn share leaves the forks made from it, and `SHARING_MAX_LEVEL` caps every share on the install; printable recipe cards: any version at any serving count on one page, printed or saved as PDF from the browser; review queues: an admin answers the food matches, food parents, near-duplicate foods, food swaps and doubtful dish merges importing left open, from the web app, stored as the `mise` curation commands store them, and `mise food export` and `mise dish export` write the decisions back out as curation files (T32) |
| 5 Optional extras | Not started | |

The live data is the launch seed: 237 dishes and 308 versions from meals received between October 2023 and October
2026, in database `mise_seed`.

## Engineering baseline

What a reviewer can rely on today:

- **Repository:** since 2026-11-08 the main repository is on the maintainer's GitLab, `Personal/mise`
  (<https://gitlab.pauldrakehughes.com/Personal/mise>); changes arrive through a merge request whose pipeline passes.
  Merges are merge commits, so the SHAs in `.git-blame-ignore-revs` stay valid. GitHub's `poiu477/mise`, public since
  2026-11-04, is a read-only mirror of every branch, kept by GitLab's push mirroring, as a backup.
- **CI** (`.gitlab-ci.yml` on every merge request; `.github/workflows/ci.yml`, actions pinned to SHAs, again on the
  mirror): rustfmt, clippy with warnings as errors, `mise-api`'s checked-query metadata compared with the queries and
  migrations, Rust tests against a Postgres service (API tests fail rather than
  skip when it's missing), the OpenAPI document checked and the web types compared with it, web format, lint, tests and
  build, `npm audit` of shipped packages, `cargo deny`, `cargo doc` with warnings as errors, browser journeys, security
  scans, and the Docker image built and the
  stack run with its own Caddy, checked over HTTPS (redirect, certificate, Secure session cookie); on merge requests
  only when the image's build inputs or the stack change.
- **Security:** GitLab Advanced SAST, dependency scanning and secret detection (the project's security configuration
  profiles) and Semgrep's Rust rules (`rust sast`) on every merge request; a new high or critical SAST finding needs the
  maintainer's approval before merging (an approval policy). The advanced vulnerability management views run on advanced
  search (Elasticsearch 9 on prox4, indexed since 2026-11-08). The server sends a strict Content-Security-Policy,
  `nosniff`, `Referrer-Policy: same-origin` and no framing on every response, and refuses a change a browser says
  another site sent (T6); [SECURITY.md](../SECURITY.md) says how to report a problem.
- **Local checks:** `./check` runs CI's build, lint and test steps with CI's commands, in CI's order, and names the
  step that fails; `--e2e` adds the browser journeys. `cargo deny`, `npm audit` and the image build stay CI-only. A
  pre-commit hook (`.githooks/`, opt-in) runs the formatting and lints.
- **Tests:** unit and fuzz tests in `mise-core`, and doc examples that run as tests for its rounding rules; API tests
  for sign-in, plan and shopping, and for search, dish pages, options, versions at published and scaled serving counts,
  photos and signed-out requests on the demo bundle (loaded through `mise-ingest`), for review decisions surviving a
  re-run of their stage and the curation exports round-tripping through `apply`, for every documented route's
  old `/api` address answering as its `/api/v1` one, marked deprecated, and for every kind of error carrying `error`
  and `code`, sharing one harness
  (`crates/mise-api/tests/common`) that gives each test its own database and media folder and drops them even when the
  test fails; a pipeline snapshot test (`crates/mise-cli/tests/pipeline_snapshot.rs`) that runs the demo bundle
  through every import stage and compares each stage's report, the food tree and every dish page at 1 to 6 servings
  with plain-text snapshots in `fixtures/demo-bundle/snapshots/`, so a change to matching, grouping, step parsing or
  rounding shows as a diff;
  single sign-on end to end against a fake OpenID Connect provider (RS256, ES256, EdDSA); Playwright journeys on
  the demo bundle covering first-run setup, scaling, planning to a full list, one line for kinds of one food, ticks across reloads, offline use (an
  addition resent after a lost answer lands once), a kitchen screen stepping through a dish with a timer counting
  down on a fake clock, a 375 px layout, an axe scan, an admin accepting a food match from the review queue, and sign-out.
- **Demo data:** `fixtures/demo-bundle`, written for mise, under the MIT licence. The household's own seed is private
  and never committed.
- **Dependencies:** Renovate from a daily scheduled pipeline: ordinary updates on Mondays, one merge request per
  ecosystem (`renovate.json`), and fixes for dependencies with known vulnerabilities (OSV) on the next day's run;
  TypeScript 7 held back until its tools support it, with a scheduled job (`typescript watch`) that opens an issue when
  they do.
- **Contributing:** [AGENTS.md](../AGENTS.md) holds the working rules for people and any coding agent (`CLAUDE.md`
  imports it); [CONTRIBUTING.md](../CONTRIBUTING.md) is the short version, with a merge request template. A draft
  merge request claims a backlog task. Everything but the maintainer-only tasks runs on the demo data.
- **Reviews:** Mira (`@mira`), the maintainer's self-hosted AI reviewer, reviews every merge request. CodeRabbit
  also reviewed GitHub pull requests until the move to GitLab.
- **Rust docs:** every public item in every crate has a doc comment: `missing_docs` is set once for the workspace
  (`[workspace.lints.rust]`), and clippy's `-D warnings` fails a missing one (T16). In `mise-api` a handler's or a
  request or response type's comment is also its description in the OpenAPI document. `cargo doc` runs with warnings
  as errors in CI (`rust docs`, and on the mirror) and in `./check`, so a broken intra-doc link fails; on `main` the
  `pages` job publishes the docs to GitLab Pages, at <https://personal.pages.pauldrakehughes.com/mise/>.
- **Web app:** pages load server data through TanStack Query; ESLint's React hooks rules run as errors, including
  `set-state-in-effect`, and `jsdoc/require-jsdoc` fails any export in `web/src` without a doc comment.
- **Decisions:** architecture decision records in [`docs/adr/`](adr/README.md), each with the alternatives weighed.

## Known issues and limits

- **English only.** Reading recipes assumes English: unit names, abbreviations and plurals (`mise-core/src/quantity.rs`,
  `ingredient_line.rs`), plural folding, brand stripping and the narrowing words that make one food a kind of another
  (`food_names.rs`), step text rewritten for a new yield and the times found in it (`step_amounts.rs`,
  `step_times.rs`), and the words that say a yield counts servings and the worded times in imported pages
  (`mise-ingest/src/schema_org.rs`). A recipe in another language imports, but its amounts, foods and yields read
  poorly. The web app's own text is English too.
- A household's fork stays on the original's dish, and the dish's title follows the original's, so after a share is
  withdrawn the forking household still sees the dish renamed when the owner renames their recipe (from a code
  review; not yet reproduced in a test).
- 36 versions (269 lines) publish 3-serving amounts equal to their 4-serving ones; left as published.
- A dish decision made on the review page shows once dishes are grouped again (`mise group-dishes`, then
  `derive-options`); the page says so. Regrouping on every answer would rebuild every dish inside a request.
- `mise food export` can't write two edits that leave nothing behind to read: `unrelate`, and `unparent` on a food
  from a bundle's food knowledge. Keep those in a hand-written curation file.
- Some step text from the source lost a space in a mixed number ("10-12 11⁄2-inch meatballs").
- The pot pie dish's address on the seed still says "beef": it was set before grouping renamed dishes' slugs (T21).
  It clears once Paul re-runs grouping on the seed; the old address keeps working after that.
- Scaled counts round up to halves (½ lime), not whole items; revisit if whole items read better in use.
- A recipe card fits one page up to about 17 ingredients and 2,400 characters of steps (nine in ten of the
  household's recipes); longer ones may run onto a second page.
- The fuzz suite takes about 25 seconds in a debug build, mostly the measure search.
- Kitchen mode keeps the screen awake only over HTTPS (deploy.md section 7). Over plain HTTP the screen may dim
  while cooking, and the page says so.
- Kitchen mode finds a step's ingredients by name in its text ("the onion" is Yellow Onion). One a step calls by
  another word ("the bird") shows only on the dish's ingredients screen, not beside that step.
- Kitchen timers live in the page: reloading it, or the browser closing it, loses them.
- The editor takes one step to a line: a recipe written through the API with a step over several lines has that
  step joined into one when it is edited in the web app.
- A share withdrawn takes another household's recipe off its plan too: a plan entry for a version the household can
  no longer see drops out of its week and its shopping list, without a note saying why. Its own fork, if it made
  one, stays.
- A fork is written for one serving count, the smallest the original was published for. Where the original was
  published at other sizes with amounts that don't scale in step (a meal kit's 4-serving box is not always twice the
  2), the fork works those sizes out from its own instead.
- A fork's steps have no photos: the original's step photos aren't copied, since the editor can't keep a photo with
  its step yet. Its main photo is the original's.
- A photo taken off a recipe, or replaced, stays under `MEDIA_ROOT`: photos are stored by content and can be
  shared, and nothing removes the ones no version uses any more.
- A food a cook picked for a line is kept as the line's food, not as a choice: `mise match-foods --reset` matches
  such a line by its name again when the food was one matching made.
- A kitchen link carries a full 256-bit code (43 characters), long to type on a device's on-screen keyboard. A
  shorter code would need its own guessing limits; worth it only if typing it proves a real nuisance.
- When the server refuses a change queued on the shopping list, "Some changes couldn't be saved" shows only until
  the list reloads a moment later.
- Dish slugs are one namespace for the whole install, so a household's own dish can push another household's dish
  of the same name to `-2`, hinting that a dish by that name exists. Nothing else of it shows.
- Asked for a plan or a list with no `week`, the API answers for the current week by UTC. That isn't the viewer's
  week while their date and UTC's fall either side of a Monday's start (Sunday evening in the Americas, early
  Monday in Asia). The web app always names its own week, by the viewer's calendar; another client must do the same.
- A browser keeps a photo it was served (for a year: a media id never changes its bytes), so a household that stops
  seeing a version (a share withdrawn, a partner removed) may still see its photo in a browser that already had it.
  The server refuses it from then on, and signing out forgets the copies the web app kept.
- Each import that adds a version regroups dishes and rederives options across the whole install (one import at a
  time), as `group-dishes` does: once for a page, and once for a whole file however many recipes it holds.
- A page whose yield counts something other than servings ("Makes 24 cookies") is imported as one serving, the whole
  batch, so scaling it makes batches. Only English words say a yield counts servings, so a Tandoor recipe whose
  servings are labelled in another language ("4 Portionen") reads the same way.
- Import from files takes a photo only from the file. A recipe that only links to its photo (schema.org JSON, a
  Nextcloud recipe without `full.jpg`, a Paprika recipe without `photo_data`) comes in without one; the link is kept
  with the recipe.
- A Tandoor export keeps no recipe's id and no ingredient as it was written: its recipes are known again by their
  link, or else by a hash of the whole recipe, so one changed in Tandoor since comes in as a new recipe beside the
  old rather than a new version of it; and its lines are written out again from amount, unit, food and note.

## Open questions

- Scaled counts: round up to halves (½ lime, today) or to whole items?
- Alexa route: a private skill through the reverse proxy, or an AWS Lambda relay (not before Phase 5)?
- Hosted demo: where does it run, and does it reset on a schedule?

## Decisions

| Date | Decision |
| --- | --- |
| 2026-10 | Build our own app (Rust, Postgres, React) rather than adapt Mealie or Tandoor, which don't model dishes with versions |
| 2026-10 | No automated access to the seed's source and nothing of its content in the repo; the archive is a private, one-time seed |
| 2026-11-01 | Launch from the meals actually received (237 dishes, 308 versions); the full archive stays in `mise` |
| 2026-11-01 | A dish opens on the version had most, among those with steps |
| 2026-11-02 | Shopping totals are exact; weights read in the household's units, overridable per food |
| 2026-11-02 | Scaled recipe amounts round up, never down, into standard measures (one measure within 5%, else the fewest closest) |
| 2026-11-03 | The shopping list works offline from a device copy, with ticks and additions queued |
| 2026-11-03 | Gates become repeatable checks; demo data written for mise for public tests, the private seed for the seed gate |
| 2026-11-03 | mise is a portfolio project held to production standards; "only for one household" no longer justifies a shortcut |
| 2026-11-04 | Work moves to self-contained tasks in `docs/backlog.md`, one task per branch and pull request, so agent sessions can run in parallel |
| 2026-11-04 | The repository goes public with its history as it is; the private seed's details live in the ignored `CLAUDE.local.md` |
| 2026-11-04 | One pinned Rust (1.99.1) for local builds, CI and Docker, raised deliberately; `rust-version` matches it. RUSTSEC-2023-0071 (rsa, Marvin attack) is accepted in `deny.toml`: rsa only verifies sign-in providers' public-key signatures |
| 2026-11-08 | The web app loads server data with TanStack Query; the shopping list's device copy and queue stay its own |
| 2026-11-08 | Doc comments are required on public Rust items and exported TypeScript, and lints enforce it (`jsdoc/require-jsdoc` for the web app, on since T13; `missing_docs`, on for `mise-core` since T14, for `mise-db` and `mise-ingest` since T15, and for `mise-api` and the whole workspace since T16); they say what a thing means, not its types. CodeRabbit's docstring score is not the gate |
| 2026-11-08 | `AGENTS.md` holds the working rules for every coding agent and person, and `CLAUDE.md` imports it; a draft merge request claims a backlog task. The private seed moves to its own private repository on the maintainer's GitLab, cloned into the ignored `seed/` |
| 2026-11-08 | The maintainer's GitLab becomes the main repository, with merge requests and GitLab CI; GitHub is a read-only mirror of every branch, kept as a backup. GitLab CI can later reach the private seed, which GitHub never could |
| 2026-11-08 | Mira reviews merge requests and CodeRabbit is dropped: Mira runs on the maintainer's own models, which can be more capable. Renovate, run from a scheduled GitLab pipeline, replaces Dependabot |
| 2026-11-08 | Security scans come from GitLab's security configuration profiles (Advanced SAST, dependency scanning, secret detection) plus a Semgrep job for Rust, which Advanced SAST doesn't cover. A merge request approval policy holds new high or critical SAST findings for the maintainer's approval; authors may approve their own merge requests, since there's one maintainer |
| 2026-11-10 | The import pipeline's output is snapshotted as plain text files that read like the dish page, reviewed with `git diff` and rewritten with `MISE_UPDATE_SNAPSHOTS=1`, rather than with `insta`: no header or extra tool, and a failing run prints a unified diff that names each change's dish, version and serving count |
| 2026-11-10 | Phase 1's gate (500 full-archive dishes checked by hand) is waived, not passed: the hand-trimmed launch seed replaced the full archive before it ran. Its repeatable form (the seed rebuild gives the same dishes and groupings, with no open review items outside an allowlist) becomes part of `mise gate seed` |
| 2026-11-10 | The API moves under `/api/v1` before anything outside the web app depends on it (T19), and before T7 and T16 rewrite its annotations. Errors keep one body, `{"error": message}`, plus a stable `code`. The OIDC sign-in redirects aren't API calls and keep their paths, so no provider needs reconfiguring |
| 2026-11-10 | HTTPS two ways (T20): the maintainer's install sits behind his existing Caddy, and the Compose stack ships an optional Caddy of its own for installs without a proxy. HTTPS comes before new features: the offline list on a phone, kitchen mode's screen wake lock and an Alexa endpoint all need it |
| 2026-11-10 | A dish's address follows its title, and old addresses keep working (T21), instead of slugs fixed at first import |
| 2026-11-10 | GitHub keeps its copy of CI after a review suggested dropping it: it costs nothing to run, and it caught a race in a browser journey that GitLab's run had missed |
| 2026-11-10 | Phase 4 is broken into Ready tasks (T22 to T33). Process work stops growing: no new workflow rules or CI unless a task needs them |
| 2026-11-10 | Web pages are parsed with html5ever into a small DOM of mise's own (`mise_ingest::schema_org`), not `scraper` (its CSS crates are MPL-2.0) or html5ever's test-only `rcdom`. A page nesting elements past 512, where browsers stop nesting, is refused: html5ever's work grows with the square of the depth |
| 2026-11-10 | A dish option lists the choices most versions offer first; on a tie, the dish's default, then the option's reading order (Regular before Double protein; Standard, v2, v3; proteins alphabetically, then No meat). Versions are numbered by how many versions share them, then by label, so a re-run of `derive-options` changes nothing |
| 2026-11-11 | A kitchen device signs in with a cookie set by a one-time link (T23), not a bearer token: the Echo Show's browser can't send headers, and a lasting secret in every address would end up in history and logs. The link is valid for an hour and works once; the cookie is a separate secret, renewed as the device is used. A kitchen session is refused every route but reading `/me`, the plan, dishes, versions and photos, checked in the auth middleware before any handler, and a test walks every documented route to prove it. `/me` answers with `kitchen: true` and no personal data, so the web app can tell it apart |
| 2026-11-22 | Kitchen mode's times come from the server (T24): `mise_core::step_times` finds them in each step's text at the serving count asked for, and the API sends them with the step, so the rules live once, in Rust, with unit tests. A range's timer runs to its lower end and then says to check and how long the step allows, rather than to the upper end, when the dish may be done already. A kitchen device opens only kitchen mode, since the rest of the app reads what it may not |
| 2026-11-10 | Recipe cards print through the browser from a print stylesheet, not Typst: the print dialog makes the PDF, a journey checks the page count, and the server needs no PDF engine. Typst stays an option for things the browser can't do, such as a book of many cards |
| 2026-11-10 | The old `/api` addresses carry `Deprecation: @1794268800` (RFC 9745's form, a date: 2026-11-10, when `/api/v1` came; the drafts' `true` didn't make the RFC) and `Link: <...>; rel="successor-version"` to the new address. Error codes add `method_not_allowed` (axum's 405, which had no body) and `payload_too_large` (a JSON body over 2 MB) to the nine named in T19, so no error answers outside the one shape. The web app acts on `code`, never on a status or a message |
| 2026-11-10 | Kinds of a food share one shopping line only while a recipe in the week asks for the food itself (any onion is covered by the yellow onion another recipe wants), or when curation marks the food `shop_as_one`; never through a category. One kind alone keeps its own name, and two kinds alone stay apart: a recipe that asks for red onion wants red |
| 2026-11-10 | Shopping amounts convert only to add up: a line with one kind of amount reads as written. Otherwise everything goes into the line's count when all of it converts ("1½ onions"), else counted items fold into the measure there is of them, and volume with weight becomes one weight by density. A count with no size per item stays its own part; a density never sizes a clove. Densities and item sizes are rows in `food_measures`, set by curation |
| 2026-11-11 | The OpenAPI document lists every status a route can answer, 500 included, and a test holds it to that (T7): `tests/responses.rs` calls each route in the ways that give each listed status and fails on any status it doesn't list. What the auth middleware, the body extractor and a failing server answer is written once in `error.rs` (`SignedIn`, `ReadOnlyToken`, `TooLarge`, `ServerError`) and named in each `#[utoipa::path]`; a route's own 400, 403, 404 and 409 stay in its annotation. Routes anyone may call carry `security(())`. Single sign-on's callback lists a 500 the test can't cause (the database failing between the provider's answer and saving the session) |
| 2026-11-11 | A version belongs to one household or to none (T22). Seed and bundle versions belong to none and everyone sees them; an owned version has a visibility, only `private` so far (T31 widens it). One SQL function, `visible_to(variant, household)`, decides it for every recipe query, so sharing changes in one place. Another household's version answers 404, the same as one that doesn't exist. A household's version may join a dish everyone sees (a fork joins its parent's dish), but never one only another household can see; a shared dish takes its name and the version it opens on from versions everyone sees, and its options are recounted over each household's share |
| 2026-11-17 | Review queues in the web app (T32) answer with the same curation operations and dish decisions as the `mise` commands, applied in one transaction with the item's answer, so re-running matching or grouping keeps them and the exports can write them back out. A food decision names foods by slug, so a name two foods share can't send it to the wrong one. Food matches take accept or an edit (the same food as another, or a kind of one), food parents accept, reject or an edit, dish merges accept or keep apart. Admins only, as the rest of the install's data is |
| 2026-11-17 | Import from a link fetches from the public internet only (T26): an address, or any address a name resolves to, that is loopback, private, link-local, shared or reserved is refused (IPv4-mapped and NAT64 IPv6 by the IPv4 inside), the connection goes to the addresses checked, and every redirect and the photo are checked the same way; http and https on ports 80, 443 or 1024 up; 5 redirects, 20 s and 5 MB for a page, 30 s and 20 MB for a photo. `IMPORT_ALLOW_PRIVATE=true` lifts the address checks for an install that imports from its home network. A site that fails answers 502 with the error code `site_failed`. An imported record belongs to its household, so two households importing one page keep separate versions and neither learns the other has it |
| 2026-11-10 | Shopping ticks stay per food, as `shopping_marks` already kept them, not per line: a merged line shows ticked only when every food on it is; ticking it ticks them all; a tick sent for a line that has since merged or split lands on the lines covering that food now; a split keeps each part's tick. "Always have" on a merged line leaves the whole line off |
| 2026-11-15 | Photos follow their version's visibility. `/media` serves a photo only to a household that can see a version using it (as its photo or a step's), through the same `visible_to` every recipe query uses, so sharing (T31) widens photos with it; any other photo answers the 404 of an id that was never stored, so asking by id confirms nothing. Photos are stored once by content, so one photo can be several versions': seeing one of them is enough. A food's picture is everyone's, as the food is, and so `mise-ingest` takes it only from versions no household owns. The answer is `Cache-Control: private` (it was `public`): a proxy or CDN in front must not keep a photo and answer for the server without the check, while the browser that asked still keeps it for a year, since a media id never changes its bytes. The service worker's kept recipes and photos, served without asking the server, are forgotten on signing out and when another household signs in on the same browser |
| 2026-11-17 | A recipe written in the app gets a dish of its own, marked as made by a person with its version pinned, so grouping never moves it or renames it; it does not join a dish with the same title. Its ingredient lines are typed as text and read by `mise_core::ingredient_line`, and the text is kept beside what was read |
| 2026-11-17 | An uploaded photo is decoded and encoded again before it is stored, so only the picture is kept: no camera metadata (where and when it was taken), and nothing else a file can hide. At most 20 MB and 50 megapixels |
| 2026-11-17 | Foods stay shared by the whole install, and matching makes a food for any new ingredient name, a private recipe's included. So the food search offers a household the foods mise was given or a person edited, and a matched food only when a version it can see uses it |
| 2026-11-22 | RUSTSEC-2026-0543 (chrono unmaintained) is accepted in `deny.toml`: it reports no flaw, and oauth2 and openidconnect keep chrono in the tree whatever mise does. mise's own code moves off it in T34; review by 2027-05-01 |
| 2026-11-24 | Rust is raised to 1.100.0 by hand in all five places (ADR 0007), and Renovate no longer moves `rust-toolchain.toml` on its own. reqwest is held below 0.13 in `renovate.json` while openidconnect and oauth2 build against 0.12, so the importer and single sign-on keep one build of it |
| 2026-11-24 | A fork (T30) is a written recipe of the household's on the original's dish, pinned there, with the original's option values and `parent_variant_id` naming it. It copies the original at one serving count, keeps each line's food, and writes a line out from its stored parts (`Line::text`, which the parser reads back unchanged) only when no typed text was kept. A line's allergens and pantry mark, which the editor doesn't show, follow it through a fork and every later edit, matched by food or else by name. Nutrition is left behind, since it stops being true at the first change. Grouping sets forks aside while it rebuilds the dishes it owns and puts each back in whatever its dish became, or in a dish of its own when nothing of that dish is left |
| 2026-11-24 | Sharing (T31) stays in `visible_to`, the one rule every recipe query goes through: it now reads each version's level, the partner links (one way: a household chooses whom it shares with, and the other shares back only by adding it too) and the install's cap. The cap, `SHARING_MAX_LEVEL`, is written to a one-row table when the server starts rather than checked only when a share is set, so lowering it hides at once what was shared beyond it, and raising it again restores every household's choice. A household's default applies to recipes it writes and forks it makes; imported pages stay private to the importing household |
| 2026-11-24 | Import from files (T27) reads what a file holds, not its name: a zip (and the zips inside it, two deep, as Tandoor nests them), a gzip (a Paprika recipe) or JSON, sorted into a format by its fields. Each format is a source of its own (`file:paprika`, `file:mealie`, …), and a recipe's id in it is the app's own when it has one (Paprika's `uid`, Mealie's and Nextcloud's `id`), else its link, else a hash. A photo comes only from the file; links to photos aren't fetched, so a file import never makes the server reach out. Limits: 100 MB sent, 300 MB and 20,000 files unpacked, 25 MB for any one, 2,000 recipes, and one file import at a time. The file is the request's whole body, sent as an `application/` type, which a form on another site can't send |
| 2026-11-24 | Requests from other sites (T6) are refused by the browser's own `Sec-Fetch-Site` label, falling back to `Origin` against the host or `PUBLIC_BASE_URL`, as Go's `net/http` does, rather than by a CSRF token or a custom header the web app would have to send: it needs nothing from the app, covers the two routes that take no body (sign-out, fork) and a sibling site on the same domain, which `SameSite=Lax` lets through, and leaves the `mise` command and scripts with a token alone. The Content-Security-Policy allows nothing inline and nothing from elsewhere, which the app needs none of |
| 2026-11-24 | mise's own dates and times use `time` rather than chrono (T34): `time::Date` for weeks and plans, `OffsetDateTime` for timestamps, through sqlx's and utoipa's `time` features. `time` was already in the tree (cookies, sessions) and reads plainly for date arithmetic; jiff would have been a third date library. Dates still go out as `2026-11-23` and timestamps as RFC 3339 in UTC (`time::serde::rfc3339`), so the API document is unchanged; fractional seconds are written with as many digits as they need rather than in threes. chrono stays in `Cargo.lock` only through oauth2 and openidconnect, and RUSTSEC-2026-0543 stays accepted until they drop it |
| 2026-11-24 | Observability (T9) adds nothing to run beside mise: a request id on every answer and log line (a proxy's own when it is plain), JSON logs as an option, `/api/v1/ready` for whether the database answers, and request counts and durations by route in Prometheus's text format, written by mise itself (no metrics crate) and served only on a port of their own (`MISE_METRICS_BIND`), so nothing about traffic is ever public. Routes are labelled as the router writes them, so the series stay few whatever is asked for |
| 2026-11-24 | Releases (T10) are `v` tags on `main`. The tag's pipeline runs every check, then pushes the image to the project's container registry (`registry.gitlab.pauldrakehughes.com/personal/mise`) as the version and, for a full release, `latest`, and makes a GitLab release from the version's section of `CHANGELOG.md` (Keep a Changelog). The tag must match the crates' version. `compose.yaml` still builds by default; `MISE_IMAGE` runs a released image instead. Pre-releases (`-rc.1`) try the release path without moving `latest` |
| 2026-11-24 | From a code review: single sign-on now finishes only in the browser that started it (a 15-minute `mise_oidc_state` cookie the callback must match, so nobody can sign someone into their account), returns only to addresses that stay on the site (no control characters or whitespace, resolved against the site), lets in only people with an account unless `OIDC_ALLOWED_GROUP` or `OIDC_OPEN_SIGNUP` says otherwise, and never links to an admin's account by email. A fork of another household's recipe starts private whatever the forking household's default, and reading lines in the editor offers only foods the household could find by searching |
| 2026-11-24 | Nothing an admin or an import does can stop later imports (T39). Merging a food into one below it moves that food to the merged one's place first, so no merge makes a loop, and a loop put in the tree by hand makes option derivation fail naming its foods rather than run forever. The import stages' lock is held on a connection that is closed, not returned to the pool, if the import ends any way but cleanly, so the server drops the lock with the session. Imported titles keep at most 200 characters, as the editor allows, and every slug at most 80, cut at a word |
| 2026-11-24 | A version is planned, as it is shown, at up to 24 servings or its largest published yield when that is more (T40): one rule, `variants::max_servings` on the server and `maxServings` in the web app. The dish list refuses a `type` that isn't a kind of dish (400) rather than finding nothing, which is how search's "Everything" (sent as `all`) had shown no dishes |
| 2026-11-24 | What the web app holds in memory follows the account (T41): when any session check finds another account than the one it was read as (someone else signed in in another tab, or after this session ended, or nobody now), every cached query but the session is dropped, as signing out already did; and every query of a household's data names the account in its key. What the device stores (lists, waiting changes) was already kept per account, and stays: a change one person made offline isn't lost when someone else signs in, and is never sent as them. Recipes kept for offline use are still forgotten when another household signs in |
| 2026-11-24 | Every query in `mise-api` is a checked sqlx macro (T35), compared with the schema at build time against metadata committed in `crates/mise-api/.sqlx`, so a build needs no database. `scripts/sqlx-prepare` writes it from `mise_sqlx`, a database of its own migrated by `mise-db`'s `migrate` example, rather than `cargo sqlx prepare`: sqlx-cli isn't installed anywhere mise builds, and the example uses the same embedded migrations the server applies. The two rules queries had pasted in as SQL text, the dish's default version and whether a household may know of a food, became SQL functions beside `visible_to` (migration 0021), so every query is one checked statement. Plan, shopping, recipes and accounts keep their SQL in a `queries` module beside the handlers, answering with named rows; only a column's nullability is ever overridden, never its type, so every type stays checked |
| 2026-11-24 | The brands matching strips from ingredient names are data (T36): the `brands` table, seeded with the 42 `mise-core` listed, edited by the curation ops `brand` and `unbrand` and read once a matching run; `mise-core` keeps the rules (`food_names::Brands`, longest first) and takes the list as an argument. Taking away a shipped brand keeps its row, marked removed, so `mise food export` can write the `unbrand` a rebuilt database needs. An edit counts from the next matching run (`mise match-foods --reset` redoes foods already made), since the pipeline applies curation after matching |
| 2026-11-25 | Two names for one food are put to a person (T37): after matching, the foods it made whose names match once plurals are folded and the words that only say how a food was prepared are dropped (`food_names::duplicate_key`) are paired up, and each pair becomes a `food_duplicate` review item answered one food (`merge`), two foods (the new `distinct` op) or a kind of the other (`set_parent`). The pairing goes by those words rather than a similarity score: on the full archive (2,016 matched foods) a trigram threshold raises 1,013 pairs at 0.5 and still 41 at 0.8, a third of them different foods ("Milk" and "Dark Chocolate"), where the words raise 38, nearly all real. "Two foods" is kept by name in `food_distinctions`, since a reset deletes the foods matching made, so a rebuilt database doesn't ask again; `mise food export` writes the pairs out. Matching also reports foods per 100 ingredient lines, in the pipeline snapshot |
| 2026-11-29 | Food swaps are put to a person (T38): a `food_swap` item, raised when versions of at least two dishes swap one food for another, is listed on the review page with each dish and the version that makes the swap, and answered another name (`merge`, the food swapped in into the usual one), substitute (the new `substitute` op: a `substitute` link both ways, both foods made someone's own (`origin = 'user'`) so a reset keeps them) or unrelated (the new `unrelated` op, kept by name in `unrelated_foods` as `distinct` is, since a reset makes the foods afresh). Swap answers are their own verdicts (`alias`, `substitute`, `keep`), the suggested one listed first, rather than accept and reject, whose meaning would turn on which answer the item suggests. A pair once answered isn't raised again, and the later of `substitute` and `unrelated` replaces the other; `mise food export` writes both out |
| 2026-11-29 | The database enforces what the code already kept (T42): a dish's slug is unique (`dishes_slug_key`, replacing the plain index), and each of the 12 foreign keys that had none gets an index that starts with its columns (users', households', foods' and versions' referencing tables among them), so a delete on the referenced side and a lookup by the key no longer read a whole table. A test reads the catalog and fails for any foreign key without such an index; a partial index counts only when all it leaves out is rows whose key is null. Two recipes saved at the same moment under one title now fail one save instead of sharing an address |
| 2026-11-29 | What households chose for a food outlives the food (T43). A merge moves pantry staples, per-food weight units and the list's ticks to the food merged into, a household's own choice for that food standing where it had both. `mise match-foods --reset` now undoes matching and matches again in one transaction (`foods::reset_matching` returns the new run's stats), so it can move the choices on matched foods to their heirs: the food most of the old food's lines match now, or, with no lines to follow, the food its name names; where two ticks land on one food in one week the one not ticked wins, so nothing is left unbought. Before, staples and weight units cascaded away with the food and ticks were left naming a food that was gone |
