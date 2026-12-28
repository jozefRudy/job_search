mod common;

use jobsearch::language::LanguageService;
use jobsearch::platforms::remoteok::RemoteokScraper;

#[tokio::test]
#[ignore = "hits live Remote OK API"]
async fn fetches_live_remoteok_jobs() -> anyhow::Result<()> {
    let (_tmp, db) = common::temp_db().await?;
    let scraper = RemoteokScraper::new(LanguageService::new());

    let state = scraper.fetch(&db, "https://remoteok.com/api", 0).await?;
    assert!(state.checked() > 0, "expected at least one RemoteOK job");
    assert!(
        state.new_count() > 0,
        "expected at least one stored RemoteOK job"
    );
    Ok(())
}
