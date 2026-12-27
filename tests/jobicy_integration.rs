mod common;

use jobsearch::language::LanguageService;
use jobsearch::platforms::jobicy::JobicyScraper;

#[tokio::test]
#[ignore = "hits live Jobicy API"]
async fn fetches_live_jobicy_jobs() -> anyhow::Result<()> {
    let (_tmp, db) = common::temp_db().await?;
    let scraper = JobicyScraper::new(LanguageService::new());
    let url = "https://jobicy.com/api/v2/remote-jobs?count=50&geo=europe&industry=qa-testing";

    let state = scraper.fetch(&db, url, 0).await?;
    assert!(state.checked() > 0, "expected at least one Jobicy job");
    assert!(
        state.new_count() > 0,
        "expected at least one stored Jobicy job"
    );
    Ok(())
}
