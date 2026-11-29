//! `mise` command-line tool: database setup and data-core jobs.

mod dish;
mod food;
mod gate;
mod scaling;
mod user;

use clap::{Parser, Subcommand};
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(
    name = "mise",
    version,
    about = "mise recipe system: admin and data tools"
)]
struct Cli {
    #[arg(long, env = "DATABASE_URL", global = true, hide_env_values = true)]
    database_url: Option<String>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Apply database migrations.
    Migrate,
    /// Import a seed bundle directory (see docs/seed-bundle.md).
    ImportBundle {
        /// Directory containing manifest.json and variants.ndjson.
        dir: std::path::PathBuf,
    },
    /// Import recipes into a household from elsewhere.
    #[command(subcommand)]
    Import(ImportCommand),
    /// Match ingredient lines to foods and propose the food tree.
    MatchFoods {
        /// First undo the previous matching run (keeps imported food knowledge).
        #[arg(long)]
        reset: bool,
    },
    /// Group variants into dishes (re-runnable; leaves dishes and placements made by a person alone).
    GroupDishes,
    /// Derive each dish's options (protein, portion, version) from its variants. Re-runnable.
    DeriveOptions,
    /// Delete imported variants: one content type (e.g. ready meals), or whatever a re-exported bundle no longer
    /// contains. Re-run group-dishes and derive-options after.
    Prune {
        #[arg(long, value_parser = ["ready_meal", "product", "add_on"], required_unless_present = "missing_from", conflicts_with = "missing_from")]
        content_type: Option<String>,
        /// Seed bundle directory: remove this source's variants that are not in it.
        #[arg(long)]
        missing_from: Option<std::path::PathBuf>,
    },
    /// Store referenced photos under MEDIA_ROOT, link them to variants, steps and foods, and make web copies.
    /// Resumable: a re-run only reads files and makes copies it has not done yet.
    IngestMedia {
        /// Archive root the media paths are relative to (the bundle's `media_root`, e.g. D:/Recipes).
        #[arg(long, required_unless_present = "derivatives_only")]
        from: Option<std::path::PathBuf>,
        /// Where media is stored. Hard links are used when this is on the same volume as the archive.
        #[arg(long, env = "MEDIA_ROOT", default_value = "./data/media")]
        media_root: std::path::PathBuf,
        /// Read at most this many new files, and make web copies for at most this many media (trial runs).
        #[arg(long)]
        limit: Option<usize>,
        /// Store and link only; make web copies in a later run.
        #[arg(long)]
        skip_derivatives: bool,
        /// Only make missing web copies of media already stored.
        #[arg(long, conflicts_with = "skip_derivatives")]
        derivatives_only: bool,
        /// Worker threads for hashing and resizing (default: all cores).
        #[arg(long)]
        jobs: Option<usize>,
    },
    /// Parse step text into amount templates, linking amounts to ingredient lines. Re-runnable.
    ParseSteps,
    /// Write the phase 2 gate report: automatic tests of scaled amounts plus a sample to check by hand (read-only).
    ScalingReport {
        /// Number of recipes to sample.
        #[arg(long, default_value_t = 500)]
        sample: usize,
        /// HTML file to write.
        #[arg(long, default_value = "reports/scaling-500.html")]
        out: std::path::PathBuf,
        /// Seed for the sample: the same seed on the same data picks the same recipes.
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Text file of variant ids, one per line: sample from these (one per dish) instead of every dish's default.
        #[arg(long)]
        only: Option<std::path::PathBuf>,
    },
    /// Inspect and curate foods, brands and the food tree.
    #[command(subcommand)]
    Food(food::FoodCommand),
    /// Record decisions about which recipes belong in one dish.
    #[command(subcommand)]
    Dish(dish::DishCommand),
    /// Manage accounts (e.g. reset a lost admin password).
    #[command(subcommand)]
    User(user::UserCommand),
    /// Write the phase 1 gate report: a stratified sample of dishes to check grouping by hand (read-only).
    GateReport {
        /// Number of dishes to sample.
        #[arg(long, default_value_t = 500)]
        sample: usize,
        /// HTML file to write.
        #[arg(long, default_value = "reports/gate-500.html")]
        out: std::path::PathBuf,
        /// Seed for the sample: the same seed on the same data picks the same dishes.
        #[arg(long, default_value_t = 1)]
        seed: u64,
    },
}

/// Writes `value` to `file` as indented JSON ending in a newline, as the curation files are kept. To a file, not
/// standard output, which the log shares.
fn write_json(file: &std::path::Path, value: serde_json::Value) -> anyhow::Result<()> {
    use anyhow::Context;
    let mut text = serde_json::to_string_pretty(&value)?;
    text.push('\n');
    std::fs::write(file, text).with_context(|| format!("writing {}", file.display()))
}

#[derive(Subcommand)]
enum ImportCommand {
    /// Fetch a web page and import each recipe on it (schema.org Recipe data) into a household, which alone sees
    /// it. Only public addresses are fetched unless IMPORT_ALLOW_PRIVATE=true. Importing an unchanged page again
    /// changes nothing.
    Url {
        /// The page's address.
        url: url::Url,
        /// The household the recipes belong to, by name; may be left out when the install has one household.
        #[arg(long)]
        household: Option<String>,
        /// Where photos are stored.
        #[arg(long, env = "MEDIA_ROOT", default_value = "./data/media")]
        media_root: std::path::PathBuf,
    },
    /// Import the recipes in another recipe app's export into a household, which alone sees them: schema.org JSON,
    /// a Nextcloud Cookbook folder (or the folder zipped), a Mealie or Tandoor export zip, or a Paprika export
    /// (.paprikarecipes). Importing an unchanged export again changes nothing.
    File {
        /// The export: a file, or a folder of them.
        path: std::path::PathBuf,
        /// The household the recipes belong to, by name; may be left out when the install has one household.
        #[arg(long)]
        household: Option<String>,
        /// Where photos are stored.
        #[arg(long, env = "MEDIA_ROOT", default_value = "./data/media")]
        media_root: std::path::PathBuf,
    },
}

/// Prints what an import did, a recipe to a line.
fn print_imported(imported: &[mise_ingest::import::Imported]) {
    for r in imported {
        let what = if r.unchanged { "unchanged" } else { "imported" };
        println!(
            "{what}: {} (/dishes/{}?v={})",
            r.title, r.dish_slug, r.variant_id
        );
        if let Some(why) = &r.photo_problem {
            println!("  {why}");
        }
    }
}

/// The household named `name`, or the install's only household when no name is given.
async fn household(pool: &sqlx::PgPool, name: Option<&str>) -> anyhow::Result<uuid::Uuid> {
    let found: Vec<(uuid::Uuid, String)> = sqlx::query_as(
        "SELECT id, name FROM households WHERE $1::text IS NULL OR name = $1 ORDER BY created_at",
    )
    .bind(name)
    .fetch_all(pool)
    .await?;
    match (found.as_slice(), name) {
        ([(id, _)], _) => Ok(*id),
        ([], Some(name)) => anyhow::bail!("no household is called {name:?}"),
        ([], None) => {
            anyhow::bail!("there are no households yet: set the install up in the web app first")
        }
        (_, Some(name)) => anyhow::bail!("more than one household is called {name:?}"),
        (all, None) => anyhow::bail!(
            "say which household with --household: {}",
            all.iter()
                .map(|(_, n)| n.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,sqlx=error")),
        )
        .init();

    let cli = Cli::parse();
    let database_url = cli
        .database_url
        .ok_or_else(|| anyhow::anyhow!("DATABASE_URL is not set (see .env.example)"))?;

    let pool = mise_db::connect(&database_url).await?;
    match cli.command {
        Command::Migrate => {
            mise_db::migrate(&pool).await?;
            tracing::info!("migrations applied");
        }
        Command::ImportBundle { dir } => {
            let started = std::time::Instant::now();
            let stats = mise_ingest::bundle::import_bundle(&pool, &dir).await?;
            tracing::info!(
                ?stats,
                elapsed_s = started.elapsed().as_secs(),
                "bundle imported"
            );
            let foods = dir.join("foods.ndjson");
            if foods.exists() {
                let added = mise_ingest::foods::import_food_knowledge(&pool, &foods).await?;
                tracing::info!(added, "food knowledge imported");
            }
        }
        Command::Import(ImportCommand::Url {
            url,
            household: name,
            media_root,
        }) => {
            let household = household(&pool, name.as_deref()).await?;
            let fetcher = mise_ingest::fetch::Fetcher::from_env();
            let imported =
                mise_ingest::web::import_url(&pool, &media_root, &fetcher, household, &url).await?;
            print_imported(&imported);
        }
        Command::Import(ImportCommand::File {
            path,
            household: name,
            media_root,
        }) => {
            let household = household(&pool, name.as_deref()).await?;
            let imported =
                mise_ingest::files::import_path(&pool, &media_root, household, &path).await?;
            print_imported(&imported.recipes);
            for s in &imported.skipped {
                println!("skipped: {}: {}", s.path, s.reason);
            }
        }
        Command::MatchFoods { reset } => {
            let started = std::time::Instant::now();
            // A reset undoes the previous run and matches again in one go, carrying households' choices over.
            let stats = if reset {
                mise_ingest::foods::reset_matching(&pool).await?
            } else {
                mise_ingest::foods::match_foods(&pool).await?
            };
            tracing::info!(
                ?stats,
                elapsed_s = started.elapsed().as_secs(),
                "foods matched"
            );
        }
        Command::GroupDishes => {
            let started = std::time::Instant::now();
            let stats = mise_ingest::dishes::group_dishes(&pool).await?;
            tracing::info!(
                ?stats,
                elapsed_s = started.elapsed().as_secs(),
                "dishes grouped"
            );
        }
        Command::DeriveOptions => {
            let started = std::time::Instant::now();
            let stats = mise_ingest::options::derive_options(&pool).await?;
            tracing::info!(
                ?stats,
                elapsed_s = started.elapsed().as_secs(),
                "options derived"
            );
        }
        Command::Prune {
            content_type,
            missing_from,
        } => {
            let stats = match (content_type, missing_from) {
                (Some(ct), _) => mise_ingest::prune::prune_content_type(&pool, &ct).await?,
                (None, Some(dir)) => mise_ingest::prune::prune_missing_from(&pool, &dir).await?,
                (None, None) => unreachable!("clap requires one of them"),
            };
            tracing::info!(?stats, "pruned");
        }
        Command::IngestMedia {
            from,
            media_root,
            limit,
            skip_derivatives,
            derivatives_only,
            jobs,
        } => {
            let opts = mise_ingest::media::MediaOptions {
                archive_root: from,
                media_root,
                limit,
                jobs: jobs
                    .unwrap_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get())),
            };
            if !derivatives_only {
                let started = std::time::Instant::now();
                let stats = mise_ingest::media::store_and_link(&pool, &opts).await?;
                tracing::info!(
                    ?stats,
                    elapsed_s = started.elapsed().as_secs(),
                    "media stored and linked"
                );
            }
            if !skip_derivatives {
                let started = std::time::Instant::now();
                let stats = mise_ingest::media::make_derivatives(&pool, &opts).await?;
                tracing::info!(
                    ?stats,
                    elapsed_s = started.elapsed().as_secs(),
                    "web copies made"
                );
            }
        }
        Command::ParseSteps => {
            let started = std::time::Instant::now();
            let stats = mise_ingest::steps::parse_steps(&pool).await?;
            tracing::info!(
                ?stats,
                elapsed_s = started.elapsed().as_secs(),
                "steps parsed"
            );
        }
        Command::ScalingReport {
            sample,
            out,
            seed,
            only,
        } => {
            let only = only
                .map(|path| {
                    anyhow::Ok(
                        std::fs::read_to_string(path)?
                            .split_whitespace()
                            .map(str::parse)
                            .collect::<Result<Vec<uuid::Uuid>, _>>()?,
                    )
                })
                .transpose()?;
            let s = scaling::write_report(&pool, sample, seed, &out, only.as_deref()).await?;
            tracing::info!(
                cases = s.step_overall.0,
                right_pct = format!("{:.1}", s.step_overall.1),
                "step amounts at 4, all recipes"
            );
            tracing::info!(
                cases = s.step_sample.0,
                right_pct = format!("{:.1}", s.step_sample.1),
                "step amounts at 4, sample"
            );
            tracing::info!(
                cases = s.whole_line_3.0,
                right_pct = format!("{:.1}", s.whole_line_3.1),
                "whole-line step amounts at 3"
            );
            tracing::info!(
                cases = s.whole_line_6.0,
                right_pct = format!("{:.1}", s.whole_line_6.1),
                "whole-line step amounts at 6"
            );
            tracing::info!(
                cases = s.ingredient_3.0,
                right_pct = format!("{:.1}", s.ingredient_3.1),
                "ingredient amounts at 3"
            );
            tracing::info!(
                cases = s.ingredient_6.0,
                right_pct = format!("{:.1}", s.ingredient_6.1),
                "ingredient amounts at 6"
            );
            tracing::info!(out = %out.display(), "scaling report written");
        }
        Command::Food(cmd) => food::run(&pool, cmd).await?,
        Command::Dish(cmd) => dish::run(&pool, cmd).await?,
        Command::User(cmd) => user::run(&pool, cmd).await?,
        Command::GateReport { sample, out, seed } => {
            let report = gate::write_report(&pool, sample, seed, &out).await?;
            let bytes = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
            for s in &report.strata {
                tracing::info!(
                    stratum = s.key,
                    in_data = s.population,
                    sampled = s.sampled,
                    "stratum"
                );
            }
            tracing::info!(dishes = report.cards.len(), seed, kib = bytes / 1024, out = %out.display(), "gate report written");
        }
    }
    Ok(())
}
