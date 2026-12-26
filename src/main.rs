use anyhow::{Context, Result, anyhow, bail};
use chrono::{DateTime, Utc};
use clap::Parser;
use directories::ProjectDirs;
use jobsearch::{
    browser::{BrowserExt, BrowserManager, DEFAULT_INIT_URLS, ensure_init_tabs},
    cli::{
        Cli, Commands, CommonSortBy, ListTarget, ReactAction, SetCmd, SetField, UpdatePlatform,
        UpworkSortBy,
    },
    config::Settings,
    db::{Db, UpsertResult},
    embed::load_default,
    embeddings_store::{EmbeddingsStore, VECTOR_SEARCH_MAX_RESULTS, embeddings_dir},
    language::LanguageService,
    models::{Data, JobFilter, NewJob, OtherJobDetail, Platform, Rating, Sort},
    platforms::{
        PlatformClient,
        efinancialcareers::EfinancialcareersScraper,
        hackernews::{ALGOLIA_URL, HackerNewsScraper},
        justjoin::JustjoinScraper,
        linkedin::LinkedInScraper,
        nofluffjobs::NoFluffJobsScraper,
        reddit::RedditScraper,
        remoterocketship::RemoterocketshipScraper,
        upwork::UpworkScraper,
        wellfound::WellfoundScraper,
        workatastartup::WorkatastartupScraper,
    },
    server,
};
use owo_colors::OwoColorize;

fn config_path() -> std::path::PathBuf {
    match std::env::var_os("JOBSEARCH_CONFIG_DIR") {
        Some(dir) => {
            let dir = jobsearch::config::expand_tilde(std::path::Path::new(&dir));
            dir.join("jobsearch.toml")
        }
        None => ProjectDirs::from("", "", "jobsearch")
            .expect("project dirs")
            .config_dir()
            .join("jobsearch.toml"),
    }
}

async fn cmd_init(manager: &BrowserManager, urls: &[&str]) -> Result<()> {
    eprintln!("Launching browser with {} tabs...", urls.len());

    let browser = manager.browser().await?;
    let tabs_before = browser.get_page_urls().await?;
    ensure_init_tabs(&browser, urls).await?;
    let tabs_after = browser.get_page_urls().await?;

    for url in urls {
        let host = jobsearch::browser::host_of(url);
        let was_open = tabs_before
            .iter()
            .filter_map(|u| jobsearch::browser::host_of(u))
            .any(|h| Some(h) == host);
        let is_open = tabs_after
            .iter()
            .filter_map(|u| jobsearch::browser::host_of(u))
            .any(|h| Some(h) == host);
        match (was_open, is_open) {
            (true, _) => eprintln!("  {url} - already open, skipping"),
            (false, true) => eprintln!("  {url} - opened"),
            (false, false) => eprintln!("  {url} - opened (loading...)"),
        }
    }

    eprintln!("\nBrowser is ready with {} tabs.", urls.len());
    eprintln!("Login to each site if needed, then run 'jobsearch update'.");

    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    // Default SIGPIPE so a closed pipe (`jobsearch list | head`) ends the process instead of panicking.
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }

    let cli = Cli::parse();

    let db_path = std::env::var("JOBSEARCH_DATABASE_URL")
        .ok()
        .and_then(|url| url.strip_prefix("sqlite:").map(std::path::PathBuf::from))
        .map_or_else(
            || {
                let dirs = ProjectDirs::from("", "", "jobsearch").expect("project dirs");
                dirs.data_dir().join("jobsearch.db")
            },
            |p| jobsearch::config::expand_tilde(&p),
        );

    if let Some(parent) = db_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let db = Db::open(&db_path).await?;

    match cli.command {
        Commands::Init => {
            let path = config_path();
            if !path.exists() {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&path, toml::to_string_pretty(&Settings::sample())?)?;
                eprintln!("Created sample config at {}", path.display());
            }
            let settings = Settings::load(&path)?;
            let browser = BrowserManager::new(settings.browser.bin);
            cmd_init(&browser, DEFAULT_INIT_URLS).await?;
        }
        Commands::Update(update_cmd) => {
            let settings = Settings::load(&config_path())?;
            let browser = BrowserManager::new(settings.browser.bin.clone());
            cmd_update(update_cmd, &db, &browser, &settings).await?;
        }
        Commands::List(cmd) => cmd_list_with_target(cmd, &db, &db_path).await?,
        Commands::Show(args) => {
            let jobs = db.get_jobs(&args.ids).await?;
            println!("{}", serde_json::to_string_pretty(&jobs)?);
        }
        Commands::Delete { ids } => {
            cmd_delete(&db, ids).await?;
        }
        Commands::React(cmd) => {
            cmd_react(&db, cmd.action).await?;
        }
        Commands::Set(cmd) => cmd_set(&db, cmd).await?,
        Commands::Serve { port } => {
            server::serve(db, &db_path, port).await?;
        }
        Commands::Diagnose => {
            cmd_diagnose(&db, &db_path).await?;
        }
        Commands::Embed(cmd) => {
            cmd_embed(cmd, &db, &db_path).await?;
        }
        Commands::Add(cmd) => cmd_add(cmd, &db).await?,
    }

    Ok(())
}

async fn open_embeddings_store(db: &Db, db_path: &std::path::Path) -> Result<EmbeddingsStore> {
    let cache_dir = db_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("models");
    let embedder = load_default(&cache_dir).await?;
    EmbeddingsStore::open(db_path, db.clone(), embedder).await
}

async fn cmd_embed(
    cmd: jobsearch::cli::EmbedCmd,
    db: &Db,
    db_path: &std::path::Path,
) -> Result<()> {
    let base = db_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."));
    let embedder = load_default(&base.join("models")).await?;
    if cmd.force {
        db.reset_vectorized().await?;
        let dataset_dir = embeddings_dir(base, embedder.identity().id());
        if dataset_dir.exists() {
            tokio::fs::remove_dir_all(&dataset_dir).await?;
        }
    }
    let store = EmbeddingsStore::open(db_path, db.clone(), embedder).await?;

    let _indexed = store
        .index_unvectorized(cmd.batch_size, |total| {
            eprint!("\rIndexed {total:>5} jobs");
        })
        .await?;
    eprintln!();
    Ok(())
}

async fn cmd_update(
    update_cmd: jobsearch::cli::UpdateCmd,
    db: &Db,
    browser: &BrowserManager,
    settings: &Settings,
) -> Result<()> {
    let lang = LanguageService::new();
    match update_cmd.platform {
        UpdatePlatform::Upwork => {
            if settings.providers.upwork.urls.is_empty() {
                bail!("no URLs configured for upwork in jobsearch.toml");
            }
            let scraper = UpworkScraper::new();
            for url in &settings.providers.upwork.urls {
                fetch_and_store(db, browser, &scraper, url, settings.pause_ms).await?;
            }
        }
        UpdatePlatform::Nofluff => {
            if settings.providers.nofluffjobs.urls.is_empty() {
                bail!("no URLs configured for nofluffjobs in jobsearch.toml");
            }
            let scraper = NoFluffJobsScraper::new(lang);
            for url in &settings.providers.nofluffjobs.urls {
                fetch_and_store(db, browser, &scraper, url, settings.pause_ms).await?;
            }
        }
        UpdatePlatform::Efinancialcareers => {
            if settings.providers.efinancialcareers.urls.is_empty() {
                bail!("no URLs configured for efinancialcareers in jobsearch.toml");
            }
            let scraper = EfinancialcareersScraper::new(lang);
            for url in &settings.providers.efinancialcareers.urls {
                fetch_and_store(db, browser, &scraper, url, settings.pause_ms).await?;
            }
        }
        UpdatePlatform::Hackernews => {
            let llm = jobsearch::config::shared_llm(&settings.llm)?;
            let scraper = HackerNewsScraper::new(llm, settings.personal_info.location);
            fetch_and_store(db, browser, &scraper, ALGOLIA_URL, settings.pause_ms).await?;
        }
        UpdatePlatform::LinkedIn => {
            if settings.providers.linkedin.urls.is_empty() {
                bail!("no URLs configured for linkedin in jobsearch.toml");
            }
            for url in &settings.providers.linkedin.urls {
                let scraper = LinkedInScraper::try_new(url)?;
                fetch_and_store(db, browser, &scraper, url, settings.pause_ms).await?;
            }
        }
        UpdatePlatform::Reddit => {
            let llm = jobsearch::config::shared_llm(&settings.llm)?;
            let scraper = RedditScraper::new(llm, settings.personal_info.location)?;
            fetch_and_store(
                db,
                browser,
                &scraper,
                "https://www.reddit.com",
                settings.pause_ms,
            )
            .await?;
        }
        UpdatePlatform::Workatastartup => {
            if settings.providers.workatastartup.urls.is_empty() {
                bail!("no URLs configured for workatastartup in jobsearch.toml");
            }
            let scraper = WorkatastartupScraper::new();
            for url in &settings.providers.workatastartup.urls {
                fetch_and_store(db, browser, &scraper, url, settings.pause_ms).await?;
            }
        }
        UpdatePlatform::Ats => {
            let client = reqwest::Client::new();
            let judge = jobsearch::platforms::ats::judge::Judge::new(&settings.typesafe)?;
            judge.check().await?;
            let summary = jobsearch::platforms::ats::fetch_and_store(
                &client,
                db,
                &judge,
                settings.personal_info.location,
            )
            .await
            .context("ats ingest failed")?;
            eprintln!("    {summary}");
        }
        UpdatePlatform::Wellfound => {
            if settings.providers.wellfound.urls.is_empty() {
                bail!("no URLs configured for wellfound in jobsearch.toml");
            }
            let scraper = WellfoundScraper::new(lang, settings.personal_info.location);
            for url in &settings.providers.wellfound.urls {
                fetch_and_store(db, browser, &scraper, url, settings.pause_ms).await?;
            }
        }
        UpdatePlatform::Justjoin => {
            update_justjoin(db, browser, settings, lang).await?;
        }
        UpdatePlatform::Remoterocketship => {
            update_remoterocketship(db, browser, settings).await?;
        }
    }
    Ok(())
}

async fn update_justjoin(
    db: &Db,
    browser: &BrowserManager,
    settings: &Settings,
    lang: LanguageService,
) -> Result<()> {
    if settings.providers.justjoin.urls.is_empty() {
        bail!("no URLs configured for justjoin in jobsearch.toml");
    }
    let scraper = JustjoinScraper::new(lang);
    for url in &settings.providers.justjoin.urls {
        fetch_and_store(db, browser, &scraper, url, settings.pause_ms).await?;
    }
    Ok(())
}

async fn update_remoterocketship(
    db: &Db,
    browser: &BrowserManager,
    settings: &Settings,
) -> Result<()> {
    if settings.providers.remoterocketship.urls.is_empty() {
        bail!("no URLs configured for remoterocketship in jobsearch.toml");
    }
    let scraper = RemoterocketshipScraper;
    for url in &settings.providers.remoterocketship.urls {
        fetch_and_store(db, browser, &scraper, url, settings.pause_ms).await?;
    }
    Ok(())
}

fn common_query(
    common: jobsearch::cli::CommonListArgs,
    sort: CommonSortBy,
    platform: Option<Platform>,
) -> (JobFilter, Sort, Option<String>) {
    let filter = JobFilter {
        platform,
        applied: common.applied,
        rating: common.rating,
        remote: common.remote,
        recency: common.recency,
    };
    let sort = match sort {
        CommonSortBy::Created => Sort::Created,
        CommonSortBy::Applied => Sort::Applied,
    };
    (filter, sort, common.search)
}

fn target_query(target: ListTarget) -> (JobFilter, Sort, Option<String>) {
    match target {
        ListTarget::All(args) => common_query(args.common, args.sort, None),
        ListTarget::Upwork(args) => {
            let filter = JobFilter {
                platform: Some(Platform::Upwork),
                applied: args.common.applied,
                rating: args.common.rating,
                remote: args.common.remote,
                recency: args.common.recency,
            };
            let sort = match args.sort {
                UpworkSortBy::Created => Sort::Created,
                UpworkSortBy::UpworkViewed => Sort::UpworkViewed,
                UpworkSortBy::Applied => Sort::Applied,
            };
            (filter, sort, args.common.search)
        }
        ListTarget::Nofluff(args) => {
            common_query(args.common, args.sort, Some(Platform::NoFluffJobs))
        }
        ListTarget::Efinancialcareers(args) => {
            common_query(args.common, args.sort, Some(Platform::Efinancialcareers))
        }
        ListTarget::Hackernews(args) => {
            common_query(args.common, args.sort, Some(Platform::Hackernews))
        }
        ListTarget::LinkedIn(args) => {
            common_query(args.common, args.sort, Some(Platform::LinkedIn))
        }
        ListTarget::Reddit(args) => common_query(args.common, args.sort, Some(Platform::Reddit)),
        ListTarget::Workatastartup(args) => {
            common_query(args.common, args.sort, Some(Platform::Workatastartup))
        }
        ListTarget::Wellfound(args) => {
            common_query(args.common, args.sort, Some(Platform::Wellfound))
        }
        ListTarget::Justjoin(args) => {
            common_query(args.common, args.sort, Some(Platform::Justjoin))
        }
        ListTarget::Remoterocketship(args) => {
            common_query(args.common, args.sort, Some(Platform::Remoterocketship))
        }
    }
}

async fn cmd_list_with_target(
    cmd: jobsearch::cli::ListCmd,
    db: &Db,
    db_path: &std::path::Path,
) -> Result<()> {
    let (filter, sort, search) = target_query(cmd.target);
    let jobs = resolve_jobs(db, db_path, filter, sort, search).await?;
    println!("{}", serde_json::to_string_pretty(&jobs)?);
    Ok(())
}

async fn fetch_and_store(
    db: &Db,
    manager: &BrowserManager,
    client: &impl PlatformClient,
    url: &str,
    pause_ms: u64,
) -> Result<()> {
    eprintln!(
        "Fetching from {}: {}",
        client.name().underline(),
        url.bright_black()
    );
    match client.fetch_with_manager(manager, db, url, pause_ms).await {
        Ok(state) => {
            eprintln!("    {}", state.summary());
        }
        Err(e) => {
            eprintln!(
                "    {}: {}",
                format!("Error from {}", client.name()).red(),
                e
            );
        }
    }
    Ok(())
}

async fn resolve_jobs(
    db: &Db,
    db_path: &std::path::Path,
    filter: JobFilter,
    sort: Sort,
    search: Option<String>,
) -> Result<Vec<jobsearch::models::Job>> {
    if let Some(query) = search.filter(|s| !s.is_empty()) {
        let store = open_embeddings_store(db, db_path).await?;
        let candidate_ids = db.filter_vectorized_job_ids(&filter).await?;
        let query_embedding = store.embedder().embed_query(&query).await?;
        let result = store
            .search(
                &query,
                &query_embedding,
                &candidate_ids,
                VECTOR_SEARCH_MAX_RESULTS,
                0,
            )
            .await?;
        let ids: Vec<i64> = result.items.into_iter().map(|(id, _)| id).collect();
        return db.get_jobs(&ids).await;
    }
    Ok(db
        .filter_jobs_paginated(&filter, sort, i64::MAX, 0)
        .await?
        .items)
}

async fn cmd_add(cmd: jobsearch::cli::AddCmd, db: &Db) -> Result<()> {
    let title = cmd.title.trim();
    let url = cmd.url.trim();
    let description = cmd.description.trim();
    let external_id = cmd.external_id.trim();
    anyhow::ensure!(!title.is_empty(), "title must not be empty");
    anyhow::ensure!(!url.is_empty(), "url must not be empty");
    anyhow::ensure!(!description.is_empty(), "description must not be empty");
    anyhow::ensure!(!external_id.is_empty(), "external_id must not be empty");

    let company = cmd.company;

    let posted_at = DateTime::parse_from_rfc3339(cmd.posted_at.trim())
        .map_err(|e| anyhow!("--posted-at must be RFC 3339 (e.g. 2026-10-06T14:00:00Z): {e}"))?
        .with_timezone(&Utc);

    let raw = Data::Other {
        detail: OtherJobDetail {
            company: company.clone(),
            description: description.to_string(),
        },
    };
    let job = NewJob {
        platform: cmd.platform,
        external_id: external_id.to_string(),
        title: title.to_string(),
        url: url.to_string(),
        budget: None,
        tags: Vec::new(),
        raw,
        company,
        created_at: posted_at,
        remote: cmd.remote,
    };

    match db.upsert_job(&job).await? {
        UpsertResult::New(id) => println!("Added job {id}: {title}"),
        UpsertResult::Updated(id) => println!("Updated existing job {id}: {title}"),
        UpsertResult::Duplicate(id) => {
            println!("Duplicate of existing job {id}: {title} (not inserted)");
        }
    }
    Ok(())
}

async fn cmd_delete(db: &Db, ids: Vec<i64>) -> Result<()> {
    let deleted = db.delete_jobs(&ids).await?;
    println!(
        "Deleted {} job{}",
        deleted,
        if deleted == 1 { "" } else { "s" }
    );
    Ok(())
}

async fn cmd_react(db: &Db, cmd: ReactAction) -> Result<()> {
    match cmd {
        ReactAction::Apply {
            id,
            note,
            note_file,
        } => {
            db.get_job(id)
                .await?
                .ok_or_else(|| anyhow::anyhow!("Job {id} not found"))?;
            let note = if let Some(n) = note {
                Some(n)
            } else if let Some(path) = note_file {
                Some(tokio::fs::read_to_string(jobsearch::config::expand_tilde(&path)).await?)
            } else {
                None
            };
            db.set_applied(id, note.as_deref(), chrono::Utc::now())
                .await?;
            match note {
                Some(n) if !n.is_empty() => {
                    println!("Job {id} marked applied with note:");
                    for line in n.lines() {
                        println!("  {line}");
                    }
                }
                _ => println!("Job {id} marked applied"),
            }
        }
        ReactAction::Like { ids } => {
            db.set_rating(&ids, Rating::Liked).await?;
            println!(
                "Liked {} job{}",
                ids.len(),
                if ids.len() == 1 { "" } else { "s" }
            );
        }
        ReactAction::Dislike { ids } => {
            db.set_rating(&ids, Rating::Disliked).await?;
            println!(
                "Disliked {} job{}",
                ids.len(),
                if ids.len() == 1 { "" } else { "s" }
            );
        }
        ReactAction::Neutral { ids } => {
            db.set_rating(&ids, Rating::Neutral).await?;
            println!(
                "Reset {} job{} to neutral",
                ids.len(),
                if ids.len() == 1 { "" } else { "s" }
            );
        }
    }
    Ok(())
}

async fn cmd_set(db: &Db, cmd: SetCmd) -> Result<()> {
    match cmd.field {
        SetField::Remote { value, ids } => {
            let updated = db.set_remote(&ids, value).await?;
            let missing: Vec<i64> = ids
                .iter()
                .copied()
                .filter(|id| !updated.contains(id))
                .collect();
            if !missing.is_empty() {
                eprintln!("skipped unknown job ids: {missing:?}");
            }
            println!(
                "Set remote={value} for {} job{}",
                updated.len(),
                if updated.len() == 1 { "" } else { "s" }
            );
        }
        SetField::Note { note, id } => {
            let job = db
                .get_job(id)
                .await?
                .ok_or_else(|| anyhow::anyhow!("job {id} not found"))?;
            if job.applied_at.is_none() {
                bail!(
                    "job {id} has no application yet; apply first with `jobsearch react apply {id} -n \"...\"`"
                );
            }
            db.set_note(id, &note).await?;
            if note.is_empty() {
                println!("Cleared note for job {id}");
            } else {
                println!("Set note for job {id}");
            }
        }
    }
    Ok(())
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: &[&str] = &["bytes", "KB", "MB", "GB", "TB"];
    if bytes == 0 {
        return "0 bytes".to_string();
    }
    let exp = log_base(bytes, 1024).min(f64::from(
        u32::try_from(UNITS.len())
            .unwrap_or(u32::MAX)
            .saturating_sub(1),
    )) as usize;
    let val = bytes as f64 / 1024f64.powi(exp.try_into().unwrap_or(i32::MAX));
    if exp == 0 {
        format!("{} {}", bytes, UNITS[exp])
    } else {
        format!("{:.2} {}", val, UNITS[exp])
    }
}

fn log_base(n: u64, base: u32) -> f64 {
    (n as f64).log(f64::from(base))
}

async fn dir_size(path: &std::path::Path) -> Result<u64> {
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let mut entries = tokio::fs::read_dir(&dir).await?;
        while let Some(entry) = entries.next_entry().await? {
            let meta = entry.metadata().await?;
            if meta.is_file() {
                total += meta.len();
            } else if meta.is_dir() {
                stack.push(entry.path());
            }
        }
    }
    Ok(total)
}

async fn subdir_sizes(path: &std::path::Path) -> Result<Vec<(String, u64)>> {
    let mut result = Vec::new();
    let mut entries = tokio::fs::read_dir(path).await?;
    while let Some(entry) = entries.next_entry().await? {
        let meta = entry.metadata().await?;
        if meta.is_dir() {
            let full_path = entry.path();
            let size = dir_size(&full_path).await?;
            result.push((full_path.to_string_lossy().to_string(), size));
        }
    }
    Ok(result)
}

async fn cmd_diagnose(db: &Db, db_path: &std::path::Path) -> Result<()> {
    let file_size = std::fs::metadata(db_path).ok().map(|m| m.len());
    let stats = db.stats().await?;

    let abs_path = db_path
        .canonicalize()
        .unwrap_or_else(|_| db_path.to_path_buf());

    println!(
        "{}: {}",
        abs_path.display(),
        file_size.map_or("unknown".to_string(), format_bytes)
    );

    let base_dir = db_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."));

    let models_dir = base_dir.join("models");
    if models_dir.exists() {
        for (name, size) in subdir_sizes(&models_dir).await? {
            println!("{name}: {}", format_bytes(size));
        }
    }

    let lance_dir = base_dir.join("lance");
    if lance_dir.exists() {
        for (name, size) in subdir_sizes(&lance_dir).await? {
            println!("{name}: {}", format_bytes(size));
        }
    }
    println!("Total jobs: {}", stats.total);

    Ok(())
}
