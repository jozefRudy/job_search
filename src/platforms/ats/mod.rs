use crate::db::UpsertResult;
use crate::models::{NewJob, Platform};
use crate::term::CursorGuard;
use anyhow::Result;
use futures::StreamExt;

pub mod ashby;
pub mod greenhouse;
pub mod judge;
pub mod lever;
pub mod source;

#[async_trait::async_trait]
pub trait AtsClient: Send + Sync {
    fn platform(&self) -> Platform;

    async fn fetch_board(
        &self,
        client: &reqwest::Client,
        token: &str,
        company: &str,
    ) -> Result<Vec<NewJob>>;
}

/// Boards keep postings published long after they are filled; ignore stale ones.
const MAX_AGE_DAYS: i64 = 30;

/// 404/410 means the board is gone for good; any other error is transient.
fn board_gone(err: &anyhow::Error) -> bool {
    err.downcast_ref::<reqwest::Error>()
        .and_then(reqwest::Error::status)
        .is_some_and(|status| {
            status == reqwest::StatusCode::NOT_FOUND || status == reqwest::StatusCode::GONE
        })
}

/// Boards fetched in parallel; the judge runs at the same width so it never throttles.
pub const BOARD_CONCURRENCY: usize = 2;

/// Per-board counts, folded sequentially so concurrency stays local to the loop.
#[derive(Default)]
struct BoardCounts {
    company: String,
    fetched: usize,
    skipped: usize,
    new: usize,
    existing: usize,
    dead: bool,
}

/// One ingest pass's totals, printed by the caller like every other platform.
pub struct FetchSummary {
    boards: usize,
    dead: usize,
    fetched: usize,
    new: usize,
    existing: usize,
    skipped: usize,
}

impl std::fmt::Display for FetchSummary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "ats: {} boards ({} dead, {} live) | jobs seen {}: {} within {MAX_AGE_DAYS}d ({} new, {} existing), {} old dropped",
            self.boards + self.dead,
            self.dead,
            self.boards,
            self.fetched + self.skipped,
            self.fetched,
            self.new,
            self.existing,
            self.skipped
        )
    }
}

/// Fetch every board, judge remote locations for the user's region, store unseen jobs.
pub async fn fetch_and_store(
    client: &reqwest::Client,
    db: &crate::db::Db,
    judge: &judge::Judge,
    region: crate::region::Region,
) -> Result<FetchSummary> {
    let sha = source::head_sha(client).await?;
    let dir = source::source_dir(&sha);
    source::download_all(client, &sha, &dir).await?;
    let boards = source::boards(&dir)?;
    let short_sha = &sha[..sha.len().min(7)];
    eprintln!(
        "ats source: {}@{short_sha}, {} boards",
        source::REPO,
        boards.len()
    );

    let clients: [&dyn AtsClient; 3] = [&greenhouse::Greenhouse, &ashby::Ashby, &lever::Lever];
    let cutoff = chrono::Utc::now() - chrono::Duration::days(MAX_AGE_DAYS);
    let targets: Vec<(&dyn AtsClient, &source::Board)> = clients
        .iter()
        .flat_map(|scraper| {
            boards
                .iter()
                .filter(|b| b.ats == scraper.platform())
                .map(move |b| (*scraper, b))
        })
        .collect();
    let total = targets.len();
    let guard = CursorGuard::new();

    let (mut dead, mut fetched, mut new, mut existing, mut skipped) = (0, 0, 0, 0, 0);
    let mut done = 0;
    let mut boards_stream =
        futures::stream::iter(targets.iter().map(|(scraper, board)| async move {
            process_board(*scraper, client, db, judge, region, board, cutoff).await
        }))
        .buffer_unordered(BOARD_CONCURRENCY);

    while let Some(result) = boards_stream.next().await {
        let counts = result?;
        done += 1;
        eprint!(
            "\r    Progress: {done:>5}/{total:<5} {:<40.40}",
            counts.company
        );
        if counts.dead {
            dead += 1;
        }
        fetched += counts.fetched;
        skipped += counts.skipped;
        new += counts.new;
        existing += counts.existing;
    }

    drop(guard);

    Ok(FetchSummary {
        boards: total - dead,
        dead,
        fetched,
        new,
        existing,
        skipped,
    })
}

/// Fetch one board, keep postings inside the cutoff, store unseen jobs.
async fn process_board(
    scraper: &dyn AtsClient,
    client: &reqwest::Client,
    db: &crate::db::Db,
    judge: &judge::Judge,
    region: crate::region::Region,
    board: &source::Board,
    cutoff: chrono::DateTime<chrono::Utc>,
) -> Result<BoardCounts> {
    let mut counts = BoardCounts {
        company: board.company.clone(),
        ..BoardCounts::default()
    };

    // Greenhouse throttles per IP; keep even the fast responses spaced out.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    let mut jobs = match scraper
        .fetch_board(client, &board.token, &board.company)
        .await
    {
        Ok(jobs) => jobs,
        Err(err) if board_gone(&err) => {
            counts.dead = true;
            return Ok(counts);
        }
        Err(_) => {
            tokio::time::sleep(std::time::Duration::from_secs(10)).await;
            match scraper
                .fetch_board(client, &board.token, &board.company)
                .await
            {
                Ok(jobs) => jobs,
                Err(err) => {
                    eprintln!("\n    warn: skipped {} after retry: {err}", board.company);
                    return Ok(counts);
                }
            }
        }
    };

    let before = jobs.len();
    jobs.retain(|job| job.created_at > cutoff);
    counts.skipped = before - jobs.len();
    counts.fetched = jobs.len();

    let jobs = with_region(jobs, judge, region).await?;
    let ids: Vec<String> = jobs.iter().map(|job| job.external_id.clone()).collect();
    let unseen: std::collections::HashSet<String> = db
        .filter_new(&scraper.platform(), &ids)
        .await?
        .into_iter()
        .collect();
    counts.existing = ids.len() - unseen.len();
    for job in jobs.iter().filter(|job| unseen.contains(&job.external_id)) {
        match db.upsert_job(job).await? {
            UpsertResult::New(_) => counts.new += 1,
            UpsertResult::Updated(_) => counts.existing += 1,
            UpsertResult::Duplicate(_) => {
                counts.existing += 1;
                db.mark_rejected(&scraper.platform(), &job.external_id, "duplicate")
                    .await?;
            }
        }
    }
    Ok(counts)
}

/// Remote postings get a region verdict; on-site or location-less ones stay false.
pub async fn with_region(
    jobs: Vec<crate::models::NewJob>,
    judge: &judge::Judge,
    region: crate::region::Region,
) -> Result<Vec<crate::models::NewJob>> {
    let unique: std::collections::BTreeSet<Vec<String>> = jobs
        .iter()
        .filter(|job| job.remote)
        .map(location_names)
        .filter(|names| !names.is_empty())
        .collect();
    if unique.is_empty() {
        return Ok(jobs);
    }

    let locations: Vec<Vec<String>> = unique.into_iter().collect();
    let keys: Vec<&[String]> = locations.iter().map(Vec::as_slice).collect();
    let verdicts: std::collections::HashMap<&[String], bool> = keys
        .iter()
        .copied()
        .zip(judge.allowed(&keys, region).await?)
        .collect();

    Ok(jobs
        .into_iter()
        .map(|mut job| {
            if job.remote {
                job.remote = verdicts
                    .get(location_names(&job).as_slice())
                    .copied()
                    .unwrap_or(false);
            }
            job
        })
        .collect())
}

fn location_names(job: &crate::models::NewJob) -> Vec<String> {
    match &job.raw {
        crate::models::Data::Greenhouse { detail }
        | crate::models::Data::Ashby { detail }
        | crate::models::Data::Lever { detail } => detail.location_names.clone(),
        _ => Vec::new(),
    }
}
