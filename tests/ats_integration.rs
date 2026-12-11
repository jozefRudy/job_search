use jobsearch::platforms::ats::source;

#[tokio::test]
#[ignore = "hits github"]
async fn resolves_head_sha() -> anyhow::Result<()> {
    let sha = source::head_sha(&reqwest::Client::new()).await?;
    assert_eq!(sha.len(), 40, "expected a full commit sha, got {sha}");
    assert!(sha.chars().all(|c| c.is_ascii_hexdigit()), "not hex: {sha}");
    Ok(())
}

#[tokio::test]
#[ignore = "hits github"]
async fn downloads_all_files() -> anyhow::Result<()> {
    let client = reqwest::Client::new();
    let sha = source::head_sha(&client).await?;
    let tmp = tempfile::tempdir()?;

    source::download_all(&client, &sha, tmp.path()).await?;

    for path in source::FILES {
        let name = path.rsplit('/').next().expect("file name");
        let meta = std::fs::metadata(tmp.path().join(name))?;
        assert!(
            meta.len() > 1000,
            "{name} looks empty: {} bytes",
            meta.len()
        );
    }
    Ok(())
}

#[tokio::test]
#[ignore = "hits github"]
async fn parses_latest_boards() -> anyhow::Result<()> {
    use jobsearch::models::Platform;
    use std::collections::HashSet;

    let client = reqwest::Client::new();
    let sha = source::head_sha(&client).await?;
    let tmp = tempfile::tempdir()?;
    source::download_all(&client, &sha, tmp.path()).await?;

    let boards = source::boards(tmp.path())?;
    let count = |p| boards.iter().filter(|b| b.ats == p).count();

    assert!(
        count(Platform::Greenhouse) > 2000,
        "gh {}",
        count(Platform::Greenhouse)
    );
    assert!(
        count(Platform::Ashby) > 800,
        "ashby {}",
        count(Platform::Ashby)
    );
    assert!(
        count(Platform::Lever) > 100,
        "lever {}",
        count(Platform::Lever)
    );

    let keys: HashSet<String> = boards
        .iter()
        .map(|b| format!("{}:{}", b.ats, b.token))
        .collect();
    assert_eq!(keys.len(), boards.len(), "duplicate (ats, token)");
    assert!(
        boards
            .iter()
            .all(|b| !b.company.is_empty() && !b.token.is_empty())
    );

    Ok(())
}

#[tokio::test]
#[ignore = "hits github and the ats apis"]
async fn fetches_boards_from_each_ats() -> anyhow::Result<()> {
    use jobsearch::platforms::ats::{self, ashby, greenhouse, lever, source};

    /// Boards per client; the source carries dead ones, so a few may yield nothing.
    const PROBE_BOARDS: usize = 5;
    const MIN_LIVE: usize = 3;

    let clients: [&dyn ats::AtsClient; 3] = [&greenhouse::Greenhouse, &ashby::Ashby, &lever::Lever];
    let client = reqwest::Client::new();
    let sha = source::head_sha(&client).await?;
    let tmp = tempfile::tempdir()?;
    source::download_all(&client, &sha, tmp.path()).await?;
    let boards = source::boards(tmp.path())?;

    for ats_client in clients {
        let platform = ats_client.platform();
        let probes: Vec<_> = boards
            .iter()
            .filter(|b| b.ats == platform)
            .take(PROBE_BOARDS)
            .collect();
        assert_eq!(probes.len(), PROBE_BOARDS, "{platform}: too few boards");

        let mut live = 0;
        for board in probes {
            let Ok(jobs) = ats_client
                .fetch_board(&client, &board.token, &board.company)
                .await
            else {
                continue;
            };
            if jobs.is_empty() {
                continue;
            }
            live += 1;
            let what = format!("{platform}/{}", board.token);
            assert!(
                jobs.iter().all(|j| !j.title.is_empty()),
                "{what}: empty title"
            );
            assert!(
                jobs.iter().all(|j| j.url.starts_with("https://")),
                "{what}: bad url"
            );
            assert!(
                jobs.iter().any(|j| !j.advert_text().trim().is_empty()),
                "{what}: no description"
            );
            assert!(
                jobs.iter().all(|j| j.external_id.contains(':')),
                "{what}: bad external_id"
            );
            assert!(
                jobs.iter().all(|j| j.platform == platform),
                "{what}: wrong platform"
            );
        }
        assert!(
            live >= MIN_LIVE,
            "{platform}: only {live} of {PROBE_BOARDS} probe boards yielded jobs"
        );
    }

    Ok(())
}

/// The ingest gate: one probe request, before any fetching.
#[tokio::test]
#[ignore = "hits api.typesafe.ai, needs TYPESAFE_API_KEY"]
async fn judge_healthcheck_passes() -> anyhow::Result<()> {
    use jobsearch::config::TypesafeConfig;
    use jobsearch::platforms::ats::judge::Judge;

    let judge = Judge::new(&TypesafeConfig {
        base_url: std::env::var("JOBSEARCH_TYPESAFE_BASE_URL")
            .unwrap_or_else(|_| "https://api.typesafe.ai".to_owned()),
        model: std::env::var("JOBSEARCH_TYPESAFE_MODEL")
            .unwrap_or_else(|_| "jev-latest".to_owned()),
        api_key_env: "TYPESAFE_API_KEY".to_owned(),
    })?;

    judge.check().await
}

/// Region verdicts land on the right jobs, including the empty-location path.
#[tokio::test]
#[ignore = "hits api.typesafe.ai, needs TYPESAFE_API_KEY"]
async fn with_region_marks_remote_jobs() -> anyhow::Result<()> {
    use jobsearch::config::TypesafeConfig;
    use jobsearch::models::{AtsJobDetail, Data, NewJob, Platform};
    use jobsearch::platforms::ats::{judge::Judge, with_region};
    use jobsearch::region::Region;

    fn job(locations: &[&str], remote: bool) -> NewJob {
        NewJob {
            platform: Platform::Greenhouse,
            external_id: format!("test:{}", locations.join(",")),
            title: "title".to_string(),
            url: "https://example.com/job".to_string(),
            budget: None,
            tags: Vec::new(),
            raw: Data::Greenhouse {
                detail: AtsJobDetail {
                    company: "Acme".to_string(),
                    description: "description".to_string(),
                    location_names: locations.iter().map(|l| (*l).to_string()).collect(),
                },
            },
            company: Some("Acme".to_string()),
            created_at: chrono::Utc::now(),
            remote,
        }
    }

    let judge = Judge::new(&TypesafeConfig {
        base_url: std::env::var("JOBSEARCH_TYPESAFE_BASE_URL")
            .unwrap_or_else(|_| "https://api.typesafe.ai".to_owned()),
        model: std::env::var("JOBSEARCH_TYPESAFE_MODEL")
            .unwrap_or_else(|_| "jev-latest".to_owned()),
        api_key_env: "TYPESAFE_API_KEY".to_owned(),
    })?;

    let jobs = vec![
        job(&["Remote - EU - UK"], true),
        job(&["Berlin", "London"], true),
        job(&["New York, NY (Remote)"], true),
        job(&["Remote - Americas"], true),
        job(&[], true),
        job(&["Berlin"], false),
    ];
    let jobs = with_region(jobs, &judge, Region::Europe).await?;

    let remote: Vec<bool> = jobs.iter().map(|job| job.remote).collect();
    assert_eq!(
        remote,
        vec![true, true, false, false, false, false],
        "location verdicts"
    );
    Ok(())
}
