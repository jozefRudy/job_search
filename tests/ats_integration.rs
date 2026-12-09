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
    use futures::stream::{self, StreamExt};
    use jobsearch::platforms::ats::{self, greenhouse, source};

    let clients: [&dyn ats::AtsClient; 1] = [&greenhouse::Greenhouse];
    let client = reqwest::Client::new();
    let sha = source::head_sha(&client).await?;
    let tmp = tempfile::tempdir()?;
    source::download_all(&client, &sha, tmp.path()).await?;
    let boards = source::boards(tmp.path())?;

    for ats_client in clients {
        let jobs = stream::iter(
            boards
                .iter()
                .filter(|b| b.ats == ats_client.platform())
                .take(5),
        )
        .filter_map(|board| async {
            ats_client
                .fetch_board(&client, &board.token, &board.company)
                .await
                .ok()
                .filter(|jobs: &Vec<jobsearch::models::NewJob>| !jobs.is_empty())
        })
        .boxed()
        .next()
        .await
        .expect("no live board in the first 5");

        assert!(jobs.iter().all(|j| !j.title.is_empty()));
        assert!(jobs.iter().all(|j| j.url.starts_with("https://")));
        assert!(jobs.iter().any(|j| !j.advert_text().trim().is_empty()));
        assert!(jobs.iter().all(|j| j.external_id.contains(':')));
    }

    Ok(())
}

/// Location eligibility from the judgement model, batched like a real run.
#[tokio::test]
#[ignore = "hits api.typesafe.ai, needs TYPESAFE_API_KEY"]
async fn judge_decides_location_eligibility() -> anyhow::Result<()> {
    use jobsearch::config::TypesafeConfig;
    use jobsearch::platforms::ats::judge::Judge;
    use jobsearch::region::Region;

    let judge = Judge::new(&TypesafeConfig {
        base_url: std::env::var("JOBSEARCH_TYPESAFE_BASE_URL")
            .unwrap_or_else(|_| "https://api.typesafe.ai".to_owned()),
        model: std::env::var("JOBSEARCH_TYPESAFE_MODEL")
            .unwrap_or_else(|_| "jev-latest".to_owned()),
        api_key_env: "TYPESAFE_API_KEY".to_owned(),
    })?;

    let locations = [
        "Remote - EU - UK",
        "London, United Kingdom",
        "New York, NY (Remote)",
        "Remote - Americas",
        "Worldwide",
    ];
    let allowed = judge.allowed(&locations, Region::Europe).await?;

    assert_eq!(allowed.len(), locations.len());
    assert!(allowed[0], "EU - UK should allow Europe");
    assert!(allowed[1], "London should allow Europe");
    assert!(!allowed[2], "New York should not allow Europe");
    assert!(!allowed[3], "Americas should not allow Europe");
    assert!(allowed[4], "Worldwide should allow Europe");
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
